use crate::book::{Reservation, lock};
use crate::model::{self, Offer, Pos, Shop, Side, label, money};
use crate::world::{check_sign, container, id};
use crate::{CREATE, Shops, USE, catalog, inventory, storage};
use pumpkin_plugin_api::common::{GameMode, NamedColor};
use pumpkin_plugin_api::{Player, Result, Server, TextComponent, uuid};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const NOTICES: &str = "notices.json";
pub type Notices = BTreeMap<String, Summary>;

#[derive(Default, Serialize, Deserialize)]
pub struct Summary {
    trades: u64,
    earned: u64,
    spent: u64,
    low: bool,
}

pub fn tell(player: &Player, message: &str, color: NamedColor) {
    player.send_system_message(TextComponent::text(message).color_named(color), false);
}

fn terms(shop: &Shop) -> String {
    let price = |amount: Option<u64>| amount.map(money).unwrap_or_else(|| "off".into());
    format!(
        "{} x {} | Buy {} | Sell {}",
        shop.lot,
        label(&shop.item),
        price(shop.buy),
        price(shop.sell)
    )
}

pub fn active(player: &Player) -> Result<()> {
    if !matches!(
        player.get_gamemode(),
        GameMode::Survival | GameMode::Adventure
    ) || player.get_health() <= 0.0
    {
        return Err("Switch to survival or adventure to use shops.".into());
    }
    if player.has_open_inventory() {
        return Err("Close the open inventory first.".into());
    }
    Ok(())
}

impl Shops {
    pub async fn sell_batch(
        &self,
        server: &Server,
        player: &Player,
        catalog: &catalog::Catalog,
        selection: &[(usize, usize, u32)],
    ) -> Result<()> {
        active(player)?;
        let customer = id(player);
        let _guard = Reservation::customer(&self.0.book, &customer)?;
        let (items, cents) = catalog.sale(selection)?;
        let count: u32 = items.iter().map(|(_, n)| n).sum();
        let bag = player.get_inventory().as_inventory();
        let transfer = inventory::collect_many(&bag, &items).await?;
        if self.catalog().revision != catalog.revision {
            return Err(catalog::STALE.into());
        }
        if server.get_player_by_uuid(player.get_id()).is_none() {
            return Err("Trade cancelled: you disconnected.".into());
        }
        let delta = i64::try_from(cents).map_err(|_| "Price overflow.")?;
        settle(
            player,
            &transfer,
            self.0.economy.adjust(&customer, delta),
            &format!("{customer}: {cents} cents for {items:?}"),
        )
        .await?;
        tell(
            player,
            &format!("Sold {count} items for {}.", money(cents)),
            NamedColor::Green,
        );
        Ok(())
    }

    pub async fn server_trade(
        &self,
        server: &Server,
        player: &Player,
        product: &catalog::Product,
        side: Side,
        quantity: u32,
        revision: u64,
    ) -> Result<()> {
        active(player)?;
        let customer = id(player);
        let _guard = Reservation::customer(&self.0.book, &customer)?;
        let cents = product.total(side, quantity)?;
        let amount = i64::try_from(cents).map_err(|_| "Price overflow.")?;
        let bag = player.get_inventory().as_inventory();
        let (move_items, delta, action) = match side {
            Side::Buy => {
                if self.0.economy.balance(&customer).await? < cents {
                    return Err("Insufficient funds. Check /shop balance.".into());
                }
                (
                    inventory::delivery(&bag, &product.item, quantity).await?,
                    -amount,
                    "Bought",
                )
            }
            Side::Sell => (
                inventory::collect(&bag, &product.item, quantity).await?,
                amount,
                "Sold",
            ),
        };
        if self.catalog().revision != revision {
            return Err(catalog::STALE.into());
        }
        if server.get_player_by_uuid(player.get_id()).is_none() {
            return Err("Trade cancelled: you disconnected.".into());
        }
        let payment = self.0.economy.adjust(&customer, delta);
        settle(
            player,
            &move_items,
            payment,
            &format!("{customer}: {delta} cents for {quantity} {}", product.item),
        )
        .await?;
        tell(
            player,
            &format!(
                "{action} {quantity} x {} for {}.",
                label(&product.item),
                money(cents)
            ),
            NamedColor::Green,
        );
        Ok(())
    }

