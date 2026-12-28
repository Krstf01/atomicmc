//! Values that last. Each plugin has a storage of its own at the place it is installed: a plugin of the Network has
//! one for the whole Network, which all of its copies share, and a plugin of an Instance has one for this Instance.
//!
//! Values are anything `serde` can write. Use [`transaction`] to change a value that depends on what was there
//! before, because a copy in another Instance may write at the same moment.
//!
//! What is written is there for everybody at once. It reaches the disk a moment later, away from the game.

use crate::rt::ask;
use crate::{ErrorCode, Result};
use atomic_plugin_api::{Request, Stored};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::BTreeMap;

/// How often a transaction starts over before it gives up.
const ATTEMPTS: usize = 32;

fn stored(key: &str) -> Result<Stored> {
    let mut all: Vec<Stored> = ask(&Request::StorageGet { keys: vec![key.into()] })?;
    Ok(all.pop().unwrap_or_default())
}

pub fn get<T: DeserializeOwned>(key: &str) -> Result<Option<T>> {
    Ok(stored(key)?.value.map(serde_json::from_value).transpose()?)
}

pub fn set<T: Serialize>(key: &str, value: &T) -> Result<()> {
    commit(Vec::new(), vec![(key.into(), Some(serde_json::to_value(value)?))])
}

pub fn remove(key: &str) -> Result<()> {
    commit(Vec::new(), vec![(key.into(), None)])
}

fn commit(expect: Vec<(String, u64)>, write: Vec<(String, Option<Value>)>) -> Result<()> {
    ask(&Request::StorageCommit { expect, write })
}

/// All keys that begin with `prefix`, in order.
pub fn keys(prefix: &str) -> Result<Vec<String>> {
    let mut all: Vec<String> = Vec::new();
    loop {
        let limit = 1000;
        let page: Vec<String> =
            ask(&Request::StorageList { prefix: prefix.into(), after: all.last().cloned(), limit })?;
        let last = page.len() < limit as usize;
        all.extend(page);
        if last {
            return Ok(all);
        }
    }
}

/// All values whose key begins with `prefix`, in the order of the keys.
pub fn all<T: DeserializeOwned>(prefix: &str) -> Result<Vec<(String, T)>> {
    let keys = keys(prefix)?;
    let mut out = Vec::with_capacity(keys.len());
    for page in keys.chunks(1000) {
        let values: Vec<Stored> = ask(&Request::StorageGet { keys: page.to_vec() })?;
        for (key, stored) in page.iter().zip(values) {
            if let Some(value) = stored.value {
                out.push((key.clone(), serde_json::from_value(value)?));
            }
        }
    }
    Ok(out)
}

/// Read and write several values as if nobody else was there. When somebody else changes one of the values that were
/// read, nothing is written and the closure runs again, so it should do nothing but calculate. An error from
/// the closure writes nothing either.
///
/// ```
/// # use atomic_sdk::prelude::*;
/// fn pay(from: PlayerId, to: PlayerId, amount: u64) -> Result<()> {
///     storage::transaction(|tx| {
///         let theirs: u64 = tx.get(&format!("balance/{from}"))?.unwrap_or(0);
///         let Some(left) = theirs.checked_sub(amount) else { return atomic_sdk::fail("You are too poor") };
///         tx.set(&format!("balance/{from}"), &left)?;
///         let others: u64 = tx.get(&format!("balance/{to}"))?.unwrap_or(0);
///         tx.set(&format!("balance/{to}"), &(others + amount))
///     })
/// }
/// ```
pub fn transaction<R>(mut work: impl FnMut(&mut Transaction) -> Result<R>) -> Result<R> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut tx = Transaction::default();
        let result = work(&mut tx)?;
        if tx.writes.is_empty() {
            return Ok(result);
        }
        match commit(tx.read.into_iter().map(|(k, s)| (k, s.version)).collect(), tx.writes.into_iter().collect()) {
            Ok(()) => return Ok(result),
            Err(e) if e.code == ErrorCode::Conflict && attempt < ATTEMPTS => {}
            Err(e) => return Err(e),
        }
    }
}

/// See [`transaction`].
#[derive(Default)]
pub struct Transaction {
    read: BTreeMap<String, Stored>,
    writes: BTreeMap<String, Option<Value>>,
}

impl Transaction {
    /// Sees what this transaction wrote before.
    pub fn get<T: DeserializeOwned>(&mut self, key: &str) -> Result<Option<T>> {
        let value = match self.writes.get(key) {
            Some(written) => written.clone(),
            None => {
                if !self.read.contains_key(key) {
                    self.read.insert(key.into(), stored(key)?);
                }
                self.read[key].value.clone()
            }
        };
        Ok(value.map(serde_json::from_value).transpose()?)
    }

    pub fn set<T: Serialize>(&mut self, key: &str, value: &T) -> Result<()> {
        self.writes.insert(key.into(), Some(serde_json::to_value(value)?));
        Ok(())
    }

    pub fn remove(&mut self, key: &str) {
        self.writes.insert(key.into(), None);
    }
}
