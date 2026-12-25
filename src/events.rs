use crate::Shops;
use crate::book::{Book, lock};
use crate::market::tell;
use crate::model::{Pos, parse_sign};
use crate::world::{self, backing, id, key};
use pumpkin_plugin_api::common::{BlockPos, Hand, NamedColor};
use pumpkin_plugin_api::events::*;
use pumpkin_plugin_api::events_wit::InteractAction;
use pumpkin_plugin_api::{Context, EventPriority, Server, World, scheduler};

pub fn register(context: &Context, shops: &Shops) {
    macro_rules! listen {
        ($($kind:ty),+ $(,)?) => {$(
            context.register_event_handler::<$kind, _>(shops.clone(), EventPriority::Normal, true);
        )+};
    }
    listen!(
        BlockPlaceEvent,
        BlockBreakEvent,
        BlockDestroyEvent,
        BlockBurnEvent,
        BlockPistonExtendEvent,
        BlockPistonRetractEvent,
        BlockExplodeEvent,
        EntityExplodeEvent,
        InventoryMoveItemEvent,
        InventoryOpenEvent,
        InventoryCloseEvent,
        InventoryClickEvent,
        InventoryDragEvent,
        PlayerDropItemEvent,
        PlayerInteractEvent,
        PlayerOpenSignEvent,
        SignChangeEvent,
        PlayerJoinEvent,
        PlayerChatEvent,
        PlayerLeaveEvent,
    );
}

macro_rules! block_when {
    ($kind:ty, |$shops:ident, $data:ident| $test:expr) => {
        impl EventHandler<$kind> for Shops {
            async fn handle(&self, _: Server, event: EventRef<'_, $kind>) {
                let Ok(mut $data) = event.get() else { return };
                let $shops = self;
                if !$data.cancelled && $test {
                    $data.cancelled = true;
                    if event.set($data).is_err() {
                        tracing::error!("Cannot cancel {}", stringify!($kind));
                    }
                }
            }
        }
    };
}

block_when!(InventoryClickEvent, |s, e| s.menu_click(&e).await);
block_when!(PlayerChatEvent, |s, e| s
    .menu_input(&e.player, &e.message)
    .await);
block_when!(InventoryDragEvent, |s, e| {
    let account = id(&e.player);
    let book = lock(&s.0.book);
    book.busy(&account) || book.menus.contains_key(&account)
});
block_when!(PlayerDropItemEvent, |s, e| lock(&s.0.book)
    .busy(&id(&e.player)));
block_when!(PlayerOpenSignEvent, |s, e| lock(&s.0.book)
    .find(&Pos::at(&e.player.get_world(), e.block_pos))
    .is_some());
block_when!(InventoryMoveItemEvent, |s, e| {
    let from = Pos::at(&e.target_world, e.source_pos);
    let to = Pos::at(&e.target_world, e.target_pos);
    let book = lock(&s.0.book);
    book.find(&from).is_some() || book.find(&to).is_some()
});
block_when!(InventoryOpenEvent, |s, e| {
    let account = id(&e.player);
    match e.block_pos {
        Some(pos) => !lock(&s.0.book).opened(account, Pos::at(&e.target_world, pos)),
        None => lock(&s.0.book).busy(&account),
    }
});

impl EventHandler<InventoryCloseEvent> for Shops {
    async fn handle(&self, _: Server, event: EventRef<'_, InventoryCloseEvent>) {
        if let Ok(e) = event.get() {
            lock(&self.0.book).closed(&id(&e.player));
        }
    }
}

impl EventHandler<PlayerLeaveEvent> for Shops {
    async fn handle(&self, _: Server, event: EventRef<'_, PlayerLeaveEvent>) {
        if let Ok(e) = event.get() {
            lock(&self.0.book).leave(&id(&e.player));
        }
    }
}

impl EventHandler<PlayerJoinEvent> for Shops {
    async fn handle(&self, _: Server, event: EventRef<'_, PlayerJoinEvent>) {
        let Ok(e) = event.get() else { return };
        if e.cancelled {
            return;
        }
        let player = e.player.get_id();
        let shops = self.clone();
        scheduler::schedule_delayed_task(20, move |server| async move {
            if let Some(player) = server.get_player_by_uuid(player) {
                shops.notify(&player);
            }
        });
    }
}

