use pumpkin_plugin_api::{Inventory, ItemStack, ItemStackExt};

async fn plain_item(id: &str) -> Result<ItemStack, String> {
    // The host resolves unknown keys to air and returns bare registry names.
    let stack = ItemStack::new(id, 1);
    if matches!(id, "air" | "minecraft:air") || !stack.matches_item(id).await {
        return Err(format!("Unknown or empty item: {id}."));
    }
    Ok(stack)
}

pub async fn validate_item(id: &str) -> Result<(), String> {
    plain_item(id).await.map(drop)
}

pub async fn count(chest: &Inventory, item: &str) -> u32 {
    let Ok(stack) = plain_item(item).await else {
        return 0;
    };
    chest.count_matching(stack).await
}

pub async fn room(bag: &Inventory, item: &str) -> Result<(u32, u32), String> {
    let size = plain_item(item)
        .await?
        .get_max_count()
        .await
        .min(bag.get_max_stack_size());
    let mut capacity = 0;
    for index in 0..bag.get_size() {
        let slot = InventorySlot {
            inventory: bag,
            item,
            index,
        };
        if let Some(n) = slot.read().await {
            capacity += u32::from(size.saturating_sub(n));
        }
    }
    Ok((u32::from(size), capacity.min(2304)))
}

trait Slot: Copy {
    // Zero is empty. None is occupied by a different item or component patch.
    async fn read(self) -> Option<u8>;
    async fn write(self, count: u8);
}

#[derive(Clone, Copy)]
struct InventorySlot<'a> {
    inventory: &'a Inventory,
    index: u32,
    item: &'a str,
}

impl Slot for InventorySlot<'_> {
    async fn read(self) -> Option<u8> {
        let Some(stack) = self.inventory.get_item(self.index) else {
            return Some(0);
        };
        // is_similar compares the entire patch, including removed components.
        if !stack.is_similar(ItemStack::new(self.item, 1)).await {
            return None;
        }
        Some(stack.get_count().await)
    }

    async fn write(self, count: u8) {
        let stack = (count != 0).then(|| ItemStack::new(self.item, count));
        self.inventory.set_item(self.index, stack).await;
    }
}

struct Change<S> {
    slot: S,
    before: u8,
    after: u8,
}

pub struct Transfer<'a> {
    changes: Vec<Change<InventorySlot<'a>>>,
}

/// Hold the trade guard across preparation, commit and any rollback.
pub async fn prepare<'a>(
    source: &'a Inventory,
    destination: &'a Inventory,
    item: &'a str,
    amount: u32,
) -> Result<Transfer<'a>, String> {
    if std::ptr::eq(source, destination) {
        return Err("A trade needs two different inventories.".into());
    }
    let limit = plain_item(item)
        .await?
        .get_max_count()
        .await
        .min(destination.get_max_stack_size());
    let slot = |inventory, index| InventorySlot {
        inventory,
        index,
        item,
    };
    let stock = source
        .all_slots_by_id(item)
        .into_iter()
        .map(|i| slot(source, i));
    let storage = (0..destination.get_size()).map(|i| slot(destination, i));
    let changes = plan(stock, storage, amount, limit).await?;
    Ok(Transfer { changes })
}

async fn plan<S: Slot>(
    source: impl Iterator<Item = S>,
    destination: impl Iterator<Item = S>,
    amount: u32,
    limit: u8,
) -> Result<Vec<Change<S>>, String> {
    let changes = take(source, amount).await?;
    fill(changes, destination, amount, limit).await
}

pub async fn collect<'a>(
    source: &'a Inventory,
    item: &'a str,
    amount: u32,
) -> Result<Transfer<'a>, String> {
    plain_item(item).await?;
    let slots = source
        .all_slots_by_id(item)
        .into_iter()
        .map(|index| InventorySlot {
            inventory: source,
            index,
            item,
        });
    let changes = take(slots, amount).await?;
    Ok(Transfer { changes })
}

