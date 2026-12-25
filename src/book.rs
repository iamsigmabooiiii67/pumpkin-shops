use crate::model::{Pos, Shop, validate_shop};
use crate::storage;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const SHOPS: &str = "shops.json";
const MAX_SHOPS: usize = 4096;
const QUOTE_TTL: Duration = Duration::from_secs(60);
const PLACEMENT_TTL: Duration = Duration::from_secs(300);

struct Selection {
    chest: Pos,
    token: u64,
    time: Instant,
}

#[derive(Default)]
pub struct Book {
    shops: HashMap<Pos, Shop>,
    signs: HashMap<Pos, Pos>,
    placed: HashMap<String, (Pos, Instant)>,
    selections: HashMap<String, Selection>,
    busy: HashSet<String>,
    viewers: HashMap<String, Pos>,
    pub menus: HashMap<String, crate::menu::Session>,
    pub prompts: HashMap<String, (crate::menu::Prompt, Instant)>,
}

pub fn lock(book: &Mutex<Book>) -> MutexGuard<'_, Book> {
    book.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Book {
    pub fn load() -> Result<Self, String> {
        let mut book = Self::default();
        for shop in storage::load::<Vec<Shop>>(SHOPS)?.unwrap_or_default() {
            book.index(shop)?;
        }
        Ok(book)
    }

    fn index(&mut self, shop: Shop) -> Result<(), String> {
        validate_shop(&shop)?;
        if self.shops.len() >= MAX_SHOPS {
            return Err("Server shop limit reached.".into());
        }
        if self.find(&shop.chest).is_some()
            || shop.sign.as_ref().is_some_and(|s| self.find(s).is_some())
        {
            return Err("There's already a shop here.".into());
        }
        if let Some(sign) = &shop.sign {
            self.signs.insert(sign.clone(), shop.chest.clone());
        }
        self.shops.insert(shop.chest.clone(), shop);
        Ok(())
    }

    pub fn all(&self) -> impl Iterator<Item = &Shop> {
        self.shops.values()
    }

    pub fn find(&self, pos: &Pos) -> Option<&Shop> {
        self.shops.get(self.signs.get(pos).unwrap_or(pos))
    }

    pub fn busy(&self, id: &str) -> bool {
        self.busy.contains(id)
    }

    pub fn placed(&mut self, id: String, pos: Pos) {
        self.forget(&pos);
        self.placed.insert(id, (pos, Instant::now()));
    }

    pub fn forget(&mut self, pos: &Pos) {
        self.placed.retain(|_, (p, _)| p != pos);
    }

    pub fn leave(&mut self, id: &str) {
        self.placed.remove(id);
        self.prompts.remove(id);
        self.selections.remove(id);
        self.closed(id);
    }

    pub fn opened(&mut self, id: String, pos: Pos) -> bool {
        if self.busy(&id)
            || self
                .find(&pos)
                .is_some_and(|s| s.owner != id || s.chest != pos)
        {
            return false;
        }
        self.viewers.insert(id, pos);
        true
    }

    pub fn closed(&mut self, id: &str) {
        self.menus.remove(id);
        self.viewers.remove(id);
    }

    pub fn check_closed(&self, pos: &Pos) -> Result<(), String> {
        if self.viewers.values().any(|p| p == pos) {
            return Err("Stock is open. Close it before trading.".into());
        }
        Ok(())
    }

    pub fn can_create(
        &self,
        owner: &str,
        pos: &Pos,
        adopt: bool,
        limit: usize,
    ) -> Result<(), String> {
        self.check_closed(pos)?;
        if self.find(pos).is_some() {
            return Err(
                "This shop is already registered. Remove it before changing prices.".into(),
            );
        }
        if !adopt
            && !self
                .placed
                .get(owner)
                .is_some_and(|(p, t)| p == pos && t.elapsed() < PLACEMENT_TTL)
        {
            return Err("Place your own single chest or barrel first. Use the last one you placed within 5 minutes.".into());
        }
        if self.all().filter(|s| s.owner == owner).count() >= limit {
            return Err(format!("You can own up to {limit} shops."));
        }
        Ok(())
    }

    pub fn create(&mut self, shop: Shop, adopt: bool, limit: usize) -> Result<(), String> {
        self.can_create(&shop.owner, &shop.chest, adopt, limit)?;
        self.index(shop.clone())?;
        if let Err(err) = self.save() {
            self.unindex(&shop);
            return Err(err);
        }
        self.forget(&shop.chest);
        Ok(())
    }

    fn unindex(&mut self, shop: &Shop) {
        self.shops.remove(&shop.chest);
        if let Some(pos) = &shop.sign {
            self.signs.remove(pos);
        }
        self.selections.retain(|_, q| q.chest != shop.chest);
    }

    fn save(&self) -> Result<(), String> {
        storage::save(SHOPS, &self.all().collect::<Vec<_>>())
    }

    pub fn remove(&mut self, shop: &Shop, id: &str, admin: bool) -> Result<(), String> {
        if shop.owner != id && !admin {
            return Err("Only the owner can remove this shop.".into());
        }
        if self.busy(&shop.owner) || self.find(&shop.chest) != Some(shop) {
            return Err("Shop busy or changed. Try again.".into());
        }
        self.unindex(shop);
        if let Err(err) = self.save() {
            self.index(shop.clone())?;
            return Err(err);
        }
        if shop.owner == id {
            self.placed(shop.owner.clone(), shop.chest.clone());
        }
        Ok(())
    }

    pub fn select(&mut self, id: String, shop: &Shop, token: u64) -> Result<(), String> {
        if self.find(&shop.chest) != Some(shop) {
            return Err("This shop has changed. Inspect it again.".into());
        }
        self.selections.insert(
            id,
            Selection {
                chest: shop.chest.clone(),
                token,
                time: Instant::now(),
            },
        );
        Ok(())
    }

    pub fn selected(&self, id: &str, token: Option<u64>) -> Result<Shop, String> {
        let selection = self
            .selections
            .get(id)
            .filter(|s| s.time.elapsed() < QUOTE_TTL && token.is_none_or(|t| s.token == t));
        selection
            .and_then(|s| self.shops.get(&s.chest))
            .cloned()
            .ok_or_else(|| "Right-click a shop to see the current offer first.".to_owned())
    }
}

