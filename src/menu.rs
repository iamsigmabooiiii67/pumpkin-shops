mod admin;
mod checkout;
mod sell;

use crate::book::lock;
use crate::catalog::{Catalog, Category, PAGE, Product, STALE, Theme};
use crate::market::tell;
use crate::model::{Shop, Side, label, money};
use crate::world::{id, key};
use crate::{ADMIN, Shops, USE, commands};
use admin::{Editor, Picker};
use checkout::{Listing, Order};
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
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

#[derive(Clone)]
enum View {
    Group(usize, usize),
    Results(String, usize),
    Sell(Vec<(usize, usize)>),
    Players(usize),
}

#[derive(Clone)]
enum Action {
    Home,
    Help,
    Search,
    Browse(View),
    Inspect(Box<Shop>, usize),
    Choose(Order),
    Stacks(Order),
    Confirm(Order),
    SellBatch(Vec<(usize, usize, u32)>),
    Admin(Editor),
    Close,
}

pub enum Prompt {
    Search,
    Edit(u64, admin::Field),
}

impl Theme {
    fn pane(self) -> Option<&'static str> {
        Some(match self {
            Self::Slate => "gray_stained_glass_pane",
            Self::Forest => "green_stained_glass_pane",
            Self::Ocean => "cyan_stained_glass_pane",
            Self::Amber => "orange_stained_glass_pane",
            Self::Cherry => "red_stained_glass_pane",
            Self::Amethyst => "purple_stained_glass_pane",
            Self::Clear => return None,
        })
    }

    fn accent(self) -> NamedColor {
        match self {
            Self::Slate | Self::Clear => White,
            Self::Forest => Green,
            Self::Ocean => Aqua,
            Self::Amber => Gold,
            Self::Cherry => Red,
            Self::Amethyst => LightPurple,
        }
    }

    fn ink(self) -> NamedColor {
        match self {
            Self::Slate | Self::Clear => DarkGray,
            Self::Forest => DarkGreen,
            Self::Ocean => DarkAqua,
            Self::Amber | Self::Cherry => DarkRed,
            Self::Amethyst => DarkPurple,
        }
    }
}

struct Icon {
    item: String,
    count: u8,
    selected: bool,
    title: String,
    color: NamedColor,
    lore: Vec<(String, NamedColor)>,
}

impl Icon {
    fn new(item: &str, title: &str, color: NamedColor) -> Self {
        Self {
            item: item.into(),
            count: 1,
            selected: false,
            title: title.into(),
            color,
            lore: vec![],
        }
    }

    fn colored(mut self, text: impl Into<String>, color: NamedColor) -> Self {
        self.lore.push((text.into(), color));
        self
    }

    fn line(self, text: impl Into<String>) -> Self {
        let text = text.into();
        let color = if text.starts_with('>') { Yellow } else { Gray };
        self.colored(text, color)
    }

    fn count(mut self, n: u32) -> Self {
        self.count = n.clamp(1, 64) as u8;
        self
    }

    async fn stack(self) -> ItemStack {
        let stack = ItemStack::new(&self.item, self.count);
        if self.selected {
            stack.set_enchantment_glint_override(Some(true)).await;
        }
        let title = TextComponent::text(&self.title)
            .color_named(self.color)
            .italic(false)
            .bold(true);
        stack.set_custom_name(Some(title)).await;
        if !self.lore.is_empty() {
            let lore = self
                .lore
                .into_iter()
                .map(|(s, color)| TextComponent::text(&s).color_named(color).italic(false))
                .collect();
            stack.set_lore(lore).await;
        }
        stack
    }
}

pub struct Session {
    nonce: u64,
    revision: u64,
    screen: Screen,
    buttons: HashMap<(usize, u8), Action>,
    picker: Option<Picker>,
    pending: bool,
}

impl Session {
    fn action(&self, slot: usize, click: ClickType) -> Option<&Action> {
        let action = self.buttons.get(&(slot, click as u8));
        if action.is_none() && click == ClickType::Right {
            return self.buttons.get(&(slot, ClickType::Left as u8));
        }
        action
    }
}

struct Menu {
    title: String,
    ink: NamedColor,
    icons: BTreeMap<usize, Icon>,
    session: Session,
}

fn grid_slot(position: usize) -> usize {
    let n = position % PAGE;
    10 + 9 * (n / 7) + n % 7
}

