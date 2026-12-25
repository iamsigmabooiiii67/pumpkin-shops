use crate::model::{Side, check_terms, label, money};
use crate::{Shops, inventory, storage};
use pumpkin_plugin_api::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

const FILE: &str = "catalog.json";
const LAYOUT: &str = "layout.json";
const DEFAULTS: &str = include_str!("../catalog.json");
pub const PAGE: usize = 21;
pub const MAX_CATEGORIES: usize = PAGE;
pub const MAX_PRODUCTS: usize = PAGE * 10;
pub const STALE: &str = "The catalog changed. Open /shop again for current prices.";

#[derive(Clone)]
pub struct Catalog {
    pub revision: u64,
    pub groups: Arc<Vec<Category>>,
    pub layout: Layout,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Slate,
    Forest,
    Ocean,
    Amber,
    Cherry,
    Amethyst,
    Clear,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    pub title: String,
    pub theme: Theme,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            title: "Server Shop".into(),
            theme: Theme::Slate,
        }
    }
}

fn unplaced() -> usize {
    usize::MAX
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub name: String,
    pub icon: String,
    #[serde(default = "unplaced")]
    pub slot: usize,
    #[serde(default)]
    pub theme: Theme,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default)]
    pub hidden: bool,
    pub items: Vec<Product>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub item: String,
    #[serde(default = "unplaced")]
    pub slot: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lore: String,
    #[serde(rename = "buy_cents")]
    pub buy: Option<u64>,
    #[serde(rename = "sell_cents")]
    pub sell: Option<u64>,
}

impl Catalog {
    pub fn sale(&self, selection: &[(usize, usize, u32)]) -> Result<(Vec<(&str, u32)>, u64)> {
        if !(1..=36).contains(&selection.len()) {
            return Err("Select items to sell.".into());
        }
        let mut items = Vec::with_capacity(selection.len());
        let mut total = 0u64;
        for &(g, i, n) in selection {
            let product = self
                .groups
                .get(g)
                .filter(|g| !g.hidden)
                .and_then(|g| g.items.get(i))
                .ok_or(STALE)?;
            total = total
                .checked_add(product.total(Side::Sell, n)?)
                .ok_or("Price overflow.")?;
            items.push((product.item.as_str(), n));
        }
        Ok((items, total))
    }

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
                    || p.name.to_lowercase().contains(&query)
                    || self.groups[*g].name.to_lowercase().contains(&query)
            })
            .collect()
    }

    pub fn additions(&self) -> Result<Vec<Category>> {
        let mut slots: HashSet<_> = self.groups.iter().map(|g| g.slot).collect();
        let listed: HashSet<_> = self
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .map(|p| p.item.trim_start_matches("minecraft:"))
            .collect();
        let mut additions = Vec::new();
        for mut group in defaults()? {
            if self
                .groups
                .iter()
                .any(|g| g.name.trim().eq_ignore_ascii_case(&group.name))
            {
                continue;
            }
            group.items.retain(|p| !listed.contains(p.item.as_str()));
            if group.items.is_empty() {
                continue;
            }
            if slots.contains(&group.slot) {
                let Some(free) = (0..MAX_CATEGORIES).find(|s| !slots.contains(s)) else {
                    break;
                };
                group.slot = free;
            }
            slots.insert(group.slot);
            additions.push(group);
        }
        Ok(additions)
    }
}