// The host can dispatch another callback while a transfer awaits inventory or IPC.
// Reserve both accounts, but release the mutex before calling the host.
pub struct Reservation<'a> {
    book: &'a Mutex<Book>,
    id: &'a str,
    owner: Option<&'a str>,
}

impl<'a> Reservation<'a> {
    pub fn customer(book: &'a Mutex<Book>, id: &'a str) -> Result<Self, String> {
        if !lock(book).busy.insert(id.into()) {
            return Err("Another trade is in progress. Try again.".into());
        }
        Ok(Self {
            book,
            id,
            owner: None,
        })
    }

    pub fn acquire(book: &'a Mutex<Book>, id: &'a str, owner: &'a str) -> Result<Self, String> {
        let mut state = lock(book);
        if state.busy(id) || state.busy(owner) {
            return Err("Another trade is in progress. Try again.".into());
        }
        if id == owner {
            return Err("You can't trade with your own shop.".into());
        }
        state.busy.insert(id.into());
        state.busy.insert(owner.into());
        Ok(Self {
            book,
            id,
            owner: Some(owner),
        })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut state = lock(self.book);
        state.busy.remove(self.id);
        if let Some(owner) = self.owner {
            state.busy.remove(owner);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(x: i32) -> Pos {
        Pos {
            world: "world".into(),
            x,
            y: 72,
            z: 4,
        }
    }

    fn shop() -> Shop {
        Shop {
            chest: position(10),
            sign: Some(position(11)),
            owner_name: "Owner".into(),
            owner: "a9012345-1234-4000-b123-123456789abc".into(),
            item: "minecraft:diamond".into(),
            lot: 2,
            buy: Some(1000),
            sell: Some(700),
        }
    }

    #[test]
    fn cannot_claim_someone_elses_chest_or_reuse_a_placement() {
        let mut book = Book::default();
        book.placed("a".into(), position(1));
        assert!(book.can_create("a", &position(1), false, 2).is_ok());
        assert!(book.can_create("b", &position(1), false, 2).is_err());
        book.placed("b".into(), position(1));
        assert!(book.can_create("a", &position(1), false, 2).is_err());
        book.leave("b");
        assert!(book.can_create("b", &position(1), false, 2).is_err());
    }

    #[test]
    fn protects_the_sign_and_rejects_expired_or_replaced_offers() {
        let mut book = Book::default();
        let s = shop();
        book.index(s.clone()).unwrap();
        assert_eq!(book.find(&position(11)), Some(&s));
        let mut other = s.clone();
        other.chest = position(12);
        assert!(book.index(other).is_err());
        assert!(book.remove(&s, "buyer", false).is_err());
        book.select("buyer".into(), &s, 7).unwrap();
        assert!(book.selected("buyer", Some(8)).is_err());
        assert_eq!(book.selected("buyer", Some(7)).unwrap(), s);
        book.selections.get_mut("buyer").unwrap().time -= QUOTE_TTL;
        assert!(book.selected("buyer", None).is_err());
        book.select("buyer".into(), &s, 8).unwrap();
        book.unindex(&s);
        book.index(s).unwrap();
        assert!(book.selected("buyer", Some(8)).is_err());
    }

    #[test]
    fn independent_trades_do_not_lock_each_other() {
        let book = Mutex::new(Book::default());
        let active = Reservation::acquire(&book, "a", "b").unwrap();
        assert!(Reservation::acquire(&book, "b", "c").is_err());
        assert!(Reservation::acquire(&book, "d", "a").is_err());
        assert!(Reservation::acquire(&book, "d", "e").is_ok());
        drop(active);
        assert!(Reservation::acquire(&book, "a", "b").is_ok());
        assert!(Reservation::acquire(&book, "z", "z").is_err());
    }
}
