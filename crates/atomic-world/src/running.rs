//! What is still going on in a dimension when it is saved: redstone and liquids that wait for their turn, blocks a piston
//! is moving, and what comparators have read.

use crate::overlay::TenantWorld;
use crate::vredstone::{Dir, LevelTicks, MovingPiston, VrState};
use crate::ChunkPos;
use atomic_protocol::types::BlockPos;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};

/// `SavedTick`: place, block or liquid, how many ticks are left, and the priority.
pub type Tick = (i32, i32, i32, u16, i64, i8);
/// A place with a number.
pub type At<T> = (i32, i32, i32, T);

/// Times are relative, as they stand still while nobody is there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Running {
    /// `block_ticks` in the order they run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Tick>,
    /// `fluid_ticks`
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fluids: Vec<Tick>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pistons: Vec<At<Moved>>,
    /// Ticks jukeboxes have played.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub songs: Vec<At<u32>>,
    /// `crafting_ticks_remaining` of crafters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crafters: Vec<At<u8>>,
    /// `OutputSignal` of comparators.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comparators: Vec<At<u8>>,
    /// What comparators read from containers and the like.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<At<u8>>,
}

/// `PistonMovingBlockEntity`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moved {
    pub state: u16,
    /// `Direction.get3DDataValue`
    pub facing: u8,
    pub extending: bool,
    pub source: bool,
    pub progress: f32,
}

fn block<T>(a: &At<T>) -> BlockPos {
    BlockPos::new(a.0, a.1, a.2)
}

fn at<T>(p: BlockPos, v: T) -> At<T> {
    (p.x, p.y, p.z, v)
}

impl Running {
    /// Whether nothing goes on by itself. Comparators only answer.
    pub fn is_still(&self) -> bool {
        self.blocks.is_empty() && self.fluids.is_empty() && self.pistons.is_empty() && self.songs.is_empty() && self.crafters.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.is_still() && self.comparators.is_empty() && self.signals.is_empty()
    }

    fn extend(&mut self, o: Running) {
        self.blocks.extend(o.blocks);
        self.fluids.extend(o.fluids);
        self.pistons.extend(o.pistons);
        self.songs.extend(o.songs);
        self.crafters.extend(o.crafters);
        self.comparators.extend(o.comparators);
        self.signals.extend(o.signals);
    }

    pub fn by_chunk(self) -> FxHashMap<ChunkPos, Running> {
        let mut out: FxHashMap<ChunkPos, Running> = FxHashMap::default();
        macro_rules! share {
            ($($field:ident)*) => {$(
                for v in self.$field {
                    out.entry(ChunkPos::from_block(v.0, v.2)).or_default().$field.push(v);
                }
            )*};
        }
        share!(blocks fluids pistons songs crafters comparators signals);
        out
    }
}

fn save_ticks(l: &LevelTicks, now: u64) -> Vec<Tick> {
    l.iter().map(|(p, what, due, priority)| (p.x, p.y, p.z, what, due as i64 - now as i64, priority)).collect()
}

impl TenantWorld {
    /// Everything to be saved, songs and crafters aside: those are not known here.
    pub fn running(&self, now: u64) -> Running {
        let mut out = Running::default();
        if let Some(v) = &self.vr {
            out.blocks = save_ticks(&v.ticks, now);
            out.fluids = save_ticks(&v.fluid_ticks, now);
            // Vanilla also saves how far it was a tick ago.
            let moved = |m: &MovingPiston| Moved { state: m.moved, facing: m.facing as u8, extending: m.extending, source: m.source, progress: m.progress_o };
            out.pistons = v.moving.iter().map(|(p, m)| at(*p, moved(m))).collect();
            out.comparators = v.comparator_out.iter().map(|(p, n)| at(*p, *n)).collect();
        }
        out.signals = self.container_signals.iter().map(|(p, n)| at(*p, *n)).collect();
        // The order in memory changes from time to time without a reason.
        out.comparators.sort_unstable();
        out.signals.sort_unstable();
        let mut held: Vec<_> = self.held.iter().collect();
        held.sort_unstable_by_key(|(c, _)| (c.x, c.z));
        held.into_iter().for_each(|(_, r)| out.extend(r.clone()));
        out
    }

    /// Whether anything waits for [`Self::go_on`].
    pub fn holds(&self) -> bool {
        !self.held.is_empty()
    }

    /// Whether there is anything that would stop if it was not saved.
    pub fn is_running(&self) -> bool {
        !self.held.is_empty() || self.scheduled_tick_count() > 0
    }

    /// Take over what was saved. Signals are there at once, the rest goes on when somebody is near.
    pub fn resume(&mut self, mut saved: Running) {
        self.container_signals.extend(saved.signals.drain(..).map(|a| (block(&a), a.3)));
        self.emitted.extend(saved.songs.iter().map(|a| (block(a), 15)));
        if !saved.comparators.is_empty() {
            let v = self.vr.get_or_insert_with(Default::default);
            v.comparator_out.extend(saved.comparators.drain(..).map(|a| (block(&a), a.3)));
        }
        for (c, r) in saved.by_chunk() {
            self.held.entry(c).or_default().extend(r);
        }
    }

