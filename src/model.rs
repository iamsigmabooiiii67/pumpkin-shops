use serde::{Deserialize, Serialize};

const MAX_PRICE: u64 = 100_000_000_000; // $1 billion per lot, in cents.
const PRICE_FORMAT: &str = "Use a price like $5.20.";
const LOT_ERROR: &str = "Use 1 to 64 items per lot.";
const ITEM_ERROR: &str = "Use a Minecraft item like diamond or oak_log.";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pos {
    pub world: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shop {
    pub chest: Pos,
    pub sign: Option<Pos>,
    pub owner: String,
    pub owner_name: String,
    pub item: String,
    pub lot: u8,
    pub buy: Option<u64>,
    pub sell: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub item: String,
    pub lot: u8,
    pub buy: Option<u64>,
    pub sell: Option<u64>,
}

/// Trade direction from the customer's perspective.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Side {
    Buy,
    Sell,
}

pub fn money(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

fn check_price(cents: u64) -> Result<(), String> {
    if !(1..=MAX_PRICE).contains(&cents) {
        return Err(format!("Price must be $0.01 to {}.", money(MAX_PRICE)));
    }
    Ok(())
}

/// Parses a dollar amount as exact cents, with an optional leading dollar sign.
pub fn price(input: &str) -> Result<u64, String> {
    let input = input.trim();
    let amount = input.strip_prefix('$').unwrap_or(input).trim_start();
    let (whole, fraction) = amount.split_once('.').unwrap_or((amount, "00"));
    if !(1..=2).contains(&fraction.len())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(PRICE_FORMAT.into());
    }
    let dollars = whole.parse::<u64>().map_err(|_| PRICE_FORMAT)?;
    let mut cents = fraction.parse::<u64>().map_err(|_| PRICE_FORMAT)?;
    if fraction.len() == 1 {
        cents *= 10;
    }
    let total = dollars
        .checked_mul(100)
        .and_then(|n| n.checked_add(cents))
        .ok_or("Price is too high.")?;
    check_price(total)?;
    Ok(total)
}

fn optional_price(input: &str) -> Result<Option<u64>, String> {
    match input.trim() {
        "" | "-" => Ok(None),
        amount => price(amount).map(Some),
    }
}

pub fn check_terms(lot: u8, buy: Option<u64>, sell: Option<u64>) -> Result<(), String> {
    if !(1..=64).contains(&lot) {
        return Err(LOT_ERROR.into());
    }
    for cents in [buy, sell].into_iter().flatten() {
        check_price(cents)?;
    }
    match (buy, sell) {
        (None, None) => Err("Set a buy or sell price.".into()),
        (Some(b), Some(s)) if s > b => Err("Sell price cannot exceed buy price.".into()),
        _ => Ok(()),
    }
}

fn item_key(input: &str) -> Result<String, String> {
    let input = input.trim();
    if input.len() > 128 || input.chars().any(char::is_control) {
        return Err(ITEM_ERROR.into());
    }
    let mut name = input
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .replace('-', "_");
    name.make_ascii_lowercase();
    let id = name.strip_prefix("minecraft:").unwrap_or(&name);
    // Only singularize known aliases. Plurals such as bricks and oak_stairs are item IDs.
    let id = match id {
        "diamonds" => "diamond",
        "emeralds" => "emerald",
        "iron" => "iron_ingot",
        "gold" => "gold_ingot",
        "copper" => "copper_ingot",
        "netherite" => "netherite_ingot",
        "lapis" => "lapis_lazuli",
        "redstone_dust" => "redstone",
        "cobble" => "cobblestone",
        "ender_pearls" => "ender_pearl",
        "apples" => "apple",
        "carrots" => "carrot",
        "potatoes" => "potato",
        "diamond_blocks" => "diamond_block",
        id if id.ends_with("_ingots") || id.ends_with("_logs") => &id[..id.len() - 1],
        _ => id,
    };
    if id.len() > 64
        || !id.starts_with(|c: char| c.is_ascii_lowercase())
        || id
            .split('_')
            .any(|word| word.is_empty() || !word.bytes().all(|b| b.is_ascii_alphanumeric()))
        || matches!(id, "air" | "cave_air" | "void_air")
    {
        return Err(ITEM_ERROR.into());
    }
    Ok(format!("minecraft:{id}"))
}

