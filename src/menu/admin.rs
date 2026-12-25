use super::*;
use crate::catalog::{MAX_CATEGORIES, MAX_PRODUCTS, check_text};
use crate::inventory;
use crate::model::price;

#[derive(Clone, Copy)]
pub enum Picker {
    Category(usize),
    Icon(usize),
    Product(usize, usize),
}

impl Picker {
    pub(super) fn pick(self, item: String) -> Editor {
        match self {
            Self::Category(slot) => Editor::NewGroup(slot, item),
            Self::Icon(g) => Editor::SetIcon(g, item),
            Self::Product(g, slot) => Editor::Product(Draft {
                group: g,
                index: None,
                product: Product {
                    item,
                    slot,
                    buy: Some(100),
                    sell: None,
                    ..Product::default()
                },
            }),
        }
    }
}

#[derive(Clone)]
pub struct Draft {
    group: usize,
    index: Option<usize>,
    product: Product,
}

#[derive(Clone)]
pub enum Field {
    Title,
    Item(Picker),
    Section(usize),
    Description(usize),
    Name(Draft),
    Lore(Draft),
}

#[derive(Clone)]
pub(super) enum Editor {
    Root,
    Pick(Picker),
    NewGroup(usize, String),
    Group(usize, usize),
    Text(Field),
    Palette(Option<usize>),
    Paint(Option<usize>, Theme),
    Templates(bool),
    SetIcon(usize, String),
    Toggle(usize),
    Arrange(usize, Option<usize>, usize),
    Move(usize, Option<usize>, usize),
    Destination(usize, usize),
    Transfer(usize, usize, usize, usize),
    Adjust(usize),
    Preview(usize, i16),
    Apply(usize, i16),
    Product(Draft),
    Price(Draft, Side, String),
    Save(Draft),
    Delete(usize, Option<usize>),
    ConfirmDelete(usize, Option<usize>),
}

fn admin(edit: Editor) -> Action {
    Action::Admin(edit)
}

fn root(c: &Catalog) -> Menu {
    let mut menu = Menu::grid("Editor  |  Sections", c.revision, c.layout.theme);
    menu.button(
        4,
        Icon::new("name_tag", "Rename main menu", Aqua).line(&c.layout.title),
        admin(Editor::Text(Field::Title)),
    );
    for pos in 0..MAX_CATEGORIES {
        let slot = grid_slot(pos);
        if let Some((g, group)) = c
            .groups
            .iter()
            .enumerate()
            .find(|(_, group)| group.slot == pos)
        {
            let status = if group.hidden {
                "Hidden"
            } else if group.items.is_empty() {
                "Empty"
            } else {
                "Visible"
            };
            let icon = section_icon(group)
                .colored(status, if status == "Visible" { Green } else { Red })
                .line("> Left-click: edit section")
                .line("> Right-click: move or swap");
            menu.button(slot, icon, admin(Editor::Group(g, 0)));
            menu.bind(slot, ClickType::Right, admin(Editor::Arrange(g, None, 0)));
        } else {
            menu.button(
                slot,
                Icon::new("light_gray_stained_glass_pane", "Add section here", Green)
                    .line("> Choose an icon from your inventory"),
                admin(Editor::Pick(Picker::Category(pos))),
            );
        }
    }
    menu.button(
        38,
        Icon::new("bookshelf", "Add starter sections", Gold)
            .line("Keeps current sections and prices.")
            .line("> Preview additions"),
        admin(Editor::Templates(false)),
    );
    menu.button(
        40,
        Icon::new("nether_star", "View live shop", Aqua),
        Action::Home,
    );
    menu.button(
        42,
        Icon::new("painting", "Main menu colors", LightPurple),
        admin(Editor::Palette(None)),
    );
    menu
}

fn palette(c: &Catalog, group: Option<usize>) -> Menu {
    let mut menu = Menu::new("Choose a frame", c.revision);
    for (i, (theme, name)) in [
        (Theme::Slate, "Slate"),
        (Theme::Forest, "Forest"),
        (Theme::Ocean, "Ocean"),
        (Theme::Amber, "Amber"),
        (Theme::Cherry, "Cherry"),
        (Theme::Amethyst, "Amethyst"),
        (Theme::Clear, "No border"),
    ]
    .into_iter()
    .enumerate()
    {
        menu.button(
            10 + i,
            Icon::new(theme.pane().unwrap_or("glass"), name, theme.accent()),
            admin(Editor::Paint(group, theme)),
        );
    }
    menu.back(admin(group.map_or(Editor::Root, |g| Editor::Group(g, 0))));
    menu
}