impl Category {
    pub fn pages(&self) -> Vec<usize> {
        let mut pages: Vec<_> = self.items.iter().map(|p| p.slot / PAGE).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    pub fn free_slot(&self) -> Option<usize> {
        (0..MAX_PRODUCTS).find(|s| self.items.iter().all(|p| p.slot != *s))
    }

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

pub fn check_text(text: &str, limit: usize) -> Result<()> {
    if text.trim().is_empty()
        || text.chars().count() > limit
        || text.chars().any(|c| c.is_control() || c == '§')
    {
        return Err(format!(
            "Use 1 to {limit} characters without formatting codes."
        ));
    }
    Ok(())
}

fn validate(groups: &[Category]) -> Result<()> {
    if groups.len() > MAX_CATEGORIES {
        return Err(format!("The menu fits {MAX_CATEGORIES} sections."));
    }
    let mut names = HashSet::new();
    let mut items = HashSet::new();
    let mut slots = HashSet::new();
    for category in groups {
        if category.slot >= MAX_CATEGORIES || !slots.insert(category.slot) {
            return Err("Invalid or duplicate section slot.".into());
        }
        let name = &category.name;
        check_text(name, 20)?;
        if !category.description.is_empty() {
            check_text(&category.description, 48)?;
        }
        if !names.insert(name.trim().to_lowercase()) {
            return Err("That section name is taken.".into());
        }
        let mut positions = HashSet::new();
        for p in &category.items {
            if p.slot >= MAX_PRODUCTS || !positions.insert(p.slot) {
                return Err(format!("Invalid or duplicate item slot in {name}."));
            }
            if !p.name.is_empty() {
                check_text(&p.name, 32)?;
            }
            if !p.lore.is_empty() {
                check_text(&p.lore, 48)?;
            }
            if !items.insert(p.item.trim_start_matches("minecraft:")) {
                return Err("That item is already in the catalog.".into());
            }
            check_terms(1, p.buy, p.sell)?;
        }
    }
    Ok(())
}

// Older catalogs stored only array order. Keep explicitly placed entries fixed.
fn assign_slots(groups: &mut [Category]) -> Result<()> {
    fn place<'a>(
        slots: impl Iterator<Item = &'a mut usize>,
        capacity: usize,
        start: usize,
    ) -> Result<()> {
        let mut taken = HashSet::new();
        let mut missing = Vec::new();
        for slot in slots {
            if *slot == unplaced() {
                missing.push(slot);
            } else {
                taken.insert(*slot);
            }
        }
        let mut free = (start..capacity)
            .chain(0..start)
            .filter(|n| !taken.contains(n));
        for slot in missing {
            *slot = free.next().ok_or("Too many entries for this menu.")?;
        }
        Ok(())
    }
    let start = if groups.len() <= 7 {
        (PAGE - groups.len()) / 2
    } else {
        0
    };
    place(
        groups.iter_mut().map(|g| &mut g.slot),
        MAX_CATEGORIES,
        start,
    )?;
    for group in groups.iter_mut() {
        place(group.items.iter_mut().map(|p| &mut p.slot), MAX_PRODUCTS, 0)?;
    }
    validate(groups)
}

fn defaults() -> Result<Vec<Category>> {
    let mut groups: Vec<Category> = serde_json::from_str(DEFAULTS).map_err(|e| e.to_string())?;
    assign_slots(&mut groups)?;
    Ok(groups)
}

pub async fn load() -> Result<Catalog> {
    let layout: Layout = storage::load(LAYOUT)?.unwrap_or_default();
    check_text(&layout.title, 24)?;
    let groups: Vec<Category> = match storage::load::<Vec<Category>>(FILE)? {
        Some(mut groups) => {
            assign_slots(&mut groups)?;
            groups
        }
        None => {
            let defaults = defaults()?;
            storage::save(FILE, &defaults)?;
            defaults
        }
    };
    for group in &groups {
        inventory::validate_item(&group.icon).await?;
        for product in &group.items {
            inventory::validate_item(&product.item).await?;
        }
    }
    Ok(Catalog {
        revision: 1,
        groups: Arc::new(groups),
        layout,
    })
}

impl Shops {
    pub fn edit_layout(&self, revision: u64, layout: Layout) -> Result<()> {
        let mut catalog = self.0.catalog.lock().map_err(|_| "Catalog unavailable.")?;
        if catalog.revision != revision {
            return Err(STALE.into());
        }
        check_text(&layout.title, 24)?;
        storage::save(LAYOUT, &layout)?;
        catalog.layout = layout;
        catalog.revision += 1;
        Ok(())
    }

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
        let mut groups = defaults().unwrap();
        groups.iter_mut().find(|g| g.name == "End").unwrap().hidden = true;
        groups[0].items[0].name = "Meadow Turf".into();
        let catalog = Catalog {
            revision: 1,
            groups: Arc::new(groups),
            layout: Layout::default(),
        };
        assert!(catalog.search("pearl").is_empty());
        assert_eq!(catalog.search("BLAZE_rod")[0].2.item, "blaze_rod");
        assert_eq!(catalog.search("meadow")[0].2.item, "grass_block");
        assert_eq!(catalog.search("mob drops").len(), 14);
    }

