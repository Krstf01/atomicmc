//! Writes the survival state of worlds away from the tick.
//!
//! A world hands over a snapshot while it is locked, so snapshots arrive in the order they were
//! taken. Only the newest one of a world waits; whoever needs the file calls [`Saver::settle`].

use crate::survival_persist::{save_survival_state, SurvivalSnapshot};
use parking_lot::{Condvar, Mutex};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

pub struct SaveJob {
    pub data_dir: PathBuf,
    pub host: String,
    pub snapshot: SurvivalSnapshot,
}

impl SaveJob {
    fn write(self) {
        let host = self.host.clone();
        let write = AssertUnwindSafe(|| save_survival_state(&self.data_dir, &self.host, &self.snapshot.into_save()));
        match catch_unwind(write) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::error!("Could not save {host}: {error}"),
            Err(_) => tracing::error!("Could not save {host}: the snapshot is broken"),
        }
    }
}

#[derive(Default)]
struct Queue {
    waiting: FxHashMap<u64, SaveJob>,
    /// May name worlds that no longer wait.
    order: VecDeque<u64>,
    writing: FxHashSet<u64>,
    closed: bool,
}

#[derive(Default)]
pub struct Saver {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Saver {
    pub fn submit(&self, tenant: u64, job: SaveJob) {
        let mut q = self.queue.lock();
        let replaced = q.waiting.insert(tenant, job);
        if replaced.is_none() {
            q.order.push_back(tenant);
        }
        drop(q);
        self.changed.notify_all();
        // Freeing a big snapshot takes a while as well.
        drop(replaced);
    }

    /// Returns once everything submitted for this world is in its file.
    pub fn settle(&self, tenant: u64) {
        let mut q = self.queue.lock();
        while q.writing.contains(&tenant) {
            self.changed.wait(&mut q);
        }
        let Some(job) = q.waiting.remove(&tenant) else { return };
        q.writing.insert(tenant);
        drop(q);
        job.write();
        self.queue.lock().writing.remove(&tenant);
        self.changed.notify_all();
    }

    /// Returns once everything submitted so far is in its file.
    pub fn settle_all(&self) {
        let tenants: Vec<u64> = {
            let q = self.queue.lock();
            q.waiting.keys().chain(&q.writing).copied().collect()
        };
        tenants.into_iter().for_each(|t| self.settle(t));
    }

    fn run(&self) {
        loop {
            let mut q = self.queue.lock();
            let next = loop {
                match q.order.pop_front() {
                    Some(tenant) => break tenant,
                    None if q.closed => return,
                    None => self.changed.wait(&mut q),
                }
            };
            drop(q);
            self.settle(next);
        }
    }
}

/// The thread behind a [`Saver`]. Dropping it writes what still waits.
pub struct SaveThread(Arc<Saver>, Option<JoinHandle<()>>);

impl SaveThread {
    pub fn start() -> std::io::Result<Self> {
        let saver = Arc::new(Saver::default());
        let worker = Arc::clone(&saver);
        let thread = std::thread::Builder::new().name("atomic-save".into()).spawn(move || worker.run())?;
        Ok(Self(saver, Some(thread)))
    }
}

impl std::ops::Deref for SaveThread {
    type Target = Arc<Saver>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for SaveThread {
    fn drop(&mut self) {
        self.0.queue.lock().closed = true;
        self.0.changed.notify_all();
        let _ = self.1.take().map(JoinHandle::join);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival_persist::load_survival_state;

    #[test]
    fn the_newest_snapshot_is_the_one_in_the_file() {
        let dir = std::env::temp_dir().join(format!("atomic-saver-{}", uuid::Uuid::new_v4()));
        let thread = SaveThread::start().unwrap();
        for round in 0..200 {
            for tenant in 0..4u64 {
                let mut snapshot = SurvivalSnapshot::default();
                snapshot.rest.end_deltas = vec![(round, tenant as i32, 0, 1)];
                thread.submit(tenant, SaveJob { data_dir: dir.clone(), host: format!("w{tenant}"), snapshot });
            }
            let tenant = round as u64 % 4;
            thread.settle(tenant);
            assert_eq!(load_survival_state(&dir, &format!("w{tenant}")).unwrap().end_deltas[0].0, round);
        }
        drop(thread);
        for tenant in 0..4 {
            assert_eq!(load_survival_state(&dir, &format!("w{tenant}")).unwrap().end_deltas[0].0, 199);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