fn arrange(c: &Catalog, g: usize, index: Option<usize>, page: usize) -> Menu {
    let section = &c.groups[g];
    let (name, current, theme, back) = match index {
        Some(i) => {
            let p = &section.items[i];
            (
                label(&p.item),
                p.slot,
                section.theme,
                Editor::Group(g, p.slot / PAGE),
            )
        }
        None => (
            section.name.clone(),
            section.slot,
            c.layout.theme,
            Editor::Root,
        ),
    };
    let mut menu = Menu::grid(
        &format!("Place in slot  |  {}", page + 1),
        c.revision,
        theme,
    );
    for pos in page * PAGE..(page + 1) * PAGE {
        let occupied = if index.is_some() {
            section
                .items
                .iter()
                .find(|p| p.slot == pos)
                .map(product_icon)
        } else {
            c.groups.iter().find(|s| s.slot == pos).map(section_icon)
        };
        let slot = grid_slot(pos);
        if pos == current {
            menu.put(
                slot,
                Icon::new("lime_stained_glass", &name, Green).line("Current slot"),
            );
            continue;
        }
        let icon = match occupied {
            Some(icon) => icon.line(format!("> Swap with {name}")),
            None => Icon::new("light_gray_stained_glass_pane", "Move here", Green).line(&name),
        };
        menu.button(slot, icon, admin(Editor::Move(g, index, pos)));
    }
    menu.button(40, Icon::new("barrier", "Cancel move", Red), admin(back));
    if index.is_some() {
        menu.pagination(page, MAX_PRODUCTS / PAGE, |n| {
            admin(Editor::Arrange(g, index, n))
        });
    }
    menu
}

fn swap_slot<'a>(slots: impl Iterator<Item = &'a mut usize>, current: usize, next: usize) {
    for slot in slots {
        if *slot == current {
            *slot = next;
        } else if *slot == next {
            *slot = current;
        }
    }
}

fn category(c: &Catalog, g: usize, page: usize) -> Menu {
    let group = &c.groups[g];
    let mut menu = Menu::grid(
        &format!("Edit: {}  |  {}", short_title(&group.name, 14), page + 1),
        c.revision,
        group.theme,
    );
    menu.button(
        40,
        Icon::new("nether_star", "All sections", Yellow),
        admin(Editor::Root),
    );
    menu.button(
        0,
        Icon::new("name_tag", "Rename section", Aqua)
            .line(&group.name)
            .line("> Enter a new name in chat"),
        admin(Editor::Text(Field::Section(g))),
    );
    menu.button(
        4,
        Icon::new(&group.icon, "Change icon", Gold),
        admin(Editor::Pick(Picker::Icon(g))),
    );
    menu.button(
        7,
        Icon::new(
            if group.hidden { "gray_dye" } else { "lime_dye" },
            if group.hidden {
                "Show section"
            } else {
                "Hide section"
            },
            Yellow,
        ),
        admin(Editor::Toggle(g)),
    );
    menu.button(
        8,
        Icon::new("tnt", "Delete section", Red).line("Confirmation required"),
        admin(Editor::Delete(g, None)),
    );
    menu.button(
        1,
        Icon::new("writable_book", "Section description", Yellow).line(&group.description),
        admin(Editor::Text(Field::Description(g))),
    );
    menu.button(
        2,
        Icon::new("painting", "Section colors", LightPurple),
        admin(Editor::Palette(Some(g))),
    );
    menu.button(
        6,
        Icon::new("piston", "Move section", Yellow),
        admin(Editor::Arrange(g, None, 0)),
    );
    if !group.hidden && !group.items.is_empty() {
        menu.button(
            42,
            Icon::new("ender_eye", "View live section", Aqua),
            Action::Browse(View::Group(g, page)),
        );
    }
    if !group.items.is_empty() {
        menu.button(
            38,
            Icon::new("gold_block", "Adjust all prices", Gold)
                .line("Change buy and sell prices together.")
                .line("> Preview percentage changes"),
            admin(Editor::Adjust(g)),
        );
    }
    for pos in page * PAGE..(page + 1) * PAGE {
        let slot = grid_slot(pos);
        if let Some((i, p)) = group.items.iter().enumerate().find(|(_, p)| p.slot == pos) {
            let draft = Draft {
                group: g,
                index: Some(i),
                product: p.clone(),
            };
            menu.button(
                slot,
                product_icon(p)
                    .line("> Left-click: edit listing")
                    .line("> Right-click: move or swap"),
                admin(Editor::Product(draft)),
            );
            menu.bind(
                slot,
                ClickType::Right,
                admin(Editor::Arrange(g, Some(i), page)),
            );
        } else {
            menu.button(
                slot,
                Icon::new("light_gray_stained_glass_pane", "Add item here", Green)
                    .line("> Select a sample from your inventory"),
                admin(Editor::Pick(Picker::Product(g, pos))),
            );
        }
    }
    menu.pagination(page, MAX_PRODUCTS / PAGE, |n| admin(Editor::Group(g, n)));
    menu
}

