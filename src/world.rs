use crate::model::{Pos, Shop, parse_sign};
use pumpkin_plugin_api::{
    Inventory, Player, Result, World, block_entity::BlockEntityType, common::BlockPos, uuid, world,
};

pub fn id(player: &Player) -> String {
    uuid::to_string(player.get_id())
}

pub fn key(world: &World) -> String {
    // Pumpkin assigns a fresh world UUID at each boot.
    format!("{}/{}", world.get_name(), world.get_dimension())
}

impl Pos {
    pub fn at(world: &World, pos: BlockPos) -> Self {
        Self {
            world: key(world),
            x: pos.x,
            y: pos.y,
            z: pos.z,
        }
    }

    pub fn block(&self) -> BlockPos {
        BlockPos {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }

    pub fn offset(&self, dx: i32, dy: i32, dz: i32) -> Self {
        Self {
            world: self.world.clone(),
            x: self.x + dx,
            y: self.y + dy,
            z: self.z + dz,
        }
    }

    pub fn coords(&self) -> String {
        format!("{}, {}, {}", self.x, self.y, self.z)
    }

    pub fn nearby(&self, player: &Player) -> bool {
        let (x, y, z) = player.get_position();
        let dx = x - (f64::from(self.x) + 0.5);
        let dy = y + 1.5 - (f64::from(self.y) + 0.5);
        let dz = z - (f64::from(self.z) + 0.5);
        dx * dx + dy * dy + dz * dz <= 49.0 && key(&player.get_world()) == self.world
    }
}

pub fn target(player: &Player) -> Result<Pos> {
    let hit = player
        .get_target_block_exact(6.0, false)
        .ok_or_else(|| "Look at a nearby chest, barrel or shop sign.".to_owned())?;
    Ok(Pos::at(&player.get_world(), hit.pos))
}

pub fn is_chest(world: &World, pos: &Pos) -> bool {
    matches!(
        world.get_block_entity(pos.block()),
        Some(BlockEntityType::ChestBlockEntity(_))
    )
}

pub fn backing(world: &World, sign: &Pos) -> Result<Pos> {
    let state = world::block_state_to_info(world.get_block_state_id(sign.block()))
        .ok_or("Missing sign.")?;
    if state.name.ends_with("_wall_sign") {
        let facing = state
            .properties
            .iter()
            .find(|(name, _)| name == "facing")
            .map(|(_, f)| f.as_str());
        return match facing {
            Some("north") => Ok(sign.offset(0, 0, 1)),
            Some("south") => Ok(sign.offset(0, 0, -1)),
            Some("east") => Ok(sign.offset(-1, 0, 0)),
            Some("west") => Ok(sign.offset(1, 0, 0)),
            _ => Err("Cannot determine the back of this sign.".into()),
        };
    }
    if state.name.ends_with("_sign") && !state.name.ends_with("_hanging_sign") {
        return Ok(sign.offset(0, -1, 0));
    }
    Err("Attach a regular sign to a single chest or barrel.".into())
}

pub fn container(world: &World, pos: &Pos, exclusive: bool) -> Result<Inventory> {
    if key(world) != pos.world || !world.is_chunk_loaded(pos.x >> 4, pos.z >> 4) {
        return Err("Shop is out of range.".into());
    }
    let container = match world.get_block_entity(pos.block()) {
        Some(BlockEntityType::ChestBlockEntity(chest)) => {
            let properties = world::get_block_properties(world.get_block_state_id(pos.block()));
            if !properties.iter().any(|(k, v)| k == "type" && v == "single") {
                return Err("Use a single chest. Double chests aren't supported.".into());
            }
            if exclusive && chest.viewer_count() != 0 {
                return Err("Someone has the chest open. Try again after they close it.".into());
            }
            chest.get_container()
        }
        Some(BlockEntityType::BarrelBlockEntity(barrel)) => {
            if exclusive
                && world::get_block_properties(world.get_block_state_id(pos.block()))
                    .iter()
                    .any(|(k, v)| k == "open" && v == "true")
            {
                return Err("Someone has the barrel open. Try again after they close it.".into());
            }
            barrel.get_container()
        }
        _ => return Err("Use a single chest or barrel for shop stock.".into()),
    };
    Ok(container.get_inventory())
}

pub fn check_sign(world: &World, shop: &Shop) -> Result<()> {
    let Some(sign) = &shop.sign else {
        return Ok(());
    };
    let message = "Shop sign changed or missing. The owner must remove and recreate the shop.";
    if backing(world, sign)? != shop.chest {
        return Err(message.into());
    }
    let Some(BlockEntityType::SignBlockEntity(block)) = world.get_block_entity(sign.block()) else {
        return Err(message.into());
    };
    // SignChangeEvent contains literal strings. The saved block contains JSON components.
    let lines: Vec<_> = block
        .get_front_text()
        .messages
        .into_iter()
        .map(|line| {
            pumpkin_plugin_api::TextComponent::from_json(&line)
                .map(|c| c.get_text())
                .unwrap_or(line)
        })
        .collect();
    let offer = parse_sign(&lines).map_err(|_| message)?;
    if offer.item != shop.item
        || offer.lot != shop.lot
        || offer.buy != shop.buy
        || offer.sell != shop.sell
    {
        return Err(message.into());
    }
    Ok(())
}