pub async fn collect_many<'a>(
    source: &'a Inventory,
    items: &[(&'a str, u32)],
) -> Result<Transfer<'a>, String> {
    let mut changes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for &(item, count) in items {
        if !seen.insert(item.trim_start_matches("minecraft:")) {
            return Err("Duplicate item in selection.".into());
        }
        changes.extend(collect(source, item, count).await?.changes);
    }
    Ok(Transfer { changes })
}

async fn take<S: Slot>(
    source: impl Iterator<Item = S>,
    amount: u32,
) -> Result<Vec<Change<S>>, String> {
    if amount == 0 {
        return Err("Trade at least one item.".into());
    }
    let mut changes = Vec::new();
    let mut left = amount;
    for slot in source {
        let Some(before) = slot.read().await.filter(|&n| n > 0) else {
            continue;
        };
        let take = left.min(u32::from(before)) as u8;
        changes.push(Change {
            slot,
            before,
            after: before - take,
        });
        left -= u32::from(take);
        if left == 0 {
            break;
        }
    }
    if left != 0 {
        return Err("Not enough matching plain items for this trade.".into());
    }

    Ok(changes)
}

pub async fn delivery<'a>(
    destination: &'a Inventory,
    item: &'a str,
    amount: u32,
) -> Result<Transfer<'a>, String> {
    let limit = plain_item(item)
        .await?
        .get_max_count()
        .await
        .min(destination.get_max_stack_size());
    if !(1..=2304).contains(&amount) {
        return Err("Invalid quantity.".into());
    }
    let slots = (0..destination.get_size()).map(|index| InventorySlot {
        inventory: destination,
        index,
        item,
    });
    let changes = fill(Vec::new(), slots, amount, limit).await?;
    Ok(Transfer { changes })
}

async fn fill<S: Slot>(
    mut changes: Vec<Change<S>>,
    destination: impl Iterator<Item = S>,
    amount: u32,
    limit: u8,
) -> Result<Vec<Change<S>>, String> {
    let mut available = Vec::new();
    for slot in destination {
        if let Some(before) = slot.read().await
            && before < limit
        {
            available.push((slot, before));
        }
    }
    available.sort_by_key(|&(_, before)| before == 0);
    let mut left = amount;
    for (slot, before) in available {
        let add = left.min(u32::from(limit - before)) as u8;
        changes.push(Change {
            slot,
            before,
            after: before + add,
        });
        left -= u32::from(add);
        if left == 0 {
            return Ok(changes);
        }
    }
    Err("Not enough inventory space for this trade.".into())
}

const CHANGED: &str = "Inventory changed during the trade.";
const INCOMPLETE: &str = "Inventory transfer interrupted. Ask an admin to check both inventories.";

fn reversed<S: Slot>(changes: &[Change<S>]) -> impl Iterator<Item = Change<S>> {
    changes.iter().rev().map(|change| Change {
        slot: change.slot,
        before: change.after,
        after: change.before,
    })
}

impl<S: Slot> Change<S> {
    // set_item has no status. A third state is ambiguous: refunding the source
    // could duplicate items that have already moved out of the destination.
    async fn try_write(&self) -> Result<bool, String> {
        if self.slot.read().await != Some(self.before) {
            return Ok(false);
        }
        self.slot.write(self.after).await;
        match self.slot.read().await {
            Some(n) if n == self.after => Ok(true),
            Some(n) if n == self.before => Ok(false),
            _ => Err(INCOMPLETE.into()),
        }
    }
}

async fn apply<S: Slot>(changes: &[Change<S>]) -> Result<(), String> {
    for change in changes {
        if change.slot.read().await != Some(change.before) {
            return Err(CHANGED.into());
        }
    }
    for (i, change) in changes.iter().enumerate() {
        if change.try_write().await? {
            continue;
        }
        for undo in reversed(&changes[..i]) {
            if !undo.try_write().await? {
                return Err(INCOMPLETE.into());
            }
        }
        return Err(CHANGED.into());
    }
    Ok(())
}

