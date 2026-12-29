//! Blocks that are changed one by one, for everything that has no regular shape.

use crate::frozen::{Frozen, Reader, View};
use crate::kernel::{Work, edit};
use crate::mask::Mask;
use crate::noise::Rng;
use crate::pattern::{Nbt, Pattern};
use crate::{Bounds, SIDES, at};
use atomic_protocol::types::BlockPos;
use atomic_world::section::ChunkSection;
use atomic_world::view::{BlockView, ShapeLevel};
use atomic_world::worldgen::level::{HeightmapKind, Rand, WorldGenLevel};
use atomic_world::worldgen::random::{LegacyRandom, RandomSource};
use atomic_world::{ChunkPos, DimensionKind, blocks};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::Cell;
use std::sync::Arc;

pub struct Canvas<'a> {
    r: Reader<'a>,
    mask: &'a Mask,
    /// By `[x >> 4, y >> 4, z >> 4]`.
    index: FxHashMap<[i32; 3], usize>,
    buffers: Vec<(Arc<ChunkSection>, Box<[u16; 4096]>)>,
    last: Cell<Option<([i32; 3], usize)>>,
    pub nbt: Vec<([i32; 3], Nbt)>,
    pub entities: Vec<([f64; 3], Nbt)>,
    pub rng: Rng,
    random: LegacyRandom,
    /// Nothing outside changes.
    pub inside: Bounds,
}

fn index([x, y, z]: [i32; 3]) -> usize {
    ((y & 15) << 8 | (z & 15) << 4 | x & 15) as usize
}

impl<'a> Canvas<'a> {
    pub fn new(w: &'a Frozen, mask: &'a Mask, seed: u64) -> Self {
        Self {
            r: Reader::new(w),
            mask,
            index: FxHashMap::default(),
            buffers: Vec::new(),
            last: Cell::new(None),
            nbt: Vec::new(),
            entities: Vec::new(),
            rng: Rng::new(seed),
            random: LegacyRandom::new(seed as i64),
            inside: w.world(),
        }
    }

