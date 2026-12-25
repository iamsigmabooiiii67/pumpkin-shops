use super::*;
use crate::catalog::{Category, MAX_CATEGORIES, MAX_PRODUCTS};
use crate::model::price;

#[derive(Clone, Copy)]
pub(super) enum Picker {
    Category,
    Icon(usize),
    Product(usize),
}

impl Picker {
    pub(super) fn pick(self, item: String) -> Editor {
        match self {
            Self::Category => Editor::NewGroup(item),
            Self::Icon(g) => Editor::SetIcon(g, item),
            Self::Product(g) => Editor::Product(Draft {
                group: g,
                index: None,
                product: Product {
                    item,
                    buy: Some(100),
                    sell: None,
                },
            }),
        }
    }
}

#[derive(Clone)]
pub(super) struct Draft {
    group: usize,
    index: Option<usize>,
    product: Product,
}

#[derive(Clone)]
pub(super) enum Editor {
    Root,
    Pick(Picker),
    NewGroup(String),
    Group(usize, usize),
    Rename(usize),
    SetIcon(usize, String),
    Toggle(usize),
    Move(usize, Option<usize>, usize),
    Destination(usize, usize),
    Transfer(usize, usize, usize),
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
    let mut menu = Menu::new("Editor  |  Categories", c.revision);
    menu.back(Action::Home);
    for (g, group) in c.groups.iter().enumerate() {
        menu.button(
            centered(c.groups.len()) + g,
            Icon::new(&group.icon, &group.name, Gold)
                .line(if group.hidden { "Hidden" } else { "Visible" })
                .line(format!("{} items", group.items.len()))
                .line("> Manage category"),
            admin(Editor::Group(g, 0)),
        );
    }
    if c.groups.len() < MAX_CATEGORIES {
        menu.button(
            22,
            Icon::new("lime_dye", "Add category", Green)
                .line("> Choose an icon from your inventory"),
            admin(Editor::Pick(Picker::Category)),
        );
    }
    menu
}

fn move_buttons(menu: &mut Menu, group: usize, index: Option<usize>, length: usize) {
    let pos = index.unwrap_or(group);
    if pos > 0 {
        menu.button(
            2,
            Icon::new("spectral_arrow", "Move left", Yellow),
            admin(Editor::Move(group, index, pos - 1)),
        );
    }
    if pos + 1 < length {
        menu.button(
            6,
            Icon::new("arrow", "Move right", Yellow),
            admin(Editor::Move(group, index, pos + 1)),
        );
    }
}

fn category(c: &Catalog, g: usize, page: usize) -> Menu {
    let group = &c.groups[g];
    let mut menu = Menu::new(&format!("Edit  |  {}", group.name), c.revision);
    menu.back(admin(Editor::Root));
    menu.button(
        0,
        Icon::new("name_tag", "Rename category", Aqua).line("> Enter a new name in chat"),
        admin(Editor::Rename(g)),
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
                "Show category"
            } else {
                "Hide category"
            },
            Yellow,
        ),
        admin(Editor::Toggle(g)),
    );
    menu.button(
        8,
        Icon::new("tnt", "Delete category", Red).line("Confirmation required"),
        admin(Editor::Delete(g, None)),
    );
    move_buttons(&mut menu, g, None, c.groups.len());
    if !group.items.is_empty() {
        menu.button(
            20,
            Icon::new("gold_block", "Adjust all prices", Gold)
                .line("Change buy and sell prices together.")
                .line("> Preview percentage changes"),
            admin(Editor::Adjust(g)),
        );
    }
    let page = page.min(group.items.len().saturating_sub(1) / PAGE);
    if let Some(items) = group.items.chunks(PAGE).nth(page) {
        for (i, p) in items.iter().enumerate() {
            let draft = Draft {
                group: g,
                index: Some(page * PAGE + i),
                product: p.clone(),
            };
            menu.button(
                centered(items.len()) + i,
                product_icon(p).line("> Edit item"),
                admin(Editor::Product(draft)),
            );
        }
    } else {
        menu.put(
            13,
            Icon::new("paper", "No items yet", Gray).line("Add an item with the emerald."),
        );
    }
    if group.items.len() < MAX_PRODUCTS {
        menu.button(
            26,
            Icon::new("emerald", "Add item", Green).line("> Select an inventory item"),
            admin(Editor::Pick(Picker::Product(g))),
        );
    }
    menu.pagination(page, group.items.len(), |n| admin(Editor::Group(g, n)));
    menu
}