fn listing_dialog(c: &Catalog, draft: Draft) -> Menu {
    if draft.index.is_some() {
        return edit_product(c, draft);
    }
    let key = draft.product.item.trim_start_matches("minecraft:");
    for (g, section) in c.groups.iter().enumerate() {
        let Some((i, existing)) = section
            .items
            .iter()
            .enumerate()
            .find(|(_, p)| p.item.trim_start_matches("minecraft:") == key)
        else {
            continue;
        };
        let mut menu = Menu::new("Already listed", c.revision);
        let pos = draft.product.slot;
        menu.put(
            13,
            product_icon(existing).line(format!(
                "{}  |  Page {}",
                section.name,
                existing.slot / PAGE + 1
            )),
        );
        menu.back(admin(Editor::Group(draft.group, pos / PAGE)));
        menu.button(
            11,
            Icon::new("writable_book", "Edit existing listing", Aqua).line(&section.name),
            admin(Editor::Product(Draft {
                group: g,
                index: Some(i),
                product: existing.clone(),
            })),
        );
        let target = &c.groups[draft.group];
        let mut icon = Icon::new("piston", "Move to selected slot", Yellow)
            .line(format!("{}  |  Page {}", target.name, pos / PAGE + 1))
            .line("Keeps prices, name and description.");
        if section.hidden && !target.hidden {
            icon = icon.colored("Players will see this listing.", Red);
        }
        menu.button(15, icon, admin(Editor::Transfer(g, i, draft.group, pos)));
        return menu;
    }
    edit_product(c, draft)
}

fn edit_product(c: &Catalog, draft: Draft) -> Menu {
    let mut menu = Menu::new("Editor  |  Item prices", c.revision);
    let g = draft.group;
    let page = draft.product.slot / PAGE;
    menu.back(admin(Editor::Group(g, page)));
    menu.button(
        0,
        Icon::new("name_tag", "Display name", Aqua).line("Only changes the menu label"),
        admin(Editor::Text(Field::Name(draft.clone()))),
    );
    menu.button(
        1,
        Icon::new("writable_book", "Item description", Yellow).line("Add a line above the prices"),
        admin(Editor::Text(Field::Lore(draft.clone()))),
    );
    if let Some(i) = draft.index
        && draft.product == c.groups[g].items[i]
    {
        menu.button(
            6,
            Icon::new("piston", "Move or swap slots", Yellow),
            admin(Editor::Arrange(g, Some(i), page)),
        );
        if c.groups.len() > 1 {
            menu.button(
                4,
                Icon::new("chest", "Move to section", Yellow).line("> Choose destination"),
                admin(Editor::Destination(g, i)),
            );
        }
        menu.button(
            8,
            Icon::new("tnt", "Remove listing", Red).line("Confirmation required"),
            admin(Editor::Delete(g, Some(i))),
        );
    }
    let p = &draft.product;
    menu.put(13, product_icon(p));
    for (slot, side, item, name, hint) in [
        (
            11,
            Side::Buy,
            "gold_ingot",
            "Buy price",
            "What a player pays",
        ),
        (
            15,
            Side::Sell,
            "emerald",
            "Sell price",
            "What a player receives",
        ),
    ] {
        let value = p.price(side).map(money).unwrap_or_else(|| "off".into());
        menu.button(
            slot,
            Icon::new(item, &format!("{name}: {value}"), Aqua)
                .line(hint)
                .line("> Open price keypad"),
            admin(Editor::Price(draft.clone(), side, String::new())),
        );
    }
    menu.button(
        22,
        Icon::new("lime_stained_glass", "Save listing", Green)
            .line(p.description())
            .line("> Apply to the live shop"),
        admin(Editor::Save(draft)),
    );
    menu
}