pub fn label(item: &str) -> String {
    let name = item.strip_prefix("minecraft:").unwrap_or(item);
    let mut text = String::with_capacity(name.len());
    for word in name.split('_') {
        let mut chars = word.chars();
        let Some(first) = chars.next() else { continue };
        if !text.is_empty() {
            text.push(' ');
        }
        text.push(first.to_ascii_uppercase());
        text.push_str(chars.as_str());
    }
    text
}

pub fn parse_offer(item: &str, lot: &str, buy: &str, sell: &str) -> Result<Offer, String> {
    let lot = lot.trim();
    if !lot.bytes().all(|b| b.is_ascii_digit()) {
        return Err(LOT_ERROR.into());
    }
    let lot = lot.parse::<u8>().map_err(|_| LOT_ERROR)?;
    let item = item_key(item)?;
    let buy = optional_price(buy)?;
    let sell = optional_price(sell)?;
    check_terms(lot, buy, sell)?;
    Ok(Offer {
        item,
        lot,
        buy,
        sell,
    })
}

fn sign_amount<'a>(line: &'a str, long: &str, short: &str) -> Result<&'a str, String> {
    let line = line.trim();
    let prefix_len = line.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (prefix, amount) = line.split_at(prefix_len);
    if prefix.is_empty() {
        return Ok(line);
    }
    if !prefix.eq_ignore_ascii_case(long) && !prefix.eq_ignore_ascii_case(short) {
        return Err(format!("Use {long}: $5.20 or -."));
    }
    let amount = amount.trim_start();
    Ok(amount.strip_prefix(':').unwrap_or(amount))
}

/// Reads four lines: `[Shop]`, `16 Diamonds`, `Buy: $500`, `Sell: $350`.
pub fn parse_sign(lines: &[String]) -> Result<Offer, String> {
    let [header, goods, buy, sell] = lines else {
        return Err("Use four lines for a shop sign.".into());
    };
    if !header.trim().eq_ignore_ascii_case("[shop]") {
        return Err("Put [Shop] on line 1.".into());
    }
    let (lot, item) = goods
        .trim()
        .split_once(char::is_whitespace)
        .ok_or("Line 2 needs a count and item, e.g. 16 Diamonds.")?;
    parse_offer(
        item,
        lot,
        sign_amount(buy, "Buy", "B")?,
        sign_amount(sell, "Sell", "S")?,
    )
}

fn canonical_uuid(owner: &str) -> bool {
    owner.len() == 36
        && owner.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
        })
}

