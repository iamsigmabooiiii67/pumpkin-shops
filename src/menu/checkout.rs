use super::*;
use crate::inventory;
use crate::model::quote;
use crate::world::{check_sign, container};

#[derive(Clone, Copy)]
pub(super) enum Listing {
    Catalog(usize, usize),
    Chest(u64),
}

#[derive(Clone)]
pub(super) struct Order {
    pub listing: Listing,
    pub side: Side,
    pub quantity: u32,
    pub from: View,
}

impl Order {
    pub fn new(listing: Listing, side: Side, from: View) -> Self {
        Self {
            listing,
            side,
            quantity: 1,
            from,
        }
    }

    pub fn with(&self, quantity: u32) -> Action {
        Action::Choose(Self {
            quantity,
            ..self.clone()
        })
    }
}

fn affordable(available: u32, balance: u64, price: u64) -> u32 {
    u64::from(available).min(balance / price) as u32
}

fn step(n: u32, delta: i32, limit: u32) -> Option<u32> {
    let next = n.saturating_add_signed(delta).clamp(1, limit.max(1));
    (next != n && (delta < 0 || next > n)).then_some(next)
}

impl Shops {
    pub async fn open_chest(&self, player: &Player, shop: &Shop) -> Result<()> {
        self.chest_order(player, shop, 0).await
    }