block_when!(BlockPlaceEvent, |s, e| {
    let world = e.player.get_world();
    let pos = Pos::at(&world, e.block_pos);
    let account = id(&e.player);
    let mut book = lock(&s.0.book);
    let merging = e.block_placed == "minecraft:chest"
        && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(x, z)| {
            let other = pos.offset(x, 0, z);
            book.find(&other).is_some_and(|shop| shop.chest == other)
                && world::is_chest(&world, &other)
        });
    if merging || book.find(&pos).is_some() || book.busy(&account) {
        true
    } else {
        if e.can_build
            && matches!(
                e.block_placed.as_str(),
                "minecraft:chest" | "minecraft:barrel"
            )
        {
            book.placed(account, pos);
        }
        false
    }
});

fn protected(book: &mut Book, pos: &Pos) -> bool {
    book.forget(pos);
    book.find(pos).is_some()
}

block_when!(BlockBreakEvent, |s, e| {
    let pos = Pos::at(&e.target_world, e.block_pos);
    let denied = protected(&mut lock(&s.0.book), &pos);
    if denied && let Some(player) = &e.player {
        tell(
            player,
            "Protected shop. The owner can use /shop remove.",
            NamedColor::Yellow,
        );
    }
    denied
});
block_when!(BlockDestroyEvent, |s, e| protected(
    &mut lock(&s.0.book),
    &Pos::at(&e.target_world, e.block_pos)
));
block_when!(BlockBurnEvent, |s, e| protected(
    &mut lock(&s.0.book),
    &Pos::at(&e.target_world, e.block_pos)
));

impl Shops {
    fn protect_blocks(&self, world: &World, blocks: &mut Vec<BlockPos>) -> bool {
        let before = blocks.len();
        let world = key(world);
        let mut book = lock(&self.0.book);
        blocks.retain(|p| {
            !protected(
                &mut book,
                &Pos {
                    world: world.clone(),
                    x: p.x,
                    y: p.y,
                    z: p.z,
                },
            )
        });
        blocks.len() != before
    }
}

block_when!(BlockPistonExtendEvent, |s, e| s
    .protect_blocks(&e.target_world, &mut e.blocks));
block_when!(BlockPistonRetractEvent, |s, e| s
    .protect_blocks(&e.target_world, &mut e.blocks));

macro_rules! explosion {
    ($kind:ty) => {
        impl EventHandler<$kind> for Shops {
            async fn handle(&self, _: Server, event: EventRef<'_, $kind>) {
                let Ok(mut e) = event.get() else { return };
                if !e.cancelled
                    && self.protect_blocks(&e.target_world, &mut e.affected_blocks)
                    && event.set(e).is_err()
                {
                    tracing::error!("Cannot protect shop from explosion");
                }
            }
        }
    };
}
explosion!(BlockExplodeEvent);
explosion!(EntityExplodeEvent);

block_when!(SignChangeEvent, |s, e| {
    let pos = Pos::at(&e.target_world, e.block_pos);
    if lock(&s.0.book).find(&pos).is_some() {
        true
    } else if e.is_front_text
        && e.lines
            .first()
            .is_some_and(|l| l.trim().eq_ignore_ascii_case("[shop]"))
    {
        let result = async {
            let offer = parse_sign(&e.lines)?;
            let chest = backing(&e.target_world, &pos)?;
            s.create(&e.player, chest, Some(pos), offer, false).await
        }
        .await;
        if let Err(err) = result {
            tell(&e.player, &err, NamedColor::Red);
            true
        } else {
            false
        }
    } else {
        false
    }
});

block_when!(PlayerInteractEvent, |s, e| {
    let account = id(&e.player);
    if lock(&s.0.book).busy(&account) {
        true
    } else {
        let Some(clicked) = e.clicked_pos else { return };
        let pos = Pos::at(&e.player.get_world(), clicked);
        let Some(shop) = lock(&s.0.book).find(&pos).cloned() else {
            return;
        };
        let right = e.action == InteractAction::RightClickBlock;
        if right && pos == shop.chest && account == shop.owner {
            false
        } else {
            if right
                && e.hand == Hand::Right
                && let Err(err) = s.open_chest(&e.player, &shop).await
            {
                tell(&e.player, &err, NamedColor::Red);
            }
            if !right && account == shop.owner {
                tell(
                    &e.player,
                    "Use /shop remove before breaking a shop.",
                    NamedColor::Yellow,
                );
            }
            true
        }
    }
});