fn destination(c: &Catalog, g: usize, i: usize) -> Menu {
    let mut menu = Menu::grid("Move to section", c.revision, c.layout.theme);
    menu.button(
        40,
        Icon::new("arrow", "Back", Yellow),
        admin(Editor::Group(g, c.groups[g].items[i].slot / PAGE)),
    );
    let item = label(&c.groups[g].items[i].item);
    for (target, group) in c.groups.iter().enumerate() {
        let slot = grid_slot(group.slot);
        let icon = Icon::new(&group.icon, &group.name, Gold);
        if g == target {
            menu.put(slot, icon.line("Current section"));
        } else if let Some(pos) = group.free_slot() {
            let visibility = if group.hidden { "Hidden" } else { "Visible" };
            menu.button(
                slot,
                icon.line(visibility).line(format!("> Move {item} here")),
                admin(Editor::Transfer(g, i, target, pos)),
            );
        } else {
            menu.put(slot, icon.line("Section full"));
        }
    }
    menu
}

fn adjust(c: &Catalog, g: usize) -> Menu {
    let mut menu = Menu::new("Adjust section prices", c.revision);
    menu.back(admin(Editor::Group(g, 0)));
    let group = &c.groups[g];
    menu.put(
        13,
        Icon::new(&group.icon, &group.name, Gold)
            .line("Applies to all enabled prices.")
            .line("Rounds to the nearest cent."),
    );
    for (slot, change) in [(10, -25i16), (11, -10), (15, 10), (16, 25)] {
        let (pane, color) = if change < 0 {
            ("red_stained_glass_pane", Red)
        } else {
            ("lime_stained_glass_pane", Green)
        };
        menu.button(
            slot,
            Icon::new(pane, &format!("{change:+}%"), color)
                .count(u32::from(change.unsigned_abs()))
                .line("> Preview changes"),
            admin(Editor::Preview(g, change)),
        );
    }
    menu
}

fn preview(c: &Catalog, g: usize, percent: i16) -> Result<Menu> {
    let group = &c.groups[g];
    let mut changed = group.clone();
    changed.adjust_prices(percent)?;
    let mut menu = Menu::new(&format!("Confirm {percent:+}% change"), c.revision);
    let count = group.items.len().min(5);
    for (n, (from, to)) in group
        .items
        .iter()
        .zip(&changed.items)
        .take(count)
        .enumerate()
    {
        menu.put(
            9 + (9 - count) / 2 + n,
            Icon::new(&from.item, &label(&from.item), Aqua)
                .line(format!("Now: {}", from.description()))
                .line(format!("New: {}", to.description())),
        );
    }
    menu.button(
        21,
        Icon::new("red_stained_glass", "Cancel", Red),
        admin(Editor::Adjust(g)),
    );
    menu.button(
        23,
        Icon::new(
            "lime_stained_glass",
            &format!("Apply {percent:+}% to {}", group.name),
            Green,
        )
        .line(format!(
            "All {} listings, including other pages",
            group.items.len()
        ))
        .line("Disabled prices stay off."),
        admin(Editor::Apply(g, percent)),
    );
    Ok(menu)
}

fn append_digit(input: &str, key: char) -> Option<String> {
    if key == '.' && input.contains('.') {
        return None;
    }
    if input
        .split_once('.')
        .is_some_and(|(_, part)| part.len() >= 2)
        || (!input.contains('.') && input.len() >= 10 && key != '.')
    {
        return None;
    }
    if input.is_empty() && key == '.' {
        return Some("0.".into());
    }
    if input == "0" && key != '.' {
        return Some(key.to_string());
    }
    Some(format!("{input}{key}"))
}

