//! Large edits: millions of blocks at once, with patterns, masks, a clipboard and undo. Since 1.3.
//!
//! The server works an edit out beside the game and only puts the result in place during a tick, so players do not
//! notice anything but the blocks. Edits belong to a [`Session`], which has a clipboard and a history. Those of one
//! session come one after the other, so there is no need to wait for one before the next.
//!
//! ```
//! # use atomic_sdk::prelude::*;
//! use atomic_sdk::edit::{Action, Region, Session};
//!
//! # fn f(player: Player, space: Space, from: BlockPos, to: BlockPos) {
//! spawn(async move {
//!     let session = Session::of(&player);
//!     let done = session.edit(space, Action::set("50%stone,50%andesite")).region(Region::cuboid(from, to)).mask("!air").await;
//!     match done {
//!         Ok(done) => player.tell(format!("{} blocks changed", done.changed)),
//!         Err(e) => player.tell(e.message),
//!     }
//! });
//! # }
//! ```

use crate::rt::ask;
use crate::{Operation, Player, Result, Space};
use atomic_plugin_api::Request;
pub use atomic_plugin_api::{Action, Coordinates, Edit, EditSession, Edited, Region};
use std::future::{Future, IntoFuture};
use std::pin::Pin;

/// A clipboard and a history with a name. The server keeps them until the Instance falls asleep. Every plugin has its
/// own sessions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Session(String);

impl Session {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    /// The one of a player.
    pub fn of(player: &Player) -> Self {
        Self(player.id.to_string())
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// Describe an edit. It begins with [`Task::start`] or `.await`.
    pub fn edit(&self, space: Space, action: Action) -> Task {
        Task(Edit {
            world: space.world,
            dimension: space.dimension,
            session: self.0.clone(),
            region: None,
            action,
            mask: None,
            limit: None,
            history: true,
            seed: None,
        })
    }

    /// What the session has at the moment.
    pub fn state(&self) -> Result<EditSession> {
        ask(&Request::EditSession { session: self.0.clone() })
    }

    /// Take the last edits back, wherever they were.
    pub fn undo(&self, times: u32) -> Operation<Edited> {
        self.edit(Space::default(), Action::Undo { times }).start()
    }

    /// Do what was undone again.
    pub fn redo(&self, times: u32) -> Operation<Edited> {
        self.edit(Space::default(), Action::Redo { times }).start()
    }
}

/// An edit that is being described.
#[must_use = "an edit only begins with `.start()` or `.await`"]
#[derive(Clone, Debug)]
pub struct Task(pub Edit);

impl Task {
    /// Where. Without it, only actions work that bring their own place.
    pub fn region(mut self, region: Region) -> Self {
        self.0.region = Some(region);
        self
    }

    /// Only change blocks that fit, such as `stone,dirt` or `!air`.
    pub fn mask(mut self, mask: impl Into<String>) -> Self {
        self.0.mask = Some(mask.into());
        self
    }

    /// Fail and change nothing if there would be more changes than this.
    pub fn limit(mut self, blocks: u64) -> Self {
        self.0.limit = Some(blocks);
        self
    }

    /// Do not remember how it was. It saves memory, but cannot be undone.
    pub fn forget(mut self) -> Self {
        self.0.history = false;
        self
    }

    /// Random patterns, trees and the like come out the same with the same number.
    pub fn seed(mut self, seed: u64) -> Self {
        self.0.seed = Some(seed);
        self
    }

    pub fn start(self) -> Operation<Edited> {
        Operation::start(&Request::Edit { edit: Box::new(self.0) })
    }
}

impl IntoFuture for Task {
    type Output = Result<Edited>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<Edited>>>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.start())
    }
}

/// Whether a pattern can be read. The error says what is wrong with it.
pub fn check_pattern(pattern: &str) -> Result<()> {
    ask(&Request::CheckEdit { pattern: Some(pattern.into()), mask: None })
}

/// Whether a mask can be read.
pub fn check_mask(mask: &str) -> Result<()> {
    ask(&Request::CheckEdit { pattern: None, mask: Some(mask.into()) })
}
