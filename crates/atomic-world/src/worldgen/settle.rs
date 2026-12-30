//! What happens to a generated chunk when it first ticks: `LevelChunk.postProcessGeneration` and
//! the block and fluid ticks scheduled by the generator (springs flow, leaves measure their
//! distance, fences connect). Vanilla does this in every loaded world; here it runs once, on a
//! scratch world with the real block engine, and becomes part of the shared base chunk.

use super::pipeline::Generator;
use crate::fluids::{self, Fluid};
use crate::overlay::{TenantWorld, WorldMutationEvents};
use crate::section::SectionInterner;
use crate::source::{BaseChunk, WorldSource};
use crate::view::BlockView;
use crate::vredstone::{self as eng, Cx};
use crate::{behavior, blocks, ChunkPos, DimensionKind};
use atomic_protocol::types::BlockPos;
use rustc_hash::FxHashSet;
use std::sync::Arc;

/// Game ticks to run at most. Flowing lava needs the longest (30 ticks per block).
const MAX_TICKS: u64 = 4000;

/// A decorated chunk with everything it still has to do.
pub struct Raw {
    pub base: Arc<BaseChunk>,
    pub post_process: Vec<BlockPos>,
    pub block_ticks: Vec<(BlockPos, u16, u32)>,
    pub fluid_ticks: Vec<(BlockPos, u16)>,
    /// Vines that hang in the air as in vanilla. `None` if all such vines are.
    pub loose_vines: Option<Vec<BlockPos>>,
}

/// Changes caused by the pending updates of the chunk in the middle of `near` (3x3, x major).
pub fn settle(g: &Generator, cx: i32, cz: i32, near: &[Arc<Raw>]) -> Vec<(BlockPos, u16)> {
    let mut changes = first_ticks(g, cx, cz, near);
    let vines = lost_vines(&Near { dim: g.noise.dim, cx, cz, near });
    // Water may have come to where a vine was.
    let vines: Vec<_> = vines.into_iter().filter(|p| changes.iter().all(|c| c.0 != *p)).collect();
    changes.extend(vines.into_iter().map(|p| (p, blocks::AIR)));
    changes
}

/// The blocks of 3x3 chunks.
struct Near<'a> {
    dim: DimensionKind,
    cx: i32,
    cz: i32,
    near: &'a [Arc<Raw>],
}

impl BlockView for Near<'_> {
    fn get_block(&self, p: BlockPos) -> u16 {
        let (x, z, y) = ((p.x >> 4) - self.cx + 1, (p.z >> 4) - self.cz + 1, p.y - self.dim.min_y());
        if !(0..3).contains(&x) || !(0..3).contains(&z) || y < 0 {
            return blocks::AIR;
        }
        self.near[(x * 3 + z) as usize].base.get((p.x & 15) as usize, y as usize, (p.z & 15) as usize)
    }

    fn dimension(&self) -> DimensionKind {
        self.dim
    }

    fn raw_brightness(&self, _: BlockPos) -> u8 {
        15
    }
}

/// Vines in the middle chunk that hang on what is not there. Far from the origin a chunk sees its
/// neighbours without what their own neighbours did to them, so a tree it hung vines on, or the
/// tree they belong to, may have ended up different.
fn lost_vines(w: &Near) -> Vec<BlockPos> {
    let Raw { base, loose_vines: Some(loose), .. } = &*w.near[4] else { return Vec::new() };
    let is_vine = |st: u16| atomic_data::is_instance(st, atomic_data::BlockClass::VineBlock);
    let mut lost = FxHashSet::default();
    // From the top down, as vines hold those below them.
    for (i, s) in base.sections.iter().enumerate().rev().filter(|(_, s)| s.any_state(is_vine)) {
        let dense = s.to_dense();
        for k in (0..dense.len()).rev().filter(|k| is_vine(dense[*k])) {
            let p = BlockPos::new(w.cx * 16 + (k & 15) as i32, w.dim.min_y() + (i << 4 | k >> 8) as i32, w.cz * 16 + (k >> 4 & 15) as i32);
            let above = BlockPos::new(p.x, p.y + 1, p.z);
            let held = if lost.contains(&above) { behavior::vine_is_held_beside(w, p, dense[k]) } else { behavior::vine_is_held(w, p, dense[k]) };
            if !held && !loose.contains(&p) {
                lost.insert(p);
            }
        }
    }
    lost.into_iter().collect()
}