fn keypad(c: &Catalog, draft: Draft, side: Side, input: &str) -> Menu {
    let title = if side == Side::Buy { "Buy" } else { "Sell" };
    let display = if input.is_empty() { "0" } else { input };
    let mut menu = Menu::new(&format!("{title} price  |  ${display}"), c.revision);
    let prev = draft
        .product
        .price(side)
        .map(money)
        .unwrap_or_else(|| "off".into());
    menu.put(
        4,
        Icon::new(&draft.product.item, &format!("${display}"), Gold)
            .line(format!("Previous price: {prev}")),
    );
    menu.back(admin(Editor::Product(draft.clone())));
    let enter = |value| admin(Editor::Price(draft.clone(), side, value));
    for (i, key) in "1234567890.".chars().enumerate() {
        let slot = if i < 9 { 9 + i } else { 10 + i };
        let icon = Icon::new(
            if key == '.' { "gold_nugget" } else { "paper" },
            &key.to_string(),
            White,
        )
        .count(key.to_digit(10).unwrap_or(1));
        if let Some(next) = append_digit(input, key) {
            menu.button(slot, icon, enter(next));
        } else {
            menu.put(slot, icon);
        }
    }
    menu.button(
        21,
        Icon::new("shears", "Backspace", Yellow),
        enter(input[..input.len().saturating_sub(1)].to_string()),
    );
    menu.button(
        22,
        Icon::new("sponge", "Clear", Yellow),
        enter(String::new()),
    );
    let set = |value| {
        let mut updated = draft.clone();
        match side {
            Side::Buy => updated.product.buy = value,
            Side::Sell => updated.product.sell = value,
        }
        admin(Editor::Product(updated))
    };
    menu.button(
        24,
        Icon::new("barrier", &format!("Disable {title}"), Red),
        set(None),
    );
    if let Ok(cents) = price(input) {
        menu.button(
            26,
            Icon::new(
                "lime_stained_glass",
                &format!("Use {}", money(cents)),
                Green,
            ),
            set(Some(cents)),
        );
    } else {
        menu.put(
            26,
            Icon::new("gray_stained_glass", "Enter a positive price", Gray),
        );
    }
    menu
}

impl Shops {
    pub async fn open_editor(&self, player: &Player) -> Result<()> {
        self.edit(player, &self.catalog(), Editor::Root).await
    }