    pub(super) async fn chest_order(
        &self,
        player: &Player,
        shop: &Shop,
        page: usize,
    ) -> Result<()> {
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
            Order::new(Listing::Chest(token), side, View::Players(page)),
        )
        .await
    }

    pub(super) async fn stacks(&self, player: &Player, c: &Catalog, order: Order) -> Result<()> {
        let Listing::Catalog(g, i) = order.listing else {
            return Err(STALE.into());
        };
        let p = product(c, g, i)?;
        let price = p.buy.ok_or("Buying disabled.")?;
        let balance = self.0.economy.balance(&id(player)).await?;
        let (size, space) =
            inventory::room(&player.get_inventory().as_inventory(), &p.item).await?;
        let limit = affordable(space, balance, price);
        let mut menu = Menu::grid("Buy stacks", c.revision, Theme::Forest);
        menu.put(
            4,
            product_icon(p)
                .line(format!("{size} per stack"))
                .colored(format!("Balance: {}", money(balance)), Gold),
        );
        for (slot, stacks) in [1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 16, 20, 24, 32]
            .into_iter()
            .enumerate()
        {
            let n = size * stacks;
            let total = p.total(Side::Buy, n)?;
            let title = if stacks == 1 {
                "1 stack".into()
            } else {
                format!("{stacks} stacks")
            };
            let icon = Icon::new(
                if n <= limit {
                    &p.item
                } else {
                    "gray_stained_glass_pane"
                },
                &title,
                if n <= limit { Green } else { Gray },
            )
            .count(stacks)
            .line(format!("{n} x {}", label(&p.item)))
            .colored(format!("Total: {}", money(total)), Gold);
            if n <= limit {
                menu.button(
                    grid_slot(slot),
                    icon.line("> Review purchase"),
                    order.with(n),
                );
            } else {
                menu.put(
                    grid_slot(slot),
                    icon.colored(
                        if n > space {
                            "Not enough space"
                        } else {
                            "Insufficient funds"
                        },
                        Red,
                    ),
                );
            }
        }
        if limit > 0 {
            menu.button(
                31,
                Icon::new("chest", &format!("Maximum: {limit} items"), Green)
                    .line(format!("Total: {}", money(p.total(Side::Buy, limit)?)))
                    .line("> Review purchase"),
                order.with(limit),
            );
        }
        menu.button(
            38,
            Icon::new("arrow", "Back to quantity", Yellow),
            Action::Choose(order.clone()),
        );
        menu.button(
            40,
            Icon::new("nether_star", "Back to shop", Aqua),
            Action::Browse(order.from),
        );
        self.show(player, menu).await
    }

    pub(super) async fn checkout(
        &self,
        player: &Player,
        c: &Catalog,
        mut order: Order,
    ) -> Result<()> {
        let buying = order.side == Side::Buy;
        let bag = player.get_inventory().as_inventory();
        let (prices, available, detail, lot, space) = match order.listing {
            Listing::Catalog(g, i) => {
                let p = product(c, g, i)?;
                let available = if buying {
                    inventory::room(&bag, &p.item).await?.1
                } else {
                    inventory::count(&bag, &p.item).await
                };
                (
                    p.clone(),
                    available,
                    format!("{}  |  Per item", c.groups[g].name),
                    1,
                    available,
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
                let room = inventory::room(if buying { &bag } else { &stock }, &shop.item)
                    .await?
                    .1;
                let lot = u32::from(shop.lot);
                quote(&shop, order.side, order.quantity)?;
                let prices = Product {
                    item: shop.item,
                    buy: shop.buy,
                    sell: shop.sell,
                    ..Product::default()
                };
                (
                    prices,
                    (available.min(1728) / lot).min(64),
                    format!("{} | {count} in stock | {lot} per lot", shop.owner_name),
                    lot,
                    room / lot,
                )
            }
        };
        let balance = self.0.economy.balance(&id(player)).await?;
        let price = prices
            .price(order.side)
            .ok_or("Trading in this direction is disabled.")?;
        let limit = if buying {
            affordable(available.min(space), balance, price)
        } else {
            available.min(space)
        };
        if order.quantity == u32::MAX {
            order.quantity = limit.max(1);
        }
        let n = order.quantity;
        let amount = n * lot;
        let total = price * u64::from(n);
        let side = if buying { "Buy" } else { "Sell" };
        let physical = matches!(order.listing, Listing::Chest(_));
        let unit = if physical { "lots" } else { "items" };
        let summary = format!("{amount} x {}", label(&prices.item));
        let mut menu = Menu::grid(
            &format!("{side} {amount}  |  {}", money(total)),
            c.revision,
            Theme::Slate,
        );
        menu.ink = if buying { DarkGreen } else { DarkRed };
        menu.put(
            4,
            Icon::new("gold_ingot", &format!("Balance: {}", money(balance)), Gold)
                .line(format!("Maximum: {limit} {unit}")),
        );
        menu.put(
            22,
            Icon::new(&prices.item, &summary, White)
                .count(amount)
                .line(detail)
                .colored(prices.description(), Aqua)
                .line("")
                .colored(format!("Total: {}", money(total)), Gold),
        );
        for (slot, delta) in [
            (19, -32i32),
            (20, -16),
            (21, -1),
            (23, 1),
            (24, 16),
            (25, 32),
        ] {
            let (pane, color) = if delta > 0 {
                ("lime_stained_glass_pane", Green)
            } else {
                ("red_stained_glass_pane", Red)
            };
            let change = format!("{delta:+}");
            if let Some(next) = step(n, delta, limit) {
                let icon = Icon::new(pane, &change, color)
                    .count(delta.unsigned_abs())
                    .line(format!(
                        "{next} {unit}  |  {}",
                        money(price * u64::from(next))
                    ));
                menu.button(slot, icon, order.with(next));
            } else {
                menu.put(
                    slot,
                    Icon::new("light_gray_stained_glass_pane", &change, Gray)
                        .count(delta.unsigned_abs())
                        .line(if delta > 0 {
                            "Maximum reached"
                        } else {
                            "Minimum reached"
                        }),
                );
            }
        }
        menu.button(
            18,
            Icon::new("red_stained_glass", "Reset to 1", Red),
            order.with(1),
        );
        if limit > 0 {
            let name = if buying || physical {
                "Maximum"
            } else {
                "Sell all"
            };
            menu.button(
                26,
                Icon::new(
                    "lime_stained_glass",
                    &format!("{name}: {limit} {unit}"),
                    Green,
                )
                .line(format!("Total: {}", money(price * u64::from(limit)))),
                order.with(limit),
            );
        }
        if buying && !physical {
            menu.button(
                13,
                Icon::new("chest", "Buy stacks", Gold).line("> Choose whole stacks"),
                Action::Stacks(order.clone()),
            );
        }
        if prices.buy.is_some() && prices.sell.is_some() {
            let other = if buying { Side::Sell } else { Side::Buy };
            menu.button(
                31,
                Icon::new(
                    "sunflower",
                    if buying {
                        "Switch to selling"
                    } else {
                        "Switch to buying"
                    },
                    Yellow,
                ),
                Action::Choose(Order::new(order.listing, other, order.from.clone())),
            );
        }
        menu.button(
            38,
            Icon::new("red_stained_glass", "Cancel", Red).line("Return without trading"),
            Action::Browse(order.from.clone()),
        );
        menu.button(40, Icon::new("barrier", "Close", Red), Action::Close);
        if n > limit {
            let problem = if !buying && n > available {
                "Not enough matching items"
            } else if n > space {
                "Not enough inventory space"
            } else if n > available {
                "Not enough stock"
            } else {
                "Insufficient funds"
            };
            menu.put(
                42,
                Icon::new("barrier", problem, Red)
                    .line(summary)
                    .line(format!("Balance: {}", money(balance))),
            );
        } else {
            menu.button(
                42,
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
        }
        self.show(player, menu).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantity_buttons_show_exact_bounds() {
        assert_eq!(step(1, -1, 36), None);
        assert_eq!(step(5, -16, 36), Some(1));
        assert_eq!(step(32, 32, 36), Some(36));
        assert_eq!(step(1, 32, 0), None);
        assert_eq!(affordable(2304, 10_000, 25), 400);
        assert_eq!(affordable(36, u64::MAX, 1), 36);
    }
}