    /// What came with a chunk from a file, as far as the blocks are still those.
    pub fn resume_from_file(&mut self, c: ChunkPos) {
        let Some(mut r) = self.base(c).running.as_deref().cloned() else { return };
        let is = |p: BlockPos, name: &str| atomic_data::block_def_for_state(self.get_block(p)).name == name;
        r.comparators.retain(|a| is(block(a), "comparator"));
        r.pistons.retain(|a| is(block(a), "moving_piston"));
        r.songs.retain(|a| is(block(a), "jukebox"));
        r.crafters.retain(|a| is(block(a), "crafter"));
        self.resume(r);
    }

    /// Go on with what is held in chunks where something ticks or that somebody sees. Chunks next to each other start in
    /// the same moment, or clocks across their border would get out of step. Returns what only the caller knows about.
    pub fn go_on(&mut self, now: u64) -> Vec<Running> {
        let sees = |c: &ChunkPos| self.pinned.contains_key(c) || self.ticking.iter().any(|(at, r)| (at.x - c.x).abs().max((at.z - c.z).abs()) <= *r);
        let mut near: FxHashSet<ChunkPos> = self.held.keys().filter(|c| sees(c)).copied().collect();
        let mut out = Vec::new();
        let mut starts: Vec<ChunkPos> = near.iter().copied().collect();
        starts.sort_unstable_by_key(|c| (c.x, c.z));
        for start in starts {
            if !near.remove(&start) {
                continue;
            }
            let mut group = vec![start];
            let mut i = 0;
            while let Some(&c) = group.get(i) {
                let around = (-1..=1).flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(c.x + x, c.z + z)));
                group.extend(around.filter(|n| near.remove(n)));
                i += 1;
            }
            // All of them are asked for, not only the first that is missing.
            let missing = group.iter().filter(|c| !self.awake((c.x * 16) as f64, (c.z * 16) as f64)).count();
            if missing > 0 {
                continue;
            }
            for c in group {
                let Some(r) = self.held.remove(&c) else { continue };
                let v: &mut VrState = self.vr.get_or_insert_with(Default::default);
                for (list, ticks) in [(&r.blocks, &mut v.ticks), (&r.fluids, &mut v.fluid_ticks)] {
                    for t in list {
                        ticks.schedule(BlockPos::new(t.0, t.1, t.2), t.3, now.saturating_add_signed(t.4), t.5);
                    }
                }
                for a in &r.pistons {
                    let (p, m) = (block(a), &a.3);
                    if v.moving.iter().any(|o| o.0 == p) {
                        continue;
                    }
                    let facing = Dir::ALL[m.facing as usize % 6];
                    let piston = MovingPiston { moved: m.state, facing, extending: m.extending, source: m.source, progress: m.progress, progress_o: m.progress, last_ticked: 0 };
                    v.moving.push((p, piston));
                }
                if !r.songs.is_empty() || !r.crafters.is_empty() {
                    out.push(r);
                }
            }
        }
        if self.held.is_empty() {
            self.held.shrink_to_fit();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::section::SectionInterner;
    use crate::vredstone::{schedule_tick, Cx};

    fn state(name: &str) -> u16 {
        atomic_data::default_state_by_name(name).unwrap()
    }

    #[test]
    fn redstone_goes_on_where_it_was() {
        let interner = SectionInterner::new();
        let mut w = TenantWorld::flat(1);
        let (a, b, far) = (BlockPos::new(15, -50, 3), BlockPos::new(16, -50, 3), BlockPos::new(4000, -50, 3));
        let block = atomic_data::state_to_block_id(state("repeater"));
        w.redstone_action(1000, &interner, |w, cx: &mut Cx| {
            schedule_tick(w, cx, b, block, 8, 0);
            schedule_tick(w, cx, a, block, 2, -1);
            schedule_tick(w, cx, far, block, 2, 0);
        });
        w.container_signals.insert(a, 7);
        let saved = w.running(1001);
        assert_eq!(saved.blocks, [(15, -50, 3, block, 1, -1), (4000, -50, 3, block, 1, 0), (16, -50, 3, block, 7, 0)]);
        let saved: Running = serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();

        let mut again = TenantWorld::flat(1);
        again.resume(saved.clone());
        assert!(again.is_running() && again.container_signal(a) == 7);
        again.go_on(50);
        assert_eq!(again.scheduled_tick_count(), 0, "nobody is near");
        again.ticking = vec![(ChunkPos::new(0, 0), 2)];
        again.go_on(50);
        let due: Vec<_> = again.vr.as_ref().unwrap().ticks.iter().map(|t| (t.0, t.2)).collect();
        assert_eq!(due, [(a, 51), (b, 57)]);
        // Saved once more, those far away have still to wait as long.
        let mut later = again.running(50);
        later.blocks.sort_unstable();
        let mut first = saved.blocks;
        first.sort_unstable();
        assert_eq!(later.blocks, first);
    }
}