fn edit_product(c: &Catalog, draft: Draft) -> Menu {
    let mut menu = Menu::new("Editor  |  Item prices", c.revision);
    let g = draft.group;
    let page = draft.index.unwrap_or(0) / PAGE;
    menu.back(admin(Editor::Group(g, page)));
    if let Some(i) = draft.index
        && draft.product == c.groups[g].items[i]
    {
        move_buttons(&mut menu, g, Some(i), c.groups[g].items.len());
        if c.groups.len() > 1 {
            menu.button(
                4,
                Icon::new("chest", "Move to category", Yellow).line("> Choose destination"),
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
    let mut menu = Menu::new("Move to category", c.revision);
    menu.back(admin(Editor::Group(g, i / PAGE)));
    let item = label(&c.groups[g].items[i].item);
    for (target, group) in c.groups.iter().enumerate() {
        let slot = centered(c.groups.len()) + target;
        let icon = Icon::new(&group.icon, &group.name, Gold);
        if g == target {
            menu.put(slot, icon.line("Current category"));
        } else if group.items.len() >= MAX_PRODUCTS {
            menu.put(slot, icon.line("Category full"));
        } else {
            let visibility = if group.hidden { "Hidden" } else { "Visible" };
            menu.button(
                slot,
                icon.line(visibility).line(format!("> Move {item} here")),
                admin(Editor::Transfer(g, i, target)),
            );
        }
    }
    menu
}

fn adjust(c: &Catalog, g: usize) -> Menu {
    let mut menu = Menu::new("Adjust category prices", c.revision);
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
            centered(count) + n,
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
            Editor::Product(draft) => edit_product(c, draft),
            Editor::Price(draft, side, input) => keypad(c, draft, side, &input),
            Editor::Pick(picker) => {
                let mut menu = Menu::new("Select an inventory item", rev);
                menu.session.picker = Some(picker);
                menu.put(
                    13,
                    Icon::new("hopper", "Click an item below", Gold)
                        .line("Choose a plain item in your inventory.")
                        .line("The sample stays in your inventory."),
                );
                menu.back(admin(match picker {
                    Picker::Category => Editor::Root,
                    Picker::Icon(g) | Picker::Product(g) => Editor::Group(g, 0),
                }));
                menu
            }
            Editor::NewGroup(icon) => {
                inventory::validate_item(&icon).await?;
                let group = Category {
                    name: label(&icon).chars().take(20).collect(),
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
            Editor::Rename(g) => {
                self.prompt(
                    player,
                    Prompt::Rename(rev, g),
                    "Type the new category name in chat",
                );
                return Ok(());
            }
            Editor::Toggle(g) => {
                self.edit_catalog(rev, |groups| groups[g].hidden = !groups[g].hidden)?;
                category(&self.catalog(), g, 0)
            }
            Editor::Move(g, Some(i), next) => {
                self.edit_catalog(rev, |groups| groups[g].items.swap(i, next))?;
                category(&self.catalog(), g, next / PAGE)
            }
            Editor::Move(g, None, next) => {
                self.edit_catalog(rev, |groups| groups.swap(g, next))?;
                root(&self.catalog())
            }
            Editor::Destination(g, i) => destination(c, g, i),
            Editor::Transfer(g, i, target) => {
                let page = c.groups[target].items.len() / PAGE;
                self.edit_catalog(rev, |groups| {
                    let item = groups[g].items.remove(i);
                    groups[target].items.push(item);
                })?;
                category(&self.catalog(), target, page)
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
                let index = draft.index.unwrap_or(c.groups[g].items.len());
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
                        category(&self.catalog(), g, index / PAGE)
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
                    admin(Editor::Group(g, 0)),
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
                category(&self.catalog(), g, i / PAGE)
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

    pub(super) async fn rename(
        &self,
        player: &Player,
        revision: u64,
        g: usize,
        name: Option<&str>,
    ) -> Result<()> {
        if !player.has_permission(ADMIN.into()).await {
            return Err("Editor access denied.".into());
        }
        if let Some(name) = name {
            self.edit_catalog(revision, |groups| groups[g].name = name.into())?;
        }
        self.open_editor(player).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keypad_keeps_at_most_two_decimal_places() {
        assert_eq!(append_digit("", '.').as_deref(), Some("0."));
        assert_eq!(append_digit("0", '7').as_deref(), Some("7"));
        assert_eq!(append_digit("9.1", '5').as_deref(), Some("9.15"));
        assert!(append_digit("9.1", '.').is_none());
        assert!(append_digit("9.15", '2').is_none());
    }
}
