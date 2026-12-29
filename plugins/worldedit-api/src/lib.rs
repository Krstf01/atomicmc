//! What the worldedit plugin offers to other plugins. Depend on this crate, install `worldedit` where your plugin runs,
//! and call:
//!
//! ```
//! use atomic_sdk::edit::Action;
//! use atomic_sdk::prelude::*;
//! use worldedit_api::{Do, EDIT, SELECTION};
//!
//! /// Turn what the player selected into a meadow. `//undo` takes it back.
//! fn meadow(player: &Player) -> Result<()> {
//!     let Some(selection) = SELECTION.call(&player.id)? else {
//!         return atomic_sdk::fail("Select something first");
//!     };
//!     EDIT.call(&Do::new(player, selection.region.clone(), Action::Lay { pattern: "grass_block".into() }))?;
//!     EDIT.call(&Do::new(player, selection.region, Action::Flora { density: 20.0 }))
//! }
//! ```
//!
//! This is about players: what they selected, and edits in their name. A plugin that edits for itself does not need
//! `worldedit` at all; it uses `atomic_sdk::edit`.

use atomic_sdk::edit::{Action, EditSession, Region};
use atomic_sdk::prelude::*;

/// The name of the plugin in `plugins = [...]`.
pub const PLUGIN: &str = "worldedit";

/// What a player selected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    #[serde(default)]
    pub world: World,
    pub dimension: Dimension,
    pub region: Region,
    /// The lowest and the highest corner of a box around it.
    pub from: BlockPos,
    pub to: BlockPos,
}

/// A new selection for a player; `None` takes it away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Select {
    pub player: PlayerId,
    pub selection: Option<Corners>,
}

/// Two corners of a box.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Corners {
    #[serde(default)]
    pub world: World,
    pub dimension: Dimension,
    pub from: BlockPos,
    pub to: BlockPos,
}

/// An edit in the name of a player, in the World they are in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Do {
    pub player: PlayerId,
    pub region: Option<Region>,
    pub action: Action,
    pub mask: Option<String>,
}

impl Do {
    pub fn new(player: &Player, region: Region, action: Action) -> Self {
        Self { player: player.id, region: Some(region), action, mask: None }
    }
}

/// Where a player may build.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fence {
    pub player: PlayerId,
    /// Counts for every edit of the player on top of the player's own masks, which cannot change it. `None` lifts it.
    pub mask: Option<String>,
}

/// What a player selected.
pub const SELECTION: Export<PlayerId, Option<Selection>> = Export::new(PLUGIN, "selection");

/// Select something for a player.
pub const SELECT: Export<Select, ()> = Export::new(PLUGIN, "select");

/// Edit as if the player had typed it: with their masks and limit, their clipboard, and a place in their history. It
/// goes on beside the game, and the player hears how it went.
pub const EDIT: Export<Do, ()> = Export::new(PLUGIN, "edit");

/// The clipboard and history of a player.
pub const SESSION: Export<PlayerId, EditSession> = Export::new(PLUGIN, "session");

/// Keep a player within a mask, such as the plots of a creative server. It lasts until the Instance falls asleep.
pub const FENCE: Export<Fence, ()> = Export::new(PLUGIN, "fence");