impl Menu {
    fn new(title: &str, revision: u64) -> Self {
        Self {
            title: title.into(),
            ink: DarkGray,
            icons: BTreeMap::new(),
            session: Session {
                nonce: uuid::generate().low,
                revision,
                screen: Screen::Generic9x3,
                buttons: HashMap::new(),
                picker: None,
                pending: false,
            },
        }
    }

    fn grid(title: &str, revision: u64, theme: Theme) -> Self {
        let mut menu = Self::new(title, revision);
        menu.session.screen = Screen::Generic9x5;
        menu.ink = theme.ink();
        if let Some(pane) = theme.pane() {
            for slot in 0..45 {
                if !(9..36).contains(&slot) || matches!(slot % 9, 0 | 8) {
                    menu.put(slot, Icon::new(pane, " ", Gray));
                }
            }
        }
        menu
    }

    fn put(&mut self, slot: usize, icon: Icon) {
        self.icons.insert(slot, icon);
    }

    fn bind(&mut self, slot: usize, click: ClickType, action: Action) {
        self.session.buttons.insert((slot, click as u8), action);
    }

    fn button(&mut self, slot: usize, icon: Icon, action: Action) {
        self.put(slot, icon);
        self.bind(slot, ClickType::Left, action);
    }

    fn back(&mut self, action: Action) {
        self.button(18, Icon::new("arrow", "Back", Yellow), action);
    }

    fn navigation(&mut self) {
        self.button(
            38,
            Icon::new("hopper", "Sell inventory", Green).line("> Choose items to sell"),
            Action::Browse(View::Sell(vec![])),
        );
        self.button(
            40,
            Icon::new("nether_star", "All sections", Aqua).line("> Back to the main shop"),
            Action::Home,
        );
        self.button(
            42,
            Icon::new("compass", "Search", Aqua).line("> Find an item or section"),
            Action::Search,
        );
    }

    fn listing(&mut self, slot: usize, g: usize, i: usize, product: &Product, from: View) {
        let listing = Listing::Catalog(g, i);
        let order = |side| Order::new(listing, side, from.clone());
        let mut icon = product_icon(product).line("").colored("Controls", Yellow);
        if product.buy.is_some() {
            icon = icon
                .colored("Left-click: buy", White)
                .line("Shift + left: buy stacks");
            self.bind(slot, ClickType::Left, Action::Choose(order(Side::Buy)));
            self.bind(slot, ClickType::ShiftLeft, Action::Stacks(order(Side::Buy)));
        }
        if product.sell.is_some() {
            icon = icon
                .colored("Right-click: sell", White)
                .line("Shift + right: sell all");
            self.bind(slot, ClickType::Right, Action::Choose(order(Side::Sell)));
            if product.buy.is_none() {
                self.bind(slot, ClickType::Left, Action::Choose(order(Side::Sell)));
            }
            self.bind(
                slot,
                ClickType::ShiftRight,
                order(Side::Sell).with(u32::MAX),
            );
        }
        self.put(slot, icon);
    }

    fn pagination(&mut self, page: usize, pages: usize, dest: impl Fn(usize) -> Action) {
        if page > 0 {
            self.button(
                36,
                Icon::new("spectral_arrow", "Previous page", Yellow).line(format!("Page {page}")),
                dest(page - 1),
            );
        }
        if page + 1 < pages {
            self.button(
                44,
                Icon::new("arrow", "Next page", Yellow).line(format!("Page {}", page + 2)),
                dest(page + 1),
            );
        }
    }
}

fn product_icon(product: &Product) -> Icon {
    let base = label(&product.item);
    let mut icon = if product.name.is_empty() {
        Icon::new(&product.item, &base, White)
    } else {
        Icon::new(&product.item, &product.name, Aqua).line(base)
    };
    if !product.lore.is_empty() {
        icon = icon.line(&product.lore);
    }
    let price = |p: Option<u64>| p.map(money).unwrap_or_else(|| "Disabled".into());
    icon.line("")
        .colored(
            format!("Buy price:  {}", price(product.buy)),
            if product.buy.is_some() { Green } else { Gray },
        )
        .colored(
            format!("Sell price:  {}", price(product.sell)),
            if product.sell.is_some() { Red } else { Gray },
        )
}

fn section_icon(group: &Category) -> Icon {
    let mut icon = Icon::new(&group.icon, &group.name, group.theme.accent());
    if !group.description.is_empty() {
        icon = icon.line(&group.description);
    }
    let pages = group.pages().len();
    let noun = if pages == 1 { "page" } else { "pages" };
    icon.line(format!("{} items  |  {pages} {noun}", group.items.len()))
}