    pub(super) async fn edit(&self, player: &Player, c: &Catalog, edit: Editor) -> Result<()> {
        if !player.has_permission(ADMIN.into()).await {
            return Err("Only an admin can edit the shop.".into());
        }
        let rev = c.revision;
        if self.catalog().revision != rev {
            return Err(STALE.into());
        }
        let menu = match edit {
            Editor::Root => root(c),
            Editor::Group(g, n) => category(c, g, n),
            Editor::Arrange(g, index, page) => arrange(c, g, index, page),
            Editor::Palette(group) => palette(c, group),
            Editor::Paint(Some(g), theme) => {
                self.edit_catalog(rev, |groups| groups[g].theme = theme)?;
                category(&self.catalog(), g, 0)
            }
            Editor::Paint(None, theme) => {
                let mut layout = c.layout.clone();
                layout.theme = theme;
                self.edit_layout(rev, layout)?;
                root(&self.catalog())
            }
            Editor::Templates(apply) => {
                let additions = c.additions()?;
                if additions.is_empty() {
                    tell(
                        player,
                        "No missing starter sections fit in this shop.",
                        Yellow,
                    );
                    root(c)
                } else if apply {
                    self.edit_catalog(rev, |groups| groups.extend(additions))?;
                    tell(
                        player,
                        "Added starter sections. Existing sections are unchanged.",
                        Green,
                    );
                    root(&self.catalog())
                } else {
                    let mut menu = Menu::grid("Preview new sections", rev, c.layout.theme);
                    for group in &additions {
                        menu.put(grid_slot(group.slot), section_icon(group));
                    }
                    menu.button(
                        38,
                        Icon::new("red_stained_glass", "Cancel", Red),
                        admin(Editor::Root),
                    );
                    menu.button(
                        42,
                        Icon::new(
                            "lime_stained_glass",
                            &format!("Add {} sections", additions.len()),
                            Green,
                        )
                        .line("Publishes the new items at starter prices.")
                        .line("Existing sections stay unchanged."),
                        admin(Editor::Templates(true)),
                    );
                    menu
                }
            }
            Editor::Product(draft) => listing_dialog(c, draft),
            Editor::Price(draft, side, input) => keypad(c, draft, side, &input),
            Editor::Pick(picker) => {
                let mut menu = Menu::new("Select an inventory item", rev);
                menu.session.picker = Some(picker);
                menu.button(
                    22,
                    Icon::new("name_tag", "Enter an item ID", Aqua)
                        .line("No sample needed.")
                        .line("> Example: cherry_sapling"),
                    admin(Editor::Text(Field::Item(picker))),
                );
                menu.put(
                    13,
                    Icon::new("hopper", "Click an item below", Gold)
                        .line("Choose a plain item in your inventory.")
                        .line("The sample stays in your inventory."),
                );
                menu.back(admin(match picker {
                    Picker::Category(_) => Editor::Root,
                    Picker::Icon(g) => Editor::Group(g, 0),
                    Picker::Product(g, pos) => Editor::Group(g, pos / PAGE),
                }));
                menu
            }
            Editor::NewGroup(slot, icon) => {
                inventory::validate_item(&icon).await?;
                let mut name: String = label(&icon).chars().take(20).collect();
                let mut n = 1;
                while c
                    .groups
                    .iter()
                    .any(|g| g.name.trim().eq_ignore_ascii_case(&name))
                {
                    name = format!("Section {n}");
                    n += 1;
                }
                let group = Category {
                    name,
                    slot,
                    description: String::new(),
                    theme: c.layout.theme,
                    icon,
                    hidden: false,
                    items: vec![],
                };
                self.edit_catalog(rev, |groups| groups.push(group))?;
                category(&self.catalog(), c.groups.len(), 0)
            }
            Editor::SetIcon(g, item) => {
                inventory::validate_item(&item).await?;
                self.edit_catalog(rev, |groups| groups[g].icon = item)?;
                category(&self.catalog(), g, 0)
            }
            Editor::Text(field) => {
                let prompt = match field {
                    Field::Title => "Enter the shop title (24 characters)",
                    Field::Item(_) => "Enter a vanilla item ID (e.g. cherry_sapling)",
                    Field::Section(_) => "Enter the section name (20 characters)",
                    Field::Description(_) | Field::Lore(_) => {
                        "Enter a description (48 characters, - to clear)"
                    }
                    Field::Name(_) => "Enter a display name (32 characters, - to clear)",
                };
                self.prompt(player, Prompt::Edit(rev, field), prompt);
                return Ok(());
            }
            Editor::Toggle(g) => {
                self.edit_catalog(rev, |groups| groups[g].hidden = !groups[g].hidden)?;
                category(&self.catalog(), g, 0)
            }
            Editor::Move(g, Some(i), next) => {
                let current = c.groups[g].items[i].slot;
                self.edit_catalog(rev, |groups| {
                    swap_slot(
                        groups[g].items.iter_mut().map(|p| &mut p.slot),
                        current,
                        next,
                    )
                })?;
                category(&self.catalog(), g, next / PAGE)
            }
            Editor::Move(g, None, next) => {
                let current = c.groups[g].slot;
                self.edit_catalog(rev, |groups| {
                    swap_slot(groups.iter_mut().map(|s| &mut s.slot), current, next)
                })?;
                root(&self.catalog())
            }
            Editor::Destination(g, i) => destination(c, g, i),
            Editor::Transfer(g, i, target, slot) => {
                self.edit_catalog(rev, |groups| {
                    let mut item = groups[g].items.remove(i);
                    item.slot = slot;
                    groups[target].items.push(item);
                })?;
                category(&self.catalog(), target, slot / PAGE)
            }
            Editor::Adjust(g) => adjust(c, g),
            Editor::Preview(g, percent) => preview(c, g, percent)?,
            Editor::Apply(g, percent) => {
                let mut updated = c.groups[g].clone();
                updated.adjust_prices(percent)?;
                self.edit_catalog(rev, |groups| groups[g] = updated)?;
                category(&self.catalog(), g, 0)
            }
            Editor::Save(draft) => {
                let g = draft.group;
                let page = draft.product.slot / PAGE;
                let saved = self.edit_catalog(rev, |groups| {
                    if let Some(i) = draft.index {
                        groups[g].items[i] = draft.product.clone();
                    } else {
                        groups[g].items.push(draft.product.clone());
                    }
                });
                match saved {
                    Ok(()) => {
                        tell(player, "Listing saved.", Green);
                        category(&self.catalog(), g, page)
                    }
                    Err(e) if e != STALE => {
                        tell(player, &e, Red);
                        edit_product(c, draft)
                    }
                    Err(e) => return Err(e),
                }
            }
            Editor::Delete(g, index) => {
                let group = &c.groups[g];
                let mut menu = Menu::new("Confirm deletion", rev);
                let icon = if let Some(i) = index {
                    product_icon(&group.items[i])
                } else {
                    Icon::new(&group.icon, &group.name, Gold)
                        .line(format!("Including {} listings", group.items.len()))
                };
                menu.put(13, icon);
                menu.button(
                    11,
                    Icon::new("gray_stained_glass", "Keep", White),
                    admin(Editor::Group(
                        g,
                        index.map_or(0, |i| group.items[i].slot / PAGE),
                    )),
                );
                menu.button(
                    15,
                    Icon::new("red_stained_glass", "Delete permanently", Red),
                    admin(Editor::ConfirmDelete(g, index)),
                );
                menu
            }
            Editor::ConfirmDelete(g, Some(i)) => {
                self.edit_catalog(rev, |groups| {
                    groups[g].items.remove(i);
                })?;
                category(&self.catalog(), g, c.groups[g].items[i].slot / PAGE)
            }
            Editor::ConfirmDelete(g, None) => {
                self.edit_catalog(rev, |groups| {
                    groups.remove(g);
                })?;
                root(&self.catalog())
            }
        };
        self.show(player, menu).await
    }