    pub async fn create(
        &self,
        player: &Player,
        chest: Pos,
        sign: Option<Pos>,
        offer: Offer,
        adopt: bool,
    ) -> Result<()> {
        if !adopt && !player.has_permission(CREATE.into()).await {
            return Err("You don't have permission to create shops.".into());
        }
        if !adopt {
            active(player)?;
        }
        let owner = id(player);
        let limit = self.0.config.shops_per_player;
        lock(&self.0.book).can_create(&owner, &chest, adopt, limit)?;
        inventory::validate_item(&offer.item).await?;
        if !chest.nearby(player) {
            return Err("Move closer to the container.".into());
        }
        container(&player.get_world(), &chest, true)?;
        let shop = Shop {
            chest,
            sign,
            owner,
            owner_name: player.get_name(),
            item: offer.item,
            lot: offer.lot,
            buy: offer.buy,
            sell: offer.sell,
        };
        lock(&self.0.book).create(shop.clone(), adopt, limit)?;
        tell(
            player,
            &format!(
                "Shop created! {}\nOpen the container to restock. /shop info to inspect.",
                terms(&shop)
            ),
            NamedColor::Green,
        );
        Ok(())
    }

    pub async fn inspect(&self, player: &Player, shop: &Shop) -> Result<()> {
        if !player.has_permission(USE.into()).await {
            return Err("You can't use shops.".into());
        }
        if !shop.chest.nearby(player) {
            return Err("Move closer to the shop.".into());
        }
        let world = player.get_world();
        check_sign(&world, shop)?;
        let stock = container(&world, &shop.chest, false)?;
        let count = inventory::count(&stock, &shop.item).await;
        let token = uuid::generate().low;
        let customer = id(player);
        lock(&self.0.book).select(customer.clone(), shop, token)?;
        let mut text = TextComponent::text(&format!(
            "{}'s shop | {} in stock\n",
            shop.owner_name, count
        ))
        .color_named(NamedColor::Gold)
        .add_child(TextComponent::text(&terms(shop)).color_named(NamedColor::White));
        if customer == shop.owner {
            text = text.add_text("\nOpen to restock. /shop remove to close.");
        } else {
            for (side, price, color) in [
                ("buy", shop.buy, NamedColor::Green),
                ("sell", shop.sell, NamedColor::Aqua),
            ] {
                if let Some(price) = price {
                    let button = TextComponent::text(&format!("  [{side} {}]", money(price)))
                        .color_named(color)
                        .bold(true)
                        .hover_show_text(TextComponent::text(&format!(
                            "Click to {side} {} x {} for {}",
                            shop.lot,
                            label(&shop.item),
                            money(price)
                        )))
                        .click_run_command(&format!("/shop {side} 1 {token}"));
                    text = text.add_child(button);
                }
            }
            text = text.add_child(
                TextComponent::text("\n/shop buy [lots] or /shop sell [lots] (60s)")
                    .color_named(NamedColor::Gray),
            );
        }
        player.send_system_message(text, false);
        Ok(())
    }