    #[test]
    fn batch_change_rounds_cents_and_keeps_disabled_prices_off() {
        let mut groups = defaults().unwrap();
        let group = groups.iter_mut().find(|g| g.name == "End").unwrap();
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
        let mut groups = defaults().unwrap();
        validate(&groups).unwrap();
        groups[0].items[0].sell = Some(10_000);
        assert!(validate(&groups).is_err());
        groups[0].items[0].buy = None;
        validate(&groups).unwrap();
        let mut duplicate = groups[0].items[0].clone();
        duplicate.item = format!("minecraft:{}", duplicate.item);
        duplicate.slot = 50;
        groups[1].items.push(duplicate);
        assert!(validate(&groups).is_err());
    }

    #[test]
    fn sell_all_uses_exact_cents_and_respects_disabled_directions() {
        let p = Product {
            item: "bread".into(),
            buy: None,
            sell: Some(75),
            ..Product::default()
        };
        assert_eq!(p.total(Side::Sell, 2304).unwrap(), 172800);
        assert!(p.total(Side::Sell, 2305).is_err());
        assert!(p.total(Side::Buy, 1).is_err());
    }

    #[test]
    fn old_catalog_gets_stable_positions_and_keeps_prices() {
        let mut groups: Vec<Category> = serde_json::from_str(r#"[{"name":"Custom","icon":"dirt","items":[{"item":"minecraft:grass_block","buy_cents":333},{"item":"stone","buy_cents":10,"slot":0}]}]"#).unwrap();
        assign_slots(&mut groups).unwrap();
        assert_eq!(groups[0].slot, 10);
        assert_eq!(groups[0].items[0].slot, 1);
        let c = Catalog {
            revision: 1,
            groups: Arc::new(groups.clone()),
            layout: Layout::default(),
        };
        groups.extend(c.additions().unwrap());
        validate(&groups).unwrap();
        assert_eq!(groups[0].items[0].buy, Some(333));
        assert_eq!(groups.len(), 16);
        let mut saved: Vec<Category> =
            serde_json::from_str(&serde_json::to_string(&groups).unwrap()).unwrap();
        assign_slots(&mut saved).unwrap();
        assert_eq!(saved[0].items[0].slot, 1);
        assert_eq!(saved[0].items[1].slot, 0);
    }

    #[test]
    fn layout_bounds_and_duplicate_slots() {
        let mut groups = defaults().unwrap();
        assert_eq!(groups.iter().map(|g| g.items.len()).sum::<usize>(), 240);
        assert_eq!(groups[0].pages(), [0, 1]);
        groups[0].items[0].slot = 1;
        assert!(validate(&groups).is_err());
        groups[0].items[0].slot = MAX_PRODUCTS;
        assert!(validate(&groups).is_err());
        groups[0].items[0].slot -= 1;
        validate(&groups).unwrap();
        assert_eq!(groups[0].pages(), [0, 1, 9]);
        groups[0].slot = groups[1].slot;
        assert!(validate(&groups).is_err());
        assert!(check_text("bad\nname", 20).is_err());
    }

    #[test]
    fn batch_sale_uses_only_visible_sell_prices() {
        let mut groups = defaults().unwrap();
        groups[1].hidden = true;
        let c = Catalog {
            revision: 1,
            groups: Arc::new(groups),
            layout: Layout::default(),
        };
        assert_eq!(c.sale(&[(0, 0, 3), (0, 1, 2)]).unwrap().1, 30);
        assert!(c.sale(&[(1, 0, 1)]).is_err());
        assert!(c.sale(&[(10, 0, 1)]).is_err());
        assert!(c.sale(&[]).is_err());
    }
}