fn valid_text(text: &str, max_len: usize) -> bool {
    !text.is_empty()
        && text.len() <= max_len
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

pub fn validate_shop(shop: &Shop) -> Result<(), String> {
    let chest = &shop.chest;
    if !valid_text(&chest.world, 256) {
        return Err("Invalid shop world.".into());
    }
    if let Some(sign) = &shop.sign {
        let offset = (
            sign.x.abs_diff(chest.x),
            sign.y.abs_diff(chest.y),
            sign.z.abs_diff(chest.z),
        );
        if sign.world != chest.world || !matches!(offset, (1, 0, 0) | (0, 1, 0) | (0, 0, 1)) {
            return Err("Place the sign directly next to the chest.".into());
        }
    }
    if !canonical_uuid(&shop.owner) || !valid_text(&shop.owner_name, 64) {
        return Err("Invalid shop owner.".into());
    }
    if item_key(&shop.item)? != shop.item {
        return Err("Invalid stored item ID.".into());
    }
    check_terms(shop.lot, shop.buy, shop.sell)
}

/// Returns (item count, total cents) for whole lots at the selected per-lot price.
pub fn quote(shop: &Shop, side: Side, lots: u32) -> Result<(u32, u64), String> {
    if !(1..=64).contains(&lots) {
        return Err("Trade 1 to 64 lots at a time.".into());
    }
    check_terms(shop.lot, shop.buy, shop.sell)?;
    let per_lot = match side {
        Side::Buy => shop.buy.ok_or("You cannot buy from this shop.")?,
        Side::Sell => shop.sell.ok_or("You cannot sell to this shop.")?,
    };
    let items = lots
        .checked_mul(u32::from(shop.lot))
        .filter(|&n| n <= 1728)
        .ok_or("Trade at most 1728 items at a time.")?;
    let total = per_lot
        .checked_mul(u64::from(lots))
        .ok_or("Trade total is too high.")?;
    Ok((items, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shop() -> Shop {
        Shop {
            chest: Pos {
                world: "minecraft:overworld".into(),
                x: 0,
                y: 64,
                z: -9,
            },
            sign: None,
            owner: "01234567-89ab-4cde-8123-456789abcdef".into(),
            owner_name: "Alex".into(),
            item: "minecraft:diamond".into(),
            lot: 16,
            buy: Some(50000),
            sell: Some(35000),
        }
    }

    #[test]
    fn prices_keep_exact_cents() {
        assert_eq!(price(" $5.2 "), Ok(520));
        assert_eq!(price("0.01"), Ok(1));
        assert_eq!(price("1000000000"), Ok(100_000_000_000));
        assert_eq!(money(520), "$5.20");
        assert_eq!(money(1), "$0.01");
        assert_eq!(money(u64::MAX), "$184467440737095516.15");
    }

    #[test]
    fn prices_reject_malformed_free_and_excessive_amounts() {
        for input in [
            "",
            "-",
            "0",
            "$0.00",
            "-1",
            "+1",
            "$-1.99",
            "1e3",
            "NaN",
            "$$5",
            "1.",
            "1.2.3",
            "1.000",
            "1.+2",
            "1000000000.01",
            "184467440737095516.16",
            "18446744073709551615",
        ] {
            assert!(price(input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn parses_full_and_short_sign_lines() -> Result<(), String> {
        let full = ["[Shop]", "16 Diamonds", "Buy: $500", "Sell: $350"].map(String::from);
        assert_eq!(
            parse_sign(&full)?,
            Offer {
                item: "minecraft:diamond".into(),
                lot: 16,
                buy: Some(50000),
                sell: Some(35000)
            }
        );
        let short = ["[shop]", "1 oak_log", "B 3.20", "S 2.50"].map(String::from);
        assert_eq!(
            parse_sign(&short)?,
            Offer {
                item: "minecraft:oak_log".into(),
                lot: 1,
                buy: Some(320),
                sell: Some(250)
            }
        );
        Ok(())
    }

    #[test]
    fn commands_and_signs_agree_on_one_sided_offers() -> Result<(), String> {
        let sign = [" [SHOP] ", "64 Iron Ingots", "", "s: $5"].map(String::from);
        let command = parse_offer("minecraft:iron_ingot", "64", "-", "5.00")?;
        assert_eq!(parse_sign(&sign)?, command);
        assert_eq!((command.buy, command.sell), (None, Some(500)));
        let sign = ["[Shop]", "2 Dark Oak Logs", "Buy: 7", "Sell: -"].map(String::from);
        let command = parse_offer("dark-oak-log", "2", "7", " ")?;
        assert_eq!(parse_sign(&sign)?, command);
        assert_eq!(label(&command.item), "Dark Oak Log");
        assert_eq!((command.buy, command.sell), (Some(700), None));
        Ok(())
    }

    #[test]
    fn rejects_wrong_sign_layout_or_price_direction() {
        assert!(parse_sign(&[]).is_err());
        for lines in [
            ["Shop", "1 Stone", "B 5", "S 3"],
            ["[Shop]", "Stone", "B 5", "S 3"],
            ["[Shop]", "1 Stone", "S 5", "B 3"],
            ["[Shop]", "1 Stone", "B 3", "S 5"],
            ["[Shop]", "1 Stone", "-", ""],
        ] {
            assert!(parse_sign(&lines.map(String::from)).is_err(), "{lines:?}");
        }
    }

    #[test]
    fn validates_items_and_lots_without_rewriting_vanilla_plurals() -> Result<(), String> {
        for name in ["bricks", "glass", "oak_stairs", "music_disc_blocks"] {
            let id = format!("minecraft:{name}");
            assert_eq!(parse_offer(&id, "1", "1", "1")?.item, id);
        }
        for item in [
            "",
            "air",
            "minecraft:air",
            "other:stone",
            "minecraft:",
            "a:b:c",
            "stone{tag}",
            "../stone",
            "iron__ingot",
        ] {
            assert!(parse_offer(item, "1", "1", "-").is_err(), "{item:?}");
        }
        for lot in ["", "0", "-1", "+1", "1.5", "65", "256"] {
            assert!(parse_offer("stone", lot, "1", "-").is_err(), "{lot:?}");
        }
        Ok(())
    }

    #[test]
    fn stored_shops_require_canonical_fields_and_valid_prices() -> serde_json::Result<()> {
        let valid = serde_json::to_value(shop())?;
        for (field, value) in [
            ("owner", json!("bad-uuid")),
            ("owner", json!("01234567-89AB-4cde-8123-456789abcdef")),
            ("owner_name", json!("   ")),
            ("item", json!("diamond")),
            ("item", json!("minecraft:diamonds")),
            ("lot", json!(0)),
            ("sell", json!(0)),
            ("sell", json!(50001)),
            ("buy", json!(u64::MAX)),
        ] {
            let mut raw = valid.clone();
            raw[field] = value;
            let saved = serde_json::from_value(raw)?;
            assert!(validate_shop(&saved).is_err(), "{field}");
        }
        Ok(())
    }

    #[test]
    fn signs_must_share_a_face_in_the_same_world() -> Result<(), String> {
        let mut shop = shop();
        validate_shop(&shop)?;
        let chest = shop.chest.clone();
        shop.sign = Some(Pos {
            y: 65,
            ..chest.clone()
        });
        validate_shop(&shop)?;
        for sign in [
            chest.clone(),
            Pos {
                x: 1,
                y: 65,
                ..chest.clone()
            },
            Pos {
                z: -11,
                ..chest.clone()
            },
            Pos {
                world: "nether".into(),
                y: 65,
                ..chest.clone()
            },
            Pos {
                x: i32::MIN,
                y: i32::MAX,
                z: i32::MAX,
                ..chest
            },
        ] {
            shop.sign = Some(sign);
            assert!(validate_shop(&shop).is_err());
        }
        shop.sign = None;
        shop.chest.world.clear();
        assert!(validate_shop(&shop).is_err());
        Ok(())
    }

    #[test]
    fn quotes_charge_per_lot_and_respect_disabled_sides() {
        let mut shop = shop();
        assert_eq!(quote(&shop, Side::Buy, 3), Ok((48, 150000)));
        assert_eq!(quote(&shop, Side::Sell, 3), Ok((48, 105000)));
        shop.buy = None;
        assert!(quote(&shop, Side::Buy, 1).is_err());
        assert_eq!(quote(&shop, Side::Sell, 1), Ok((16, 35000)));
        shop.sell = None;
        shop.buy = Some(100);
        assert!(quote(&shop, Side::Sell, 1).is_err());
    }

    #[test]
    fn quotes_enforce_both_limits_and_reject_overflow() {
        let mut shop = shop();
        for lots in [0, 65, u32::MAX] {
            assert!(quote(&shop, Side::Buy, lots).is_err());
        }
        shop.lot = 27;
        assert_eq!(quote(&shop, Side::Buy, 64), Ok((1728, 3_200_000)));
        shop.lot = 28;
        assert!(quote(&shop, Side::Buy, 64).is_err());
        shop.buy = Some(u64::MAX);
        assert!(quote(&shop, Side::Buy, 2).is_err());
    }
}
