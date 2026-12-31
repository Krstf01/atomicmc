//! Values all copies of a plugin share until the server stops: who waits for a game, which arena is free, what somebody
//! is about to confirm. Since 1.8.
//!
//! It works like [`storage`](crate::storage), with the same limits and the same place: a plugin of the Network has one
//! memory for the whole Network. Only that nothing of it ever reaches the disk, so it is the right place for what makes no
//! sense any more after a restart, and for what changes all the time. Keys are its own: `memory` and `storage` do not see
//! each other. It stays when the plugin is loaded anew or an Instance falls asleep.
//!
//! ```
//! # use atomic_sdk::prelude::*;
//! /// Gives back everybody once there are enough of them.
//! fn queue(player: &Player, enough: usize) -> Result<Option<Vec<Player>>> {
//!     memory::transaction(|tx| {
//!         let mut waiting: Vec<Player> = tx.get("queue")?.unwrap_or_default();
//!         waiting.retain(|p| p.id != player.id);
//!         waiting.push(player.clone());
//!         let full = waiting.len() >= enough;
//!         let group = if full { std::mem::take(&mut waiting) } else { Vec::new() };
//!         tx.set("queue", &waiting)?;
//!         Ok(full.then_some(group))
//!     })
//! }
//! ```

use crate::Result;
use crate::storage::{Store, Transaction};
use serde::Serialize;
use serde::de::DeserializeOwned;

const MEMORY: Store = Store { memory: true };

pub fn get<T: DeserializeOwned>(key: &str) -> Result<Option<T>> {
    MEMORY.get(key)
}

pub fn set<T: Serialize>(key: &str, value: &T) -> Result<()> {
    MEMORY.set(key, value)
}

pub fn remove(key: &str) -> Result<()> {
    MEMORY.remove(key)
}

/// All keys that begin with `prefix`, in order.
pub fn keys(prefix: &str) -> Result<Vec<String>> {
    MEMORY.keys(prefix)
}

/// All values whose key begins with `prefix`, in the order of the keys.
pub fn all<T: DeserializeOwned>(prefix: &str) -> Result<Vec<(String, T)>> {
    MEMORY.all(prefix)
}

/// Read and write several values as if nobody else was there, like [`storage::transaction`](crate::storage::transaction).
/// Such a transaction is only about the memory; one that is about both cannot be had.
pub fn transaction<R>(work: impl FnMut(&mut Transaction) -> Result<R>) -> Result<R> {
    MEMORY.transaction(work)
}
