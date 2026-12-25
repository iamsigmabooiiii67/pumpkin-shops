mod admin;

use crate::book::lock;
use crate::catalog::{Catalog, Product, STALE};
use crate::market::{active, tell};
use crate::model::{Shop, Side, label, money, quote};
use crate::world::{check_sign, container, id, key};
use crate::{ADMIN, Shops, USE, commands, inventory};
use admin::{Editor, Picker};
use pumpkin_plugin_api::common::{
    ClickType,
    NamedColor::{self, *},
};
use pumpkin_plugin_api::events::InventoryClickEvent;
use pumpkin_plugin_api::gui::Gui;
use pumpkin_plugin_api::host::sounds::{Sound, SoundCategory};
use pumpkin_plugin_api::{
    ItemStack, Player, Result, Screen, Server, TextComponent, scheduler, uuid,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const PAGE: usize = 9;

#[derive(Clone, Copy)]
enum Listing {
    Catalog(usize, usize),
    Chest(u64),
}

#[derive(Clone, Copy)]
struct Order {
    listing: Listing,
    side: Side,
    quantity: u32,
}

impl Order {
    fn new(listing: Listing, side: Side) -> Self {
        Self {
            listing,
            side,
            quantity: 1,
        }
    }

    fn with(self, quantity: u32) -> Action {
        Action::Choose(Self { quantity, ..self })
    }
}

#[derive(Clone)]
enum Action {
    Home,
    Help,
    Search,
    Results(String, usize),
    QuickSell(usize),
    Group(usize, usize),
    Players(usize),
    Inspect(Box<Shop>),
    Choose(Order),
    Confirm(Order),
    Admin(Editor),
    Close,
}

pub enum Prompt {
    Search,
    Rename(u64, usize),
}

struct Icon {
    item: String,
    count: u8,
    title: String,
    color: NamedColor,
    lore: Vec<String>,
}

impl Icon {
    fn new(item: &str, title: &str, color: NamedColor) -> Self {
        Self {
            item: item.into(),
            count: 1,
            title: title.into(),
            color,
            lore: vec![],
        }
    }

    fn line(mut self, text: impl Into<String>) -> Self {
        self.lore.push(text.into());
        self
    }
    fn count(mut self, n: u32) -> Self {
        self.count = n.clamp(1, 64) as u8;
        self
    }

    async fn stack(self) -> ItemStack {
        let stack = ItemStack::new(&self.item, self.count);
        let title = TextComponent::text(&self.title)
            .color_named(self.color)
            .italic(false)
            .bold(true);
        stack.set_custom_name(Some(title)).await;
        let lore = self
            .lore
            .into_iter()
            .map(|s| {
                let color = if s.starts_with('>') { Yellow } else { Gray };
                TextComponent::text(&s).color_named(color).italic(false)
            })
            .collect();
        stack.set_lore(lore).await;
        stack
    }
}

pub struct Session {
    nonce: u64,
    revision: u64,
    screen: Screen,
    buttons: HashMap<usize, Action>,
    right_click: HashMap<usize, Action>,
    picker: Option<Picker>,
    pending: bool,
}

struct Menu {
    title: String,
    icons: Vec<(usize, Icon)>,
    session: Session,
}

impl Menu {
    fn new(title: &str, revision: u64) -> Self {
        Self {
            title: title.into(),
            icons: Vec::new(),
            session: Session {
                nonce: uuid::generate().low,
                revision,
                screen: Screen::Generic9x3,
                buttons: HashMap::new(),
                right_click: HashMap::new(),
                picker: None,
                pending: false,
            },
        }
    }

    fn put(&mut self, slot: usize, icon: Icon) {
        self.icons.push((slot, icon));
    }

    fn button(&mut self, slot: usize, icon: Icon, action: Action) {
        self.put(slot, icon);
        self.session.buttons.insert(slot, action);
    }

    fn back(&mut self, action: Action) {
        self.button(18, Icon::new("arrow", "Back", Yellow), action);
    }

    fn listing(&mut self, slot: usize, group: usize, index: usize, product: &Product) {
        let listing = Listing::Catalog(group, index);
        let (side, hint) = match (product.buy, product.sell) {
            (Some(_), Some(_)) => {
                self.session
                    .right_click
                    .insert(slot, Action::Choose(Order::new(listing, Side::Sell)));
                (Side::Buy, "> Left: buy  |  Right: sell")
            }
            (Some(_), None) => (Side::Buy, "> Choose how many to buy"),
            _ => (Side::Sell, "> Choose how many to sell"),
        };
        self.button(
            slot,
            product_icon(product).line(hint),
            Action::Choose(Order::new(listing, side)),
        );
    }

    fn pagination(&mut self, page: usize, total: usize, dest: impl Fn(usize) -> Action) {
        if page > 0 {
            self.button(
                21,
                Icon::new("spectral_arrow", "Previous page", Yellow),
                dest(page - 1),
            );
        }
        if total > PAGE {
            self.put(
                22,
                Icon::new(
                    "paper",
                    &format!("Page {} / {}", page + 1, total.div_ceil(PAGE)),
                    White,
                ),
            );
        }
        if (page + 1) * PAGE < total {
            self.button(23, Icon::new("arrow", "Next page", Yellow), dest(page + 1));
        }
    }
}

fn centered(len: usize) -> usize {
    9 + (PAGE - len) / 2
}

fn product_icon(product: &Product) -> Icon {
    Icon::new(&product.item, &label(&product.item), Aqua)
        .line(product.description())
        .line("Per item")
}

fn sound(player: &Player, effect: Sound) {
    player.play_sound(effect, SoundCategory::Players, 0.35, 1.15);
}

fn product(catalog: &Catalog, group: usize, index: usize) -> Result<&Product> {
    catalog
        .groups
        .get(group)
        .filter(|g| !g.hidden)
        .and_then(|g| g.items.get(index))
        .ok_or_else(|| STALE.to_owned())
}

impl Shops {
    async fn show(&self, player: &Player, menu: Menu) -> Result<()> {
        let account = id(player);
        let gui = Gui::new(
            menu.session.screen,
            TextComponent::text(&menu.title).color_named(DarkGray),
        );
        gui.set_allow_grab_items(false).await;
        gui.set_allow_put_items(false).await;
        for (slot, icon) in menu.icons {
            gui.set_item(slot as u32, icon.stack().await).await;
        }
        if player.has_open_inventory() || lock(&self.0.book).busy(&account) {
            return Err("Close your current inventory first.".into());
        }
        player.open_gui(gui).await;
        if player.has_open_inventory() {
            let mut book = lock(&self.0.book);
            book.prompts.remove(&account);
            book.menus.insert(account, menu.session);
        }
        Ok(())
    }

    pub async fn open_menu(&self, player: &Player) -> Result<()> {
        let catalog = self.catalog();
        let account = id(player);
        let balance = self.0.economy.balance(&account).await?;
        let mut menu = Menu::new(&format!("Shop  |  {}", money(balance)), catalog.revision);
        let groups: Vec<_> = catalog
            .groups
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.hidden && !g.items.is_empty())
            .collect();
        let start = centered(groups.len() + 1);
        let last = start + groups.len();
        for (i, (index, group)) in groups.into_iter().enumerate() {
            menu.button(
                start + i,
                Icon::new(&group.icon, &group.name, Gold)
                    .line(format!("{} items", group.items.len()))
                    .line("> Browse this category"),
                Action::Group(index, 0),
            );
        }
        menu.button(
            last,
            Icon::new("chest", "Player shops", Aqua)
                .line("Real chests and barrels")
                .line("> Browse by distance"),
            Action::Players(0),
        );
        menu.button(
            18,
            Icon::new("oak_sign", "Open your own shop", Yellow)
                .line("Place a chest and hold the item.")
                .line("> Show commands in chat"),
            Action::Help,
        );
        menu.button(
            20,
            Icon::new("hopper", "Quick sell", Green)
                .line("See what the server will buy.")
                .line("> Review items in your inventory"),
            Action::QuickSell(0),
        );
        menu.button(22, Icon::new("barrier", "Close", Red), Action::Close);
        menu.button(
            24,
            Icon::new("compass", "Search", Aqua).line("> Enter an item or category in chat"),
            Action::Search,
        );
        if player.has_permission(ADMIN.into()).await {
            menu.button(
                26,
                Icon::new("comparator", "Shop editor", LightPurple)
                    .line("Manage categories and prices")
                    .line("> Admin access"),
                Action::Admin(Editor::Root),
            );
        }
        self.show(player, menu).await
    }

    async fn category(
        &self,
        player: &Player,
        c: &Catalog,
        group: usize,
        page: usize,
    ) -> Result<()> {
        let section = c.groups.get(group).filter(|g| !g.hidden).ok_or(STALE)?;
        let mut menu = Menu::new(&format!("Shop  |  {}", section.name), c.revision);
        menu.back(Action::Home);
        let items = section.items.chunks(PAGE).nth(page).ok_or(STALE)?;
        for (i, p) in items.iter().enumerate() {
            menu.listing(centered(items.len()) + i, group, page * PAGE + i, p);
        }
        menu.pagination(page, section.items.len(), |n| Action::Group(group, n));
        self.show(player, menu).await
    }

    async fn results(&self, player: &Player, c: &Catalog, query: &str, page: usize) -> Result<()> {
        let matches = c.search(query);
        let mut menu = Menu::new(&format!("Search  |  {} found", matches.len()), c.revision);
        menu.back(Action::Home);
        menu.button(
            26,
            Icon::new("compass", "New search", Aqua).line(query),
            Action::Search,
        );
        if let Some(items) = matches.chunks(PAGE).nth(page) {
            for (n, &(g, i, p)) in items.iter().enumerate() {
                menu.listing(centered(items.len()) + n, g, i, p);
            }
        } else {
            menu.button(
                13,
                Icon::new("paper", "No matches", Gray)
                    .line(query)
                    .line("> Try another search"),
                Action::Search,
            );
        }
        menu.pagination(page, matches.len(), |n| Action::Results(query.into(), n));
        self.show(player, menu).await
    }

    async fn quick_sell(&self, player: &Player, c: &Catalog, page: usize) -> Result<()> {
        let mut counts = HashMap::<String, u32>::new();
        let bag = player.get_inventory().as_inventory();
        for stack in bag.get_all_items().into_iter().flatten() {
            let item = stack.get_registry_key().await;
            if stack.is_similar(ItemStack::new(&item, 1)).await {
                *counts.entry(item).or_default() += u32::from(stack.get_count().await);
            }
        }
        let offers: Vec<_> = c
            .products()
            .filter_map(|(g, i, p)| {
                let quantity = *counts.get(p.item.trim_start_matches("minecraft:"))?;
                let total = p.total(Side::Sell, quantity).ok()?;
                Some((g, i, p, quantity, total))
            })
            .collect();
        let mut menu = Menu::new("Quick sell  |  Your items", c.revision);
        menu.back(Action::Home);
        let page = page.min(offers.len().saturating_sub(1) / PAGE);
        if let Some(items) = offers.chunks(PAGE).nth(page) {
            for (n, &(g, i, p, quantity, total)) in items.iter().enumerate() {
                let icon = Icon::new(&p.item, &format!("{quantity} x {}", label(&p.item)), Aqua)
                    .count(quantity)
                    .line(format!("Sell all for {}", money(total)))
                    .line("> Review amount before selling");
                let order = Order::new(Listing::Catalog(g, i), Side::Sell);
                menu.button(centered(items.len()) + n, icon, order.with(quantity));
            }
        } else {
            menu.put(
                13,
                Icon::new("paper", "Nothing to sell", Gray)
                    .line("No plain items match a server sell price."),
            );
        }
        menu.pagination(page, offers.len(), Action::QuickSell);
        self.show(player, menu).await
    }

    fn prompt(&self, player: &Player, prompt: Prompt, message: &str) {
        lock(&self.0.book)
            .prompts
            .insert(id(player), (prompt, Instant::now()));
        tell(
            player,
            &format!("{message} within 45 seconds, or type cancel."),
            Yellow,
        );
    }

    pub async fn menu_input(&self, player: &Player, message: &str) -> bool {
        let Some((prompt, time)) = lock(&self.0.book).prompts.remove(&id(player)) else {
            return false;
        };
        if time.elapsed() > Duration::from_secs(45) {
            return false;
        }
        if !player.has_permission(USE.into()).await {
            tell(player, "You can't use shops.", Red);
            return true;
        }
        let text = message.trim();
        let cancelled = text.eq_ignore_ascii_case("cancel") || text.is_empty();
        let result = match prompt {
            Prompt::Rename(rev, g) => {
                self.rename(player, rev, g, (!cancelled).then_some(text))
                    .await
            }
            Prompt::Search if cancelled => self.open_menu(player).await,
            Prompt::Search if text.chars().count() > 40 => {
                Err("Search for up to 40 characters.".into())
            }
            Prompt::Search => self.results(player, &self.catalog(), text, 0).await,
        };
        if let Err(e) = result {
            tell(player, &e, Red);
        }
        true
    }

    async fn player_shops(&self, player: &Player, page: usize) -> Result<()> {
        let world = key(&player.get_world());
        let (x, y, z) = player.get_position();
        let mut shops: Vec<_> = lock(&self.0.book)
            .all()
            .filter(|s| s.chest.world == world)
            .cloned()
            .collect();
        shops.sort_by_cached_key(|s| {
            let p = &s.chest;
            let d = (x - f64::from(p.x)).powi(2)
                + (y - f64::from(p.y)).powi(2)
                + (z - f64::from(p.z)).powi(2);
            (d as u64, p.x, p.y, p.z)
        });
        let page = page.min(shops.len().saturating_sub(1) / PAGE);
        let mut menu = Menu::new("Player shops", self.catalog().revision);
        menu.back(Action::Home);
        if let Some(items) = shops.chunks(PAGE).nth(page) {
            for (i, s) in items.iter().enumerate() {
                let p = Product {
                    item: s.item.clone(),
                    buy: s.buy,
                    sell: s.sell,
                };
                let icon = Icon::new(&p.item, &format!("{} x {}", s.lot, label(&p.item)), Aqua)
                    .line(format!("{} at {}", s.owner_name, s.chest.coords()))
                    .line(p.description());
                let slot = centered(items.len()) + i;
                if s.chest.nearby(player) && s.owner != id(player) {
                    menu.button(
                        slot,
                        icon.line("> Trade here"),
                        Action::Inspect(Box::new(s.clone())),
                    );
                } else {
                    menu.put(
                        slot,
                        icon.line(if s.owner == id(player) {
                            "Your shop"
                        } else {
                            "Visit this location to trade"
                        }),
                    );
                }
            }
        } else {
            menu.button(
                13,
                Icon::new("oak_sign", "No shops in this world", Yellow)
                    .line("> Learn how to open one"),
                Action::Help,
            );
        }
        menu.pagination(page, shops.len(), Action::Players);
        self.show(player, menu).await
    }

    pub async fn open_chest(&self, player: &Player, shop: &Shop) -> Result<()> {
        if !player.has_permission(USE.into()).await {
            return Err("You can't use shops.".into());
        }
        if shop.owner == id(player) {
            return self.inspect(player, shop).await;
        }
        let token = uuid::generate().low;
        lock(&self.0.book).select(id(player), shop, token)?;
        let side = if shop.buy.is_some() {
            Side::Buy
        } else {
            Side::Sell
        };
        self.checkout(
            player,
            &self.catalog(),
            Order::new(Listing::Chest(token), side),
        )
        .await
    }

    async fn checkout(&self, player: &Player, catalog: &Catalog, order: Order) -> Result<()> {
        let buying = order.side == Side::Buy;
        let bag = player.get_inventory().as_inventory();
        let (item, amount, total, available, description, prices, back) = match order.listing {
            Listing::Catalog(group, index) => {
                let p = product(catalog, group, index)?;
                let max = if buying {
                    u32::from(ItemStack::new(&p.item, 1).get_max_count().await)
                } else {
                    inventory::count(&bag, &p.item).await
                };
                (
                    p.item.clone(),
                    order.quantity,
                    p.total(order.side, order.quantity)?,
                    max,
                    "Server shop | Per item".to_owned(),
                    p.clone(),
                    Action::Group(group, index / PAGE),
                )
            }
            Listing::Chest(token) => {
                let shop = lock(&self.0.book).selected(&id(player), Some(token))?;
                if !shop.chest.nearby(player) {
                    return Err("Move closer to the shop.".into());
                }
                let world = player.get_world();
                check_sign(&world, &shop)?;
                let stock = container(&world, &shop.chest, false)?;
                let count = inventory::count(&stock, &shop.item).await;
                let available = if buying {
                    count
                } else {
                    inventory::count(&bag, &shop.item).await
                };
                let max = (available.min(1728) / u32::from(shop.lot)).min(64);
                let (amount, total) = quote(&shop, order.side, order.quantity)?;
                (
                    shop.item.clone(),
                    amount,
                    total,
                    max,
                    format!(
                        "{} | {count} in stock | {} per lot",
                        shop.owner_name, shop.lot
                    ),
                    Product {
                        item: shop.item,
                        buy: shop.buy,
                        sell: shop.sell,
                    },
                    Action::Players(0),
                )
            }
        };
        let side = if buying { "Buy" } else { "Sell" };
        let unit = if matches!(order.listing, Listing::Chest(_)) {
            "lots"
        } else {
            "items"
        };
        let balance = self.0.economy.balance(&id(player)).await?;
        let unit_price = prices
            .price(order.side)
            .ok_or("Trading in this direction is disabled.")?;
        let limit = if buying {
            u64::from(available).min(balance / unit_price) as u32
        } else {
            available
        };
        let mut menu = Menu::new(
            &format!("{side} {amount}  |  {}", money(total)),
            catalog.revision,
        );
        let summary = format!("{amount} x {}", label(&item));
        menu.put(
            13,
            Icon::new(&item, &summary, Gold)
                .count(amount)
                .line(description)
                .line(prices.description())
                .line(format!("Total: {}", money(total)))
                .line(format!("Wallet: {}", money(balance))),
        );
        let n = order.quantity;
        for (slot, step) in [(10, 10), (11, 1), (15, 1), (16, 10)] {
            let plus = slot > 13;
            let next = if plus {
                n.saturating_add(step).min(limit)
            } else {
                n.saturating_sub(step).max(1)
            };
            let (pane, color, sign) = if plus {
                ("lime_stained_glass_pane", Green, "+")
            } else {
                ("red_stained_glass_pane", Red, "-")
            };
            if next == n || (plus && next < n) {
                menu.put(
                    slot,
                    Icon::new(
                        "gray_stained_glass_pane",
                        if plus {
                            "Maximum reached"
                        } else {
                            "Minimum reached"
                        },
                        Gray,
                    )
                    .count(step),
                );
            } else {
                let icon = Icon::new(pane, &format!("{sign}{step}"), color)
                    .count(step)
                    .line(format!(
                        "{next} {unit}  |  {}",
                        money(unit_price * u64::from(next))
                    ));
                menu.button(slot, icon, order.with(next));
            }
        }
        menu.button(
            9,
            Icon::new("red_stained_glass_pane", "Reset to 1", Red),
            order.with(1),
        );
        if limit > 0 {
            let name = if buying { "Maximum" } else { "Sell all" };
            menu.button(
                17,
                Icon::new(
                    "lime_stained_glass_pane",
                    &format!("{name}: {limit} {unit}"),
                    Green,
                )
                .count(limit)
                .line(format!("Total: {}", money(unit_price * u64::from(limit)))),
                order.with(limit),
            );
        }
        menu.button(
            21,
            Icon::new("red_stained_glass", "Cancel", Red).line("Return without trading"),
            back,
        );
        if prices.buy.is_some() && prices.sell.is_some() {
            let other = if buying { Side::Sell } else { Side::Buy };
            menu.button(
                22,
                Icon::new(
                    "gold_ingot",
                    if buying {
                        "Switch to selling"
                    } else {
                        "Switch to buying"
                    },
                    Yellow,
                ),
                Action::Choose(Order::new(order.listing, other)),
            );
        }
        if n > limit {
            let problem = if !buying {
                "Not enough matching items"
            } else if n > available {
                "Not enough stock"
            } else {
                "Insufficient funds"
            };
            menu.put(
                23,
                Icon::new("barrier", problem, Red)
                    .line(summary)
                    .line(format!("Wallet: {}", money(balance))),
            );
            return self.show(player, menu).await;
        }
        menu.button(
            23,
            Icon::new(
                "lime_stained_glass",
                &format!("Confirm {side}  |  {}", money(total)),
                Green,
            )
            .line(summary)
            .line(if buying {
                format!("You pay {}", money(total))
            } else {
                format!("You receive {}", money(total))
            }),
            Action::Confirm(order),
        );
        self.show(player, menu).await
    }

    async fn act(
        &self,
        server: &Server,
        player: &Player,
        revision: u64,
        action: Action,
    ) -> Result<()> {
        if !player.has_permission(USE.into()).await {
            return Err("You can't use shops.".into());
        }
        let catalog = self.catalog();
        if catalog.revision != revision {
            return Err(STALE.into());
        }
        match action {
            Action::Home => self.open_menu(player).await,
            Action::Search => {
                self.prompt(player, Prompt::Search, "Type an item or category in chat");
                Ok(())
            }
            Action::Results(query, n) => self.results(player, &catalog, &query, n).await,
            Action::QuickSell(n) => self.quick_sell(player, &catalog, n).await,
            Action::Help => {
                tell(player, commands::HELP, Gold);
                Ok(())
            }
            Action::Group(i, n) => self.category(player, &catalog, i, n).await,
            Action::Players(n) => self.player_shops(player, n).await,
            Action::Inspect(shop) => self.open_chest(player, &shop).await,
            Action::Choose(order) => self.checkout(player, &catalog, order).await,
            Action::Confirm(order) => {
                active(player)?;
                match order.listing {
                    Listing::Catalog(g, i) => {
                        self.server_trade(
                            server,
                            player,
                            product(&catalog, g, i)?,
                            order.side,
                            order.quantity,
                            revision,
                        )
                        .await?
                    }
                    Listing::Chest(token) => {
                        self.trade(server, player, order.side, order.quantity, Some(token))
                            .await?
                    }
                }
                sound(player, Sound::EntityExperienceOrbPickup);
                Ok(())
            }
            Action::Admin(edit) => self.edit(player, &catalog, edit).await,
            Action::Close => Ok(()),
        }
    }

    pub async fn menu_click(&self, e: &InventoryClickEvent) -> bool {
        let account = id(&e.player);
        let (nonce, revision, action, picker) = {
            let book = lock(&self.0.book);
            if book.busy(&account) {
                return true;
            }
            let Some(session) = book.menus.get(&account) else {
                return false;
            };
            if session.pending
                || e.window_type != Some(session.screen)
                || e.raw_slot < 0
                || e.clicked_item.is_none()
                || !matches!(e.click_type, ClickType::Left | ClickType::Right)
            {
                return true;
            }
            let slot = e.raw_slot as usize;
            let picker = session.picker.filter(|_| (27..63).contains(&slot));
            let action = match e.click_type {
                ClickType::Right if session.right_click.contains_key(&slot) => {
                    session.right_click.get(&slot)
                }
                _ => session.buttons.get(&slot),
            };
            (session.nonce, session.revision, action.cloned(), picker)
        };
        let action = match (action, picker, e.clicked_item.as_ref()) {
            (Some(action), _, _) => action,
            (None, Some(picker), Some(stack)) => {
                let item = stack.get_registry_key().await;
                if item == "air" || !stack.is_similar(ItemStack::new(&item, 1)).await {
                    tell(&e.player, "Choose a plain item from your inventory.", Red);
                    return true;
                }
                Action::Admin(picker.pick(item))
            }
            _ => return true,
        };
        {
            let mut book = lock(&self.0.book);
            let Some(session) = book.menus.get_mut(&account) else {
                return true;
            };
            if session.pending || session.nonce != nonce {
                return true;
            }
            session.pending = true;
        }
        let shops = self.clone();
        let uuid = e.player.get_id();
        // Leave the blocking click handler before closing its screen. Closing fires another event.
        scheduler::schedule_delayed_task(1, move |server| async move {
            let Some(player) = server.get_player_by_uuid(uuid) else {
                return;
            };
            if !lock(&shops.0.book)
                .menus
                .get(&account)
                .is_some_and(|s| s.nonce == nonce && s.pending)
                || !player.has_open_inventory()
            {
                return;
            }
            player.close_inventory().await;
            sound(&player, Sound::UiButtonClick);
            if let Err(e) = shops.act(&server, &player, revision, action).await {
                sound(&player, Sound::BlockNoteBlockBass);
                tell(&player, &e, Red);
            }
        });
        true
    }
}
