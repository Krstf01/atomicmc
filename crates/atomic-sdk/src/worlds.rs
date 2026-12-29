//! The Worlds of this Instance. The first one is always there; more can come and go. Since 1.1.
//!
//! ```
//! # use atomic_sdk::prelude::*;
//! # fn f(player: Player) -> Result<()> {
//! let arena = World::named("arena-1")?;
//! spawn(async move {
//!     match worlds::create(arena, WorldSource::schematic("lighthouse.schem")).await {
//!         Ok(made) => drop(player.teleport(made.spawn)),
//!         Err(e) => player.tell(e.message),
//!     }
//! });
//! # Ok(())
//! # }
//! ```

use crate::rt::ask;
use crate::{Operation, Result, World, WorldInfo, WorldSource, fail};
use atomic_plugin_api::Request;

/// All Worlds that are open, the first one first.
pub fn list() -> Vec<WorldInfo> {
    ask(&Request::Worlds).unwrap_or_default()
}

/// A World that is open, by its name.
pub fn get(name: &str) -> Result<WorldInfo> {
    match list().into_iter().find(|w| w.world == name) {
        Some(world) => Ok(world),
        None => fail(format!("There is no World {name}")),
    }
}

/// Make a World. It is worked on beside the game, and players can go there once this is done. It stays until somebody
/// deletes it, also when the server restarts.
pub fn create(world: World, from: WorldSource) -> Operation<WorldInfo> {
    Operation::start(&Request::MakeWorld { world, from })
}

/// Undo everything that happened in a World since it was made. Who is in it goes to the spawn of the Instance first.
pub fn reset(world: World) -> Result<()> {
    ask(&Request::ResetWorld { world })
}

/// Take a World away. Who is in it goes to the spawn of the Instance first. Its folder is kept in `state/removed/worlds`.
pub fn delete(world: World) -> Result<()> {
    ask(&Request::DeleteWorld { world })
}