    pub(super) async fn edit_text(
        &self,
        player: &Player,
        revision: u64,
        field: Field,
        input: Option<&str>,
    ) -> Result<()> {
        if !player.has_permission(ADMIN.into()).await {
            return Err("Editor access denied.".into());
        }
        let c = self.catalog();
        if revision != c.revision {
            return Err(STALE.into());
        }
        let name_field = matches!(field, Field::Name(_));
        let edit = match field {
            Field::Item(picker) => {
                if let Some(text) = input {
                    let item = text.to_ascii_lowercase().replace(' ', "_");
                    let item = item.strip_prefix("minecraft:").unwrap_or(&item);
                    check_text(item, 64)?;
                    inventory::validate_item(item).await?;
                    picker.pick(item.into())
                } else {
                    Editor::Pick(picker)
                }
            }
            Field::Title => {
                if let Some(name) = input {
                    let mut layout = c.layout.clone();
                    layout.title = name.into();
                    self.edit_layout(revision, layout)?;
                }
                Editor::Root
            }
            Field::Section(g) => {
                if let Some(name) = input {
                    self.edit_catalog(revision, |groups| groups[g].name = name.into())?;
                }
                Editor::Group(g, 0)
            }
            Field::Description(g) => {
                if let Some(text) = input {
                    self.edit_catalog(revision, |groups| {
                        groups[g].description = optional_text(text)
                    })?;
                }
                Editor::Group(g, 0)
            }
            Field::Name(mut draft) | Field::Lore(mut draft) => {
                if let Some(text) = input {
                    let (target, limit) = if name_field {
                        (&mut draft.product.name, 32)
                    } else {
                        (&mut draft.product.lore, 48)
                    };
                    match check_text(text, limit) {
                        Ok(()) => *target = optional_text(text),
                        Err(e) => tell(player, &e, Red),
                    }
                }
                Editor::Product(draft)
            }
        };
        let latest = self.catalog();
        if matches!(
            edit,
            Editor::Product(_) | Editor::NewGroup(..) | Editor::SetIcon(..) | Editor::Pick(_)
        ) && latest.revision != revision
        {
            return Err(STALE.into());
        }
        self.edit(player, &latest, edit).await
    }
}

fn optional_text(text: &str) -> String {
    if text == "-" {
        String::new()
    } else {
        text.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_occupied_slots_and_moves_to_empty_pages() {
        let mut slots = [0, 7, 22];
        swap_slot(slots.iter_mut(), 0, 7);
        assert_eq!(slots, [7, 0, 22]);
        swap_slot(slots.iter_mut(), 0, 99);
        assert_eq!(slots, [7, 99, 22]);
    }

    #[test]
    fn keypad_keeps_at_most_two_decimal_places() {
        assert_eq!(append_digit("", '.').as_deref(), Some("0."));
        assert_eq!(append_digit("0", '7').as_deref(), Some("7"));
        assert_eq!(append_digit("9.1", '5').as_deref(), Some("9.15"));
        assert!(append_digit("9.1", '.').is_none());
        assert!(append_digit("9.15", '2').is_none());
    }
}