    pub async fn trade(
        &self,
        server: &Server,
        player: &Player,
        side: Side,
        lots: u32,
        token: Option<u64>,
    ) -> Result<()> {
        let customer = id(player);
        let book = &self.0.book;
        let shop = lock(book).selected(&customer, token)?;
        let (amount, cents) = model::quote(&shop, side, lots)?;
        let _guard = Reservation::acquire(book, &customer, &shop.owner)?;
        lock(book).check_closed(&shop.chest)?;
        active(player)?;
        if !shop.chest.nearby(player) {
            return Err("Move closer to the shop.".into());
        }
        let world = player.get_world();
        check_sign(&world, &shop)?;
        let stock = container(&world, &shop.chest, true)?;
        let inv = player.get_inventory();
        let bag = inv.as_inventory();
        let (source, destination, from, to, action) = match side {
            Side::Buy => (&stock, &bag, &customer, &shop.owner, "Bought"),
            Side::Sell => (&bag, &stock, &shop.owner, &customer, "Sold"),
        };
        let transfer = inventory::prepare(source, destination, &shop.item, amount).await?;
        let economy = &self.0.economy;
        if economy.balance(from).await? < cents {
            return Err(match side {
                Side::Buy => "Insufficient funds. Check /shop balance.",
                Side::Sell => "The shop owner can't afford this trade.",
            }
            .into());
        }
        if !shop.chest.nearby(player) || server.get_player_by_uuid(player.get_id()).is_none() {
            return Err("Trade cancelled: you left the shop.".into());
        }
        let payment = economy.transfer(from, to, cents);
        settle(
            player,
            &transfer,
            payment,
            &format!("{from} to {to}, {cents} cents at {:?}", shop.chest),
        )
        .await?;
        let count = inventory::count(&stock, &shop.item).await;
        let message = format!(
            "{action} {amount} x {} for {}. Stock: {count}.",
            label(&shop.item),
            money(cents)
        );
        tell(player, &message, NamedColor::Green);
        let low = side == Side::Buy && count / u32::from(shop.lot) <= self.0.config.low_stock_lots;
        if let Some(owner) = uuid::parse(&shop.owner).and_then(|id| server.get_player_by_uuid(id)) {
            let verb = if side == Side::Buy { "bought" } else { "sold" };
            tell(
                &owner,
                &format!(
                    "{} {verb} {amount} x {} for {} at {}.",
                    player.get_name(),
                    label(&shop.item),
                    money(cents),
                    shop.chest.coords()
                ),
                NamedColor::Aqua,
            );
            if low {
                tell(
                    &owner,
                    &format!("Low stock: {count} left."),
                    NamedColor::Yellow,
                );
            }
        } else {
            let mut notices = self
                .0
                .notices
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let summary = notices.entry(shop.owner.clone()).or_default();
            summary.trades = summary.trades.saturating_add(1);
            summary.low |= low;
            let total = if side == Side::Buy {
                &mut summary.earned
            } else {
                &mut summary.spent
            };
            *total = total.saturating_add(cents);
            if let Err(e) = storage::save(NOTICES, &*notices) {
                tracing::warn!("Cannot save offline shop notification: {e}");
            }
        }
        Ok(())
    }

    pub fn notify(&self, player: &Player) {
        let owner = id(player);
        let mut notices = self
            .0
            .notices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(summary) = notices.remove(&owner) else {
            return;
        };
        if let Err(e) = storage::save(NOTICES, &*notices) {
            tracing::warn!("Cannot clear shop notifications: {e}");
        }
        drop(notices);
        let alert = if summary.low {
            " Low stock: check /shop list."
        } else {
            ""
        };
        tell(
            player,
            &format!(
                "While offline: {} trades. Earned {}, spent {}.{alert}",
                summary.trades,
                money(summary.earned),
                money(summary.spent)
            ),
            NamedColor::Gold,
        );
    }
}

async fn settle(
    player: &Player,
    transfer: &inventory::Transfer<'_>,
    payment: impl Future<Output = Result<()>>,
    details: &str,
) -> Result<()> {
    active(player)?;
    let inv = player.get_inventory();
    if let Err(e) = transfer.commit().await {
        inv.sync();
        tracing::warn!("Inventory transfer failed for {details}: {e}");
        return Err(e);
    }
    if let Err(e) = payment.await {
        let restored = transfer.rollback().await;
        inv.sync();
        if let Err(rollback) = restored {
            tracing::error!("Check payment {details}: {e}; inventory rollback: {rollback}");
            return Err("Trade interrupted. Contact an admin to check both inventories.".into());
        }
        tracing::warn!("Payment {details} failed: {e}");
        return Err(format!("{e} Items restored."));
    }
    inv.sync();
    Ok(())
}
