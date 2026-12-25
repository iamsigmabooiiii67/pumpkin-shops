use crate::model::{Side, check_terms, label, money};
use crate::{Shops, inventory, storage};
use pumpkin_plugin_api::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

const FILE: &str = "catalog.json";
const DEFAULTS: &str = include_str!("../catalog.json");
pub const MAX_CATEGORIES: usize = 8;
pub const MAX_PRODUCTS: usize = 90;
pub const STALE: &str = "The catalog changed. Open /shop again for current prices.";

#[derive(Clone)]
pub struct Catalog {
    pub revision: u64,
    pub groups: Arc<Vec<Category>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub name: String,
    pub icon: String,
    #[serde(default)]
    pub hidden: bool,
    pub items: Vec<Product>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub item: String,
    #[serde(rename = "buy_cents")]
    pub buy: Option<u64>,
    #[serde(rename = "sell_cents")]
    pub sell: Option<u64>,
}

impl Catalog {
    pub fn products(&self) -> impl Iterator<Item = (usize, usize, &Product)> {
        self.groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.hidden)
            .flat_map(|(g, group)| group.items.iter().enumerate().map(move |(i, p)| (g, i, p)))
    }

    pub fn search(&self, query: &str) -> Vec<(usize, usize, &Product)> {
        let query = query.to_lowercase().replace('_', " ");
        self.products()
            .filter(|(g, _, p)| {
                label(&p.item).to_lowercase().contains(&query)
                    || self.groups[*g].name.to_lowercase().contains(&query)
            })
            .collect()
    }
}

impl Category {
    pub fn adjust_prices(&mut self, percent: i16) -> Result<()> {
        let factor = u64::try_from(100 + i32::from(percent)).map_err(|_| "Invalid percentage.")?;
        for product in &mut self.items {
            for price in [&mut product.buy, &mut product.sell].into_iter().flatten() {
                // Prices are already bounded to $1 billion. Round to the nearest cent.
                *price = ((*price * factor + 50) / 100).max(1);
            }
            check_terms(1, product.buy, product.sell)?;
        }
        Ok(())
    }
}

impl Product {
    pub fn price(&self, side: Side) -> Option<u64> {
        match side {
            Side::Buy => self.buy,
            Side::Sell => self.sell,
        }
    }

    pub fn total(&self, side: Side, quantity: u32) -> Result<u64> {
        if !(1..=2304).contains(&quantity) {
            return Err("Invalid quantity.".into());
        }
        let cents = self.price(side).ok_or("That direction is disabled.")?;
        cents
            .checked_mul(u64::from(quantity))
            .ok_or_else(|| "Price overflow.".into())
    }

    pub fn description(&self) -> String {
        let show = |p: Option<u64>| p.map(money).unwrap_or_else(|| "off".into());
        format!("Buy {}  |  Sell {}", show(self.buy), show(self.sell))
    }
}

fn validate(groups: &[Category]) -> Result<()> {
    if groups.len() > MAX_CATEGORIES {
        return Err("The menu fits 8 server categories.".into());
    }
    let mut names = HashSet::new();
    let mut items = HashSet::new();
    for category in groups {
        if category.items.len() > MAX_PRODUCTS {
            return Err("This category already has 90 items.".into());
        }
        let name = &category.name;
        if name.trim().is_empty()
            || name.chars().count() > 20
            || name.chars().any(|c| c.is_control() || c == '§')
        {
            return Err("Use a category name of 1 to 20 characters.".into());
        }
        if !names.insert(name.trim().to_lowercase()) {
            return Err("That category name is taken.".into());
        }
        for p in &category.items {
            if !items.insert(p.item.trim_start_matches("minecraft:")) {
                return Err("That item is already in the catalog.".into());
            }
            check_terms(1, p.buy, p.sell)?;
        }
    }
    Ok(())
}

pub async fn load() -> Result<Catalog> {
    let groups: Vec<Category> = match storage::load(FILE)? {
        Some(groups) => groups,
        None => {
            let defaults = serde_json::from_str(DEFAULTS).map_err(|e| e.to_string())?;
            storage::save(FILE, &defaults)?;
            defaults
        }
    };
    validate(&groups)?;
    for group in &groups {
        inventory::validate_item(&group.icon).await?;
        for product in &group.items {
            inventory::validate_item(&product.item).await?;
        }
    }
    Ok(Catalog {
        revision: 1,
        groups: Arc::new(groups),
    })
}

impl Shops {
    pub fn catalog(&self) -> Catalog {
        self.0
            .catalog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn edit_catalog(&self, revision: u64, edit: impl FnOnce(&mut Vec<Category>)) -> Result<()> {
        let mut catalog = self.0.catalog.lock().map_err(|_| "Catalog unavailable.")?;
        if catalog.revision != revision {
            return Err(STALE.into());
        }
        let mut groups = (*catalog.groups).clone();
        edit(&mut groups);
        validate(&groups)?;
        storage::save(FILE, &groups)?;
        catalog.groups = Arc::new(groups);
        catalog.revision += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_hides_private_categories_and_accepts_item_ids() {
        let mut groups: Vec<Category> = serde_json::from_str(DEFAULTS).unwrap();
        groups[0].hidden = true;
        let catalog = Catalog {
            revision: 1,
            groups: Arc::new(groups),
        };
        assert!(catalog.search("pearl").is_empty());
        assert_eq!(catalog.search("BLAZE_rod")[0].2.item, "blaze_rod");
        assert_eq!(catalog.search("Nether").len(), 7);
    }

    #[test]
    fn batch_change_rounds_cents_and_keeps_disabled_prices_off() {
        let mut groups: Vec<Category> = serde_json::from_str(DEFAULTS).unwrap();
        let group = &mut groups[0];
        group.items[0].sell = Some(1);
        group.adjust_prices(-25).unwrap();
        assert_eq!(group.items[0].buy, Some(38));
        assert_eq!(group.items[0].sell, Some(1));
        assert_eq!(group.items[1].sell, None);
        group.items[0].buy = Some(100_000_000_000);
        assert!(group.adjust_prices(10).is_err());
    }

    #[test]
    fn rejects_price_inversion_and_conflicting_listings() {
        let mut groups: Vec<Category> = serde_json::from_str(DEFAULTS).unwrap();
        validate(&groups).unwrap();
        groups[0].items[0].sell = Some(10_000);
        assert!(validate(&groups).is_err());
        groups[0].items[0].buy = None;
        validate(&groups).unwrap();
        let mut duplicate = groups[0].items[0].clone();
        duplicate.item = format!("minecraft:{}", duplicate.item);
        groups[1].items.push(duplicate);
        assert!(validate(&groups).is_err());
    }

    #[test]
    fn sell_all_uses_exact_cents_and_respects_disabled_directions() {
        let p = Product {
            item: "bread".into(),
            buy: None,
            sell: Some(75),
        };
        assert_eq!(p.total(Side::Sell, 2304).unwrap(), 172800);
        assert!(p.total(Side::Sell, 2305).is_err());
        assert!(p.total(Side::Buy, 1).is_err());
    }
}
