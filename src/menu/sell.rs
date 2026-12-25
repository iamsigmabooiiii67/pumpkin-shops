use super::*;

type Key = (usize, usize);

fn toggled(selected: &[Key], key: Key) -> Vec<Key> {
    let mut next = selected.to_vec();
    if let Some(index) = next.iter().position(|&k| k == key) {
        next.remove(index);
    } else {
        next.push(key);
    }
    next
}

impl Shops {
    pub async fn sell_menu(&self, player: &Player, all: bool, item: &str) -> Result<()> {
        let c = self.catalog();
        let query = item
            .trim()
            .trim_start_matches("minecraft:")
            .to_lowercase()
            .replace(' ', "_");
        if !query.is_empty() {
            let (g, i, _) = c
                .products()
                .find(|(_, _, p)| {
                    p.sell.is_some() && p.item.trim_start_matches("minecraft:") == query
                })
                .ok_or("The server doesn't buy that item.")?;
            let mut order = Order::new(Listing::Catalog(g, i), Side::Sell, View::Sell(Vec::new()));
            order.quantity = u32::MAX;
            return self.checkout(player, &c, order).await;
        }
        let selected = if all {
            c.products()
                .filter(|(_, _, p)| p.sell.is_some())
                .map(|(g, i, _)| (g, i))
                .collect()
        } else {
            vec![]
        };
        self.browse(player, &c, View::Sell(selected)).await
    }
}

pub(super) async fn menu(player: &Player, c: &Catalog, selected: &[Key]) -> Result<Menu> {
    let mut stacks = HashMap::<String, (u32, Vec<usize>)>::new();
    for (slot, stack) in player
        .get_inventory()
        .as_inventory()
        .get_all_items()
        .into_iter()
        .enumerate()
    {
        let Some(stack) = stack else { continue };
        let item = stack.get_registry_key().await;
        if !stack.is_similar(ItemStack::new(&item, 1)).await {
            continue;
        }
        let entry = stacks.entry(item).or_default();
        entry.0 += u32::from(stack.get_count().await);
        // Generic containers show the three storage rows before the hotbar.
        entry.1.push(54 + (slot + 27) % 36);
    }
    let mut offers = Vec::new();
    let mut all = Vec::new();
    let mut sale = Vec::new();
    for (g, i, p) in c.products().filter(|(_, _, p)| p.sell.is_some()) {
        let Some((count, slots)) = stacks.get(p.item.trim_start_matches("minecraft:")) else {
            continue;
        };
        let total = p.total(Side::Sell, *count)?;
        offers.push(((g, i), p, *count, slots, total));
        all.push((g, i));
        if selected.contains(&(g, i)) {
            sale.push((g, i, *count));
        }
    }
    let keys: Vec<_> = sale.iter().map(|&(g, i, _)| (g, i)).collect();
    let payout = if sale.is_empty() { 0 } else { c.sale(&sale)?.1 };
    let mut menu = Menu::new(&format!("Sell items  |  {}", money(payout)), c.revision);
    menu.session.screen = Screen::Generic9x6;
    menu.ink = DarkGreen;
    for slot in (0..9).chain(45..54) {
        menu.put(slot, Icon::new("gray_stained_glass_pane", " ", Gray));
    }
    menu.put(
        4,
        Icon::new("writable_book", "Select items to sell", Gold)
            .line("Click a type above or in your inventory.")
            .line("Right-click to set a smaller quantity.")
            .line("Only plain items are eligible.")
            .line("> Nothing moves until you confirm."),
    );
    for (n, (key, p, count, slots, total)) in offers.into_iter().enumerate() {
        let chosen = keys.contains(&key);
        let mut icon = Icon::new(
            &p.item,
            &format!("{count} x {}", label(&p.item)),
            if chosen { Green } else { White },
        )
        .count(count)
        .colored(format!("Sell for {}", money(total)), Gold)
        .colored(
            if chosen {
                "Selected | Click to remove"
            } else {
                "Click to select all of this item"
            },
            if chosen { Green } else { Yellow },
        )
        .line("Right-click: choose quantity");
        icon.selected = chosen;
        menu.put(9 + n, icon);
        let order = Order::new(
            Listing::Catalog(key.0, key.1),
            Side::Sell,
            View::Sell(keys.clone()),
        );
        for slot in std::iter::once(9 + n).chain(slots.iter().copied()) {
            menu.bind(
                slot,
                ClickType::Left,
                Action::Browse(View::Sell(toggled(&keys, key))),
            );
            menu.bind(slot, ClickType::Right, order.with(count));
        }
    }
    if all.is_empty() {
        menu.put(
            22,
            Icon::new("paper", "Nothing to sell", White)
                .line("No plain items match a server sell price."),
        );
    } else {
        menu.button(
            47,
            Icon::new("hopper", "Select all", Green).line("> Review the total"),
            Action::Browse(View::Sell(all)),
        );
        menu.button(
            51,
            Icon::new("sponge", "Clear selection", Yellow),
            Action::Browse(View::Sell(vec![])),
        );
    }
    menu.button(
        45,
        Icon::new("nether_star", "Back to shop", Aqua),
        Action::Home,
    );
    menu.button(53, Icon::new("barrier", "Cancel sale", Red), Action::Close);
    if !sale.is_empty() {
        let count: u32 = sale.iter().map(|s| s.2).sum();
        menu.button(
            49,
            Icon::new("lime_stained_glass", &format!("Sell {count} items"), Green)
                .line(format!("{} types selected", sale.len()))
                .colored(format!("You receive {}", money(payout)), Gold)
                .line("> Confirm sale"),
            Action::SellBatch(sale),
        );
    } else {
        menu.put(
            49,
            Icon::new("light_gray_stained_glass", "Select items above", White),
        );
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggle_only_the_requested_type() {
        let keys = toggled(&[(0, 1)], (1, 1));
        assert_eq!(keys, [(0, 1), (1, 1)]);
        assert_eq!(toggled(&keys, (0, 1)), [(1, 1)]);
    }
}