/// `postProcessGeneration` and the scheduled ticks of the middle chunk.
fn first_ticks(g: &Generator, cx: i32, cz: i32, near: &[Arc<Raw>]) -> Vec<(BlockPos, u16)> {
    let p = &near[4];
    if p.post_process.is_empty() && p.block_ticks.is_empty() && p.fluid_ticks.is_empty() {
        return Vec::new();
    }
    let interner = SectionInterner::global();
    let mut w = TenantWorld::with_source(WorldSource::solid(g.noise.dim));
    for (i, r) in near.iter().enumerate() {
        w.pinned.insert(ChunkPos::new(cx + i as i32 / 3 - 1, cz + i as i32 % 3 - 1), r.base.clone());
    }
    let mut out = WorldMutationEvents::default();
    {
        let mut c = Cx::new(interner, 0, &mut out);
        // Sections bottom up, positions in the order they were marked.
        let mut marks = p.post_process.clone();
        marks.sort_by_key(|q| q.y >> 4);
        for q in marks {
            let st = w.get_block(q);
            let f = Fluid::of(st);
            if !f.is_empty() {
                fluids::tick_fluid(&mut w, &mut c, q, f.type_id());
            }
            if !atomic_data::is_instance(st, atomic_data::BlockClass::LiquidBlock) {
                let ns = eng::update_from_neighbour_shapes(&mut w, &mut c, q, st);
                if ns != st {
                    eng::set_block(&mut w, &mut c, q, ns, 276, eng::UPDATE_LIMIT);
                }
            }
        }
        for (q, b, delay) in &p.block_ticks {
            eng::schedule_tick(&mut w, &c, *q, *b, *delay as u64, 0);
        }
        for (q, _) in &p.fluid_ticks {
            let f = Fluid::of(w.get_block(*q));
            if !f.is_empty() {
                eng::schedule_fluid_tick(&mut w, &c, *q, f.type_id(), 0);
            }
        }
    }
    land(&mut w, &mut out, 0);
    let mut now = 0;
    while let Some(v) = &w.vr {
        let next = [v.ticks.next_due(), v.fluid_ticks.next_due()].into_iter().flatten().min();
        let Some(next) = next else { break };
        now = next.max(now + 1);
        if now > MAX_TICKS {
            break;
        }
        let mut e = w.process_scheduled_ticks_full(now, interner);
        land(&mut w, &mut e, now);
    }
    let mut seen = FxHashSet::default();
    w.take_dirty_deltas()
        .into_iter()
        .filter(|(q, _)| ((q.x >> 4) - cx).abs() <= 1 && ((q.z >> 4) - cz).abs() <= 1 && seen.insert(*q))
        .map(|(q, _)| (q, w.get_block(q)))
        .collect()
}

/// Falling blocks drop straight onto what is below them.
fn land(w: &mut TenantWorld, e: &mut WorldMutationEvents, now: u64) {
    while !e.falling_blocks.is_empty() {
        for (p, st) in std::mem::take(&mut e.falling_blocks) {
            let mut q = p;
            while q.y > w.dimension.min_y() && behavior::is_free(w.get_block(BlockPos::new(q.x, q.y - 1, q.z))) {
                q.y -= 1;
            }
            if behavior::is_free(w.get_block(q)) {
                let mut c = Cx::new(SectionInterner::global(), now, e);
                eng::set_block(w, &mut c, q, st, eng::UPDATE_ALL, eng::UPDATE_LIMIT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A jungle far from the origin, where a chunk and its neighbour disagree about trees.
    #[test]
    fn vines_hang_on_something() {
        let g = Generator::new(DimensionKind::Overworld, -6672208831541265207);
        let vine = |x: i32, y: i32, z: i32| {
            let of = |c: Arc<BaseChunk>| c.get((x & 15) as usize, (y + 64) as usize, (z & 15) as usize);
            let is_vine = |st| atomic_data::is_instance(st, atomic_data::BlockClass::VineBlock);
            (is_vine(of(g.raw(x >> 4, z >> 4).base.clone())), is_vine(of(g.finished(x >> 4, z >> 4))))
        };
        // The log to the east belongs to the next chunk, which has no tree there.
        assert_eq!(vine(-225, 90, -3393), (true, false));
        // A tree grew over the top of this one, which leaves the rest in the air in vanilla, too.
        assert_eq!(vine(-191, 72, -3318), (true, true));
    }
}
