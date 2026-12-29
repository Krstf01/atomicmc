//! Light after large edits, worked out for whole chunks beside the game, and chunks that go out again.

use super::pool;
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::block_sync::has_chunk;
use atomic_edit::{Bounds, Frozen};
use atomic_world::lighting::ChunkLight;
use bytes::Bytes;
use atomic_world::source::Heightmaps;
use atomic_world::{ChunkPos, Dimension};
use rayon::prelude::*;
use rustc_hash::FxHashSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Chunks that are lit together. Fewer come sooner.
const TOGETHER: usize = 256;

/// With a packet for players who have the chunk, if its light changed.
type Lit = Vec<(ChunkPos, Arc<ChunkLight>, Box<Heightmaps>, Option<Bytes>)>;

/// Of one dimension.
#[derive(Default)]
pub(super) struct Light {
    /// Chunks whose light is out of date.
    wanted: FxHashSet<ChunkPos>,
    under_way: Option<(Receiver<Lit>, FxHashSet<ChunkPos>)>,
    /// Chunks players get again, once their light is there.
    resend: FxHashSet<ChunkPos>,
}

impl Light {
    pub fn idle(&self) -> bool {
        self.wanted.is_empty() && self.under_way.is_none() && self.resend.is_empty()
    }

    /// The light of a chunk and those next to it changed.
    pub fn want(&mut self, c: ChunkPos) {
        self.wanted.extend((-1..=1).flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(c.x + x, c.z + z))));
    }

    pub fn send_again(&mut self, c: ChunkPos) {
        self.resend.insert(c);
    }
}

impl TenantRuntime {
    pub(super) fn tick_light(&self, g: &mut TenantInner) {
        let mut all = std::mem::take(&mut g.edits.light);
        all.retain(|dim, l| {
            let there = g.worlds.has(dim.world);
            if there {
                self.light_of(g, *dim, l);
            }
            there && !l.idle()
        });
        g.edits.light = all;
    }

    fn light_of(&self, g: &mut TenantInner, dim: Dimension, l: &mut Light) {
        if let Some((rx, chunks)) = l.under_way.take() {
            match rx.try_recv() {
                Ok(list) => self.install(g, dim, l, list),
                Err(TryRecvError::Empty) => l.under_way = Some((rx, chunks)),
                Err(TryRecvError::Disconnected) => {
                    let w = g.world_for_mut(dim);
                    w.watched = None;
                    chunks.into_iter().for_each(|c| w.unsettle(c));
                }
            }
        }
        let w = g.world_for_mut(dim);
        // The light of chunks nobody looks at is not kept.
        l.wanted.retain(|c| {
            let seen = w.pinned.contains_key(c);
            if !seen {
                w.unsettle(*c);
            }
            seen
        });
        let busy = l.under_way.as_ref().map(|u| &u.1);
        let ready: Vec<ChunkPos> = l.resend.iter().filter(|c| !l.wanted.contains(c) && !busy.is_some_and(|b| b.contains(c))).copied().collect();
        for c in &ready {
            l.resend.remove(c);
        }
        if !ready.is_empty() {
            for p in g.players.values_mut().filter(|p| p.dimension == dim) {
                for c in &ready {
                    if has_chunk(p, *c) {
                        p.chunk_sender.pending.push(*c);
                    }
                }
            }
        }
        if l.under_way.is_some() || l.wanted.is_empty() {
            return;
        }
        // Next to each other, so that neighbours are only looked at once.
        let mut chunks: Vec<ChunkPos> = l.wanted.iter().copied().collect();
        chunks.sort_unstable_by_key(|c| (c.x >> 3, c.z >> 3, c.x, c.z));
        chunks.truncate(TOGETHER);
        chunks.iter().for_each(|c| {
            l.wanted.remove(c);
        });
        let ends = |f: fn(&ChunkPos) -> i32| (chunks.iter().map(f).min().unwrap_or(0), chunks.iter().map(f).max().unwrap_or(0));
        let ((x0, x1), (z0, z1)) = (ends(|c| c.x), ends(|c| c.z));
        let around = Bounds { from: [(x0 - 1) * 16, 0, (z0 - 1) * 16], to: [(x1 + 1) * 16, 0, (z1 + 1) * 16] };
        let w = g.world_for_mut(dim);
        let world = Frozen::of(w, around);
        w.watched = Some(Vec::new());
        let set = chunks.iter().copied().collect();
        // These go out as a whole.
        let whole = l.resend.clone();
        let comp = self.compression();
        let (tx, rx) = channel();
        pool().spawn(move || {
            let one = |c: &ChunkPos| {
                let near: [_; 9] = std::array::from_fn(|i| world.sections(ChunkPos::new(c.x + i as i32 / 3 - 1, c.z + i as i32 % 3 - 1)));
                let light = ChunkLight::compute(dim.kind, &std::array::from_fn(|i| &near[i][..]), &[]);
                let packet = (!whole.contains(c) && *world.light_of(*c) != light).then(|| {
                    let all = u32::MAX >> (32 - (dim.kind.num_sections() as u32 + 2).min(32));
                    atomic_world::wire::encode_light_update(*c, &light, (all, all), comp)
                });
                (*c, Arc::new(light), Box::new(Heightmaps::compute(&near[4], dim.min_y())), packet)
            };
            let _ = tx.send(chunks.par_iter().map(one).collect());
        });
        l.under_way = Some((rx, set));
    }

    fn install(&self, g: &mut TenantInner, dim: Dimension, l: &Light, list: Lit) {
        let w = g.world_for_mut(dim);
        // What changed meanwhile is not in there.
        let late = w.watched.take().unwrap_or_default();
        let changed: FxHashSet<ChunkPos> = late.iter().map(|p| ChunkPos::from_block(p.x, p.z)).collect();
        for (c, light, tops, packet) in list {
            let w = g.world_for_mut(dim);
            if !w.pinned.contains_key(&c) {
                continue;
            }
            w.set_light(c, light, (!changed.contains(&c) && !l.wanted.contains(&c)).then_some(tops));
            let Some(packet) = packet.filter(|_| !l.resend.contains(&c)) else { continue };
            for p in g.players.values().filter(|p| p.dimension == dim && has_chunk(p, c)) {
                let _ = p.tx.try_send(packet.clone());
            }
        }
        g.world_for_mut(dim).unlit.extend(late);
    }
}