impl Transfer<'_> {
    pub async fn commit(&self) -> Result<(), String> {
        apply(&self.changes).await
    }

    pub async fn rollback(&self) -> Result<(), String> {
        let undo: Vec<_> = reversed(&self.changes).collect();
        apply(&undo).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    #[derive(Default)]
    struct TestSlot {
        value: Cell<Option<u8>>,
        writes: Cell<u32>,
        reject: bool,
    }

    fn slot(value: Option<u8>) -> TestSlot {
        TestSlot {
            value: Cell::new(value),
            ..TestSlot::default()
        }
    }

    fn contents<const N: usize>(slots: &[TestSlot; N]) -> [Option<u8>; N] {
        slots.each_ref().map(|slot| slot.value.get())
    }

    impl Slot for &TestSlot {
        async fn read(self) -> Option<u8> {
            self.value.get()
        }

        async fn write(self, count: u8) {
            self.writes.set(self.writes.get() + 1);
            if !self.reject {
                self.value.set(Some(count));
            }
        }
    }

    fn run<T>(future: impl Future<Output = Result<T, String>>) -> Result<T, String> {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(result) => result,
            Poll::Pending => Err("Test slots should complete synchronously".into()),
        }
    }

    #[test]
    fn fills_partial_stacks_first_and_restores_exact_slots() -> Result<(), String> {
        let from = [Some(5), None, Some(16)].map(slot);
        let to = [Some(0), None, Some(13), Some(16)].map(slot);
        let changes = run(plan(from.iter(), to.iter(), 18, 16))?;
        run(apply(&changes))?;
        assert_eq!(contents(&from), [Some(0), None, Some(3)]);
        assert_eq!(contents(&to), [Some(15), None, Some(16), Some(16)]);
        let undo: Vec<_> = reversed(&changes).collect();
        run(apply(&undo))?;
        assert_eq!(contents(&from), [Some(5), None, Some(16)]);
        assert_eq!(contents(&to), [Some(0), None, Some(13), Some(16)]);
        assert_eq!(to[3].writes.get(), 0);
        Ok(())
    }

    #[test]
    fn rejects_short_stock_and_insufficient_nonstackable_slots() {
        let from = [Some(1), None, Some(1)].map(slot);
        let to = [Some(1), Some(0), None].map(slot);
        assert!(run(plan(from.iter(), to.iter(), 2, 1)).is_err());
        assert!(run(plan(from.iter(), to.iter(), 3, 64)).is_err());
        assert!(run(plan(from.iter(), to.iter(), 257, 64)).is_err());
        assert!(run(plan(from.iter(), to.iter(), 0, 64)).is_err());
    }

    #[test]
    fn rejected_write_undoes_both_sides_of_a_partial_transfer() -> Result<(), String> {
        let from = [slot(Some(10))];
        let to = [
            slot(Some(62)),
            TestSlot {
                reject: true,
                ..slot(Some(0))
            },
        ];
        let changes = run(plan(from.iter(), to.iter(), 5, 64))?;
        assert_eq!(run(apply(&changes)), Err(CHANGED.into()));
        assert_eq!(from[0].value.get(), Some(10));
        assert_eq!(to[0].value.get(), Some(62));
        assert_eq!(to[1].value.get(), Some(0));
        Ok(())
    }

    #[test]
    fn stale_slots_stop_commit_and_rollback_before_any_writes() -> Result<(), String> {
        let from = [slot(Some(4))];
        let to = [slot(Some(0))];
        let changes = run(plan(from.iter(), to.iter(), 4, 64))?;
        to[0].value.set(None);
        assert_eq!(run(apply(&changes)), Err(CHANGED.into()));
        assert_eq!(from[0].writes.get(), 0);
        to[0].value.set(Some(0));
        run(apply(&changes))?;
        from[0].value.set(Some(1));
        let undo: Vec<_> = reversed(&changes).collect();
        assert_eq!(run(apply(&undo)), Err(CHANGED.into()));
        assert_eq!(to[0].writes.get(), 1);
        assert_eq!(from[0].value.get(), Some(1));
        Ok(())
    }
}