fn short_title(name: &str, limit: usize) -> String {
    if name.chars().count() <= limit {
        return name.into();
    }
    format!("{}...", name.chars().take(limit - 3).collect::<String>())
}

fn page_title(name: &str, page: usize, pages: usize) -> String {
    if pages <= 1 {
        name.into()
    } else {
        format!("{}  |  {}/{pages}", short_title(name, 16), page + 1)
    }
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
            TextComponent::text(&menu.title)
                .color_named(menu.ink)
                .bold(true),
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

    async fn wallet(&self, player: &Player) -> Result<Icon> {
        let balance = self.0.economy.balance(&id(player)).await?;
        Ok(
            Icon::new("gold_ingot", &format!("Balance: {}", money(balance)), Gold)
                .line("/shop balance"),
        )
    }

    pub async fn open_menu(&self, player: &Player) -> Result<()> {
        let c = self.catalog();
        let mut menu = Menu::grid(&c.layout.title, c.revision, c.layout.theme);
        let admin = player.has_permission(ADMIN.into()).await;
        for (g, group) in c
            .groups
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.hidden && !g.items.is_empty())
        {
            let slot = grid_slot(group.slot);
            let mut icon = section_icon(group).line("").line("> Open section");
            if admin {
                icon = icon.colored("Right-click: edit section", LightPurple);
                menu.bind(slot, ClickType::Right, Action::Admin(Editor::Group(g, 0)));
            }
            menu.button(slot, icon, Action::Browse(View::Group(g, 0)));
        }
        if c.products().next().is_none() {
            menu.button(
                22,
                Icon::new("chest", "Player shops", Gold).line("> Browse nearby shops"),
                Action::Browse(View::Players(0)),
            );
        }
        menu.button(
            36,
            Icon::new("oak_sign", "Shop help", Yellow).line("> How to open a player shop"),
            Action::Help,
        );
        menu.navigation();
        menu.button(
            39,
            Icon::new("chest", "Player shops", Gold)
                .line("Chests and barrels in this world")
                .line("> Browse by distance"),
            Action::Browse(View::Players(0)),
        );
        menu.button(40, Icon::new("barrier", "Close shop", Red), Action::Close);
        menu.put(41, self.wallet(player).await?);
        if admin {
            menu.button(
                44,
                Icon::new("comparator", "Shop editor", LightPurple)
                    .line("Admin only")
                    .line("> Edit sections, slots and prices"),
                Action::Admin(Editor::Root),
            );
        }
        self.show(player, menu).await
    }

    pub async fn open_section(&self, player: &Player, name: &str) -> Result<()> {
        let c = self.catalog();
        let name = name.trim().replace('_', " ").to_lowercase();
        let g = c
            .groups
            .iter()
            .position(|g| {
                !g.hidden
                    && !g.items.is_empty()
                    && g.name.trim().to_lowercase().replace('_', " ") == name
            })
            .ok_or("Unknown section. Open /shop to see available sections.")?;
        self.browse(player, &c, View::Group(g, 0)).await
    }

    pub async fn search_menu(&self, player: &Player, query: &str) -> Result<()> {
        if query.is_empty() {
            self.prompt(player, Prompt::Search, "Type an item or section in chat");
            return Ok(());
        }
        if query.chars().count() > 40 {
            return Err("Search for up to 40 characters.".into());
        }
        self.browse(player, &self.catalog(), View::Results(query.into(), 0))
            .await
    }

    async fn browse(&self, player: &Player, c: &Catalog, view: View) -> Result<()> {
        let menu = match view {
            View::Group(g, page) => {
                let section = c
                    .groups
                    .get(g)
                    .filter(|s| !s.hidden && !s.items.is_empty())
                    .ok_or(STALE)?;
                // Preserve editor positions while skipping blank pages for customers.
                let pages = section.pages();
                let number = pages.iter().position(|&p| p == page).unwrap_or(0);
                let page = pages[number];
                let title = page_title(&section.name, number, pages.len());
                let mut menu = Menu::grid(&title, c.revision, section.theme);
                menu.navigation();
                for (i, p) in section
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.slot / PAGE == page)
                {
                    menu.listing(grid_slot(p.slot), g, i, p, View::Group(g, page));
                }
                menu.pagination(number, pages.len(), |n| {
                    Action::Browse(View::Group(g, pages[n]))
                });
                menu.put(41, self.wallet(player).await?);
                if player.has_permission(ADMIN.into()).await {
                    menu.button(
                        39,
                        Icon::new("comparator", "Edit this page", LightPurple),
                        Action::Admin(Editor::Group(g, page)),
                    );
                }
                menu
            }
            View::Results(query, page) => {
                let matches = c.search(&query);
                let pages = matches.len().div_ceil(PAGE);
                let mut menu = Menu::grid(
                    &page_title(&format!("Search: {} found", matches.len()), page, pages),
                    c.revision,
                    c.layout.theme,
                );
                menu.navigation();
                for (n, &(g, i, p)) in matches.iter().skip(page * PAGE).take(PAGE).enumerate() {
                    menu.listing(grid_slot(n), g, i, p, View::Results(query.clone(), page));
                }
                if matches.is_empty() {
                    menu.button(
                        22,
                        Icon::new("paper", "No matches", White)
                            .line(&query)
                            .line("> Try another search"),
                        Action::Search,
                    );
                }
                menu.pagination(page, pages, |n| {
                    Action::Browse(View::Results(query.clone(), n))
                });
                menu
            }
            View::Sell(selected) => sell::menu(player, c, &selected).await?,
            View::Players(page) => self.player_shops(player, c, page),
        };
        self.show(player, menu).await
    }

    fn player_shops(&self, player: &Player, c: &Catalog, page: usize) -> Menu {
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
        let pages = shops.len().div_ceil(PAGE);
        let mut menu = Menu::grid(
            &page_title("Player shops", page, pages),
            c.revision,
            c.layout.theme,
        );
        menu.navigation();
        menu.button(
            39,
            Icon::new("oak_sign", "Open your own shop", Yellow),
            Action::Help,
        );
        for (i, s) in shops.iter().skip(page * PAGE).take(PAGE).enumerate() {
            let p = Product {
                item: s.item.clone(),
                buy: s.buy,
                sell: s.sell,
                ..Product::default()
            };
            let slot = grid_slot(i);
            let icon = product_icon(&p)
                .count(u32::from(s.lot))
                .colored(format!("Per lot of {}", s.lot), Gold)
                .line(format!("{} at {}", s.owner_name, s.chest.coords()));
            if s.chest.nearby(player) && s.owner != id(player) {
                menu.button(
                    slot,
                    icon.line("> Trade here"),
                    Action::Inspect(Box::new(s.clone()), page),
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
        if shops.is_empty() {
            menu.button(
                22,
                Icon::new("oak_sign", "No shops in this world", Yellow)
                    .line("> Learn how to open one"),
                Action::Help,
            );
        }
        menu.pagination(page, pages, |n| Action::Browse(View::Players(n)));
        menu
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
            Prompt::Edit(rev, field) => {
                self.edit_text(player, rev, field, (!cancelled).then_some(text))
                    .await
            }
            Prompt::Search if cancelled => self.open_menu(player).await,
            Prompt::Search => self.search_menu(player, text).await,
        };
        if let Err(e) = result {
            tell(player, &e, Red);
        }
        true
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
            Action::Search => self.search_menu(player, "").await,
            Action::Browse(view) => self.browse(player, &catalog, view).await,
            Action::Help => {
                tell(player, commands::HELP, Gold);
                Ok(())
            }
            Action::Inspect(shop, page) => self.chest_order(player, &shop, page).await,
            Action::Choose(order) => self.checkout(player, &catalog, order).await,
            Action::Stacks(order) => self.stacks(player, &catalog, order).await,
            Action::SellBatch(selection) => {
                self.sell_batch(server, player, &catalog, &selection)
                    .await?;
                sound(player, Sound::EntityExperienceOrbPickup);
                Ok(())
            }
            Action::Confirm(order) => {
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
                if matches!(order.listing, Listing::Catalog(..))
                    && self.catalog().revision == revision
                {
                    self.browse(player, &catalog, order.from).await?;
                }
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
            {
                return true;
            }
            let slot = e.raw_slot as usize;
            let picker = session.picker.filter(|_| {
                (27..63).contains(&slot)
                    && matches!(e.click_type, ClickType::Left | ClickType::Right)
            });
            (
                session.nonce,
                session.revision,
                session.action(slot, e.click_type).cloned(),
                picker,
            )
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
        // Closing the inventory fires another event. Leave the blocking handler first.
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