    pub fn world(&self) -> &'a Frozen {
        self.r.world
    }

    fn buffer(&self, s: [i32; 3]) -> Option<usize> {
        if let Some((at, i)) = self.last.get() {
            if at == s {
                return Some(i);
            }
        }
        let i = *self.index.get(&s)?;
        self.last.set(Some((s, i)));
        Some(i)
    }

    /// If the section of `p` holds only one kind of block, which one.
    pub fn uniform(&self, p: [i32; 3]) -> Option<u16> {
        if !self.index.is_empty() && self.buffer(p.map(|v| v >> 4)).is_some() {
            return None;
        }
        self.r.uniform(p)
    }

    /// How it was before.
    pub fn old(&self, p: [i32; 3]) -> u16 {
        self.r.get(p)
    }

    pub fn set(&mut self, p: [i32; 3], st: u16) -> bool {
        if !self.inside.has(p) {
            return false;
        }
        // Mostly the block next to the last one, without a mask.
        if self.mask.is_all() {
            if let Some((s, i)) = self.last.get().filter(|l| l.0 == p.map(|v| v >> 4)) {
                debug_assert_eq!(self.index.get(&s), Some(&i));
                return std::mem::replace(&mut self.buffers[i].1[index(p)], st) != st;
            }
        }
        let now = self.get(p);
        if now == st || !(self.mask.is_all() || self.mask.test(self, p)) {
            return false;
        }
        let s = p.map(|v| v >> 4);
        let i = self.buffer(s).unwrap_or_else(|| {
            let old = self.r.section(ChunkPos::new(s[0], s[2]), (s[1] - (self.r.min_y() >> 4)) as usize);
            let dense = Box::new(old.to_dense());
            self.buffers.push((old, dense));
            self.index.insert(s, self.buffers.len() - 1);
            self.last.set(Some((s, self.buffers.len() - 1)));
            self.buffers.len() - 1
        });
        self.buffers[i].1[index(p)] = st;
        true
    }

    pub fn put(&mut self, p: [i32; 3], pattern: &Pattern) -> bool {
        let old = self.get(p);
        let mut rng = self.rng.clone();
        let st = pattern.get(self, p, old, &mut rng);
        self.rng = rng;
        let done = self.set(p, st);
        if done && pattern.has_nbt() {
            if let Some(n) = pattern.nbt(p, st) {
                self.nbt.push((p, n));
            }
        }
        done
    }

    pub fn air(&self, p: [i32; 3]) -> bool {
        blocks::is_air(self.get(p))
    }

    /// Blocks connected to this one that fit, no further than `radius`.
    pub fn connected(
        &self,
        from: [i32; 3],
        radius: f64,
        most: usize,
        sides: &[[i32; 3]],
        fits: impl Fn(&Self, [i32; 3]) -> bool,
    ) -> crate::Result<Vec<[i32; 3]>> {
        let mut seen = FxHashSet::default();
        let mut out = Vec::new();
        if !fits(self, from) {
            return Ok(out);
        }
        seen.insert(from);
        out.push(from);
        let mut i = 0;
        while let Some(p) = out.get(i).copied() {
            i += 1;
            for d in sides {
                let q = crate::add(p, *d);
                let far: f64 = (0..3).map(|i| f64::from(q[i] - from[i]).powi(2)).sum();
                if far <= (radius + 0.5).powi(2) && self.inside.has(q) && !seen.contains(&q) && fits(self, q) {
                    seen.insert(q);
                    out.push(q);
                    if out.len() > most {
                        return Err(format!("More than {most} blocks are connected"));
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn exposed(&self, p: [i32; 3]) -> bool {
        SIDES.iter().any(|d| self.air(crate::add(p, *d)))
    }

    pub fn finish(self) -> Work {
        let min = self.r.min_y() >> 4;
        let sections = self
            .index
            .iter()
            .filter_map(|(s, i)| {
                let (old, dense) = &self.buffers[*i];
                let new = Arc::new(ChunkSection::from_dense(dense, old.biomes.clone()));
                edit(ChunkPos::new(s[0], s[2]), (s[1] - min) as usize, old.clone(), new)
            })
            .collect();
        Work { sections, nbt: self.nbt }
    }
}

impl View for Canvas<'_> {
    #[inline]
    fn get(&self, p: [i32; 3]) -> u16 {
        if !self.index.is_empty() {
            if let Some(i) = self.buffer(p.map(|v| v >> 4)) {
                return self.buffers[i].1[index(p)];
            }
        }
        self.r.get(p)
    }

    fn biome(&self, p: [i32; 3]) -> u8 {
        self.r.biome(p)
    }

    fn light(&self, p: [i32; 3]) -> (u8, u8) {
        self.r.light(p)
    }

    fn min_y(&self) -> i32 {
        self.r.min_y()
    }

    fn max_y(&self) -> i32 {
        self.r.max_y()
    }
}

/// A compound without its braces.
fn inside(snbt: &str) -> &str {
    let s = snbt.trim();
    s.strip_prefix('{').and_then(|s| s.strip_suffix('}')).unwrap_or(s).trim()
}

fn of(p: BlockPos) -> [i32; 3] {
    [p.x, p.y, p.z]
}

/// Trees and other features of the generator grow on a canvas like anywhere else.
impl BlockView for Canvas<'_> {
    fn get_block(&self, p: BlockPos) -> u16 {
        self.get(of(p))
    }

    fn dimension(&self) -> DimensionKind {
        self.r.world.dim
    }

    fn raw_brightness(&self, p: BlockPos) -> u8 {
        let l = self.light(of(p));
        l.0.max(l.1)
    }
}

impl ShapeLevel for Canvas<'_> {
    fn schedule(&mut self, _: BlockPos, _: u16, _: u64, _: i8) {}

    fn schedule_fluid(&mut self, _: BlockPos, _: u16, _: u64) {}

    fn has_scheduled(&self, _: BlockPos, _: u16) -> bool {
        false
    }

    fn random_int(&mut self, bound: i32) -> i32 {
        self.random.next_int(bound)
    }

    fn repeater_locked(&self, _: BlockPos, _: u16) -> bool {
        false
    }
}

impl WorldGenLevel for Canvas<'_> {
    fn seed(&self) -> i64 {
        self.r.world.source.seed as i64
    }

    fn min_y(&self) -> i32 {
        self.r.min_y()
    }

    fn max_y(&self) -> i32 {
        self.r.max_y()
    }

    fn sea_level(&self) -> i32 {
        self.r.world.source.generator().map_or(-63, |g| g.noise.sea_level)
    }

    fn can_write(&self, _: BlockPos) -> bool {
        true
    }

    fn set_block(&mut self, p: BlockPos, st: u16, _: u32) -> bool {
        self.nbt.retain(|n| n.0 != of(p));
        self.set(of(p), st)
    }

    fn height(&self, kind: HeightmapKind, x: i32, z: i32) -> i32 {
        let top = (self.r.min_y()..=self.r.max_y())
            .rev()
            .find(|y| atomic_world::worldgen::proto::is_opaque(kind as usize, self.get([x, *y, z])));
        top.map_or(self.r.min_y(), |y| y + 1)
    }

    fn biome(&mut self, p: BlockPos) -> u8 {
        View::biome(self, of(p))
    }

    fn mark_post_process(&mut self, _: BlockPos) {}

    fn set_block_entity(&mut self, p: BlockPos, id: &str, snbt: String) {
        let inner = inside(&snbt);
        let id = if id.contains(':') { id.to_string() } else { format!("minecraft:{id}") };
        self.nbt.push((of(p), format!("{{id:\"{id}\"{}{inner}}}", if inner.is_empty() { "" } else { "," }).into()));
    }

    fn add_entity(&mut self, id: &str, pos: [f64; 3], snbt: String) {
        let inner = inside(&snbt);
        let id = if id.contains(':') { id.to_string() } else { format!("minecraft:{id}") };
        self.entities.push((pos, format!("{{id:\"{id}\"{}{inner}}}", if inner.is_empty() { "" } else { "," }).into()));
    }

    fn level_random(&mut self) -> Rand<'_> {
        &mut self.random
    }

    fn destroy_block(&mut self, p: BlockPos, _: bool) {
        self.set(of(p), blocks::AIR);
    }
}

/// Let a feature of the generator grow on this block.
pub fn feature(c: &mut Canvas, name: &'static str, p: [i32; 3], seed: u64) -> bool {
    use atomic_world::worldgen::feature::Registry;
    let f = Registry::of(c.r.world.dim).configured(name);
    let mut r = LegacyRandom::new(seed as i64);
    f.place(c, &mut r, at(p))
}
