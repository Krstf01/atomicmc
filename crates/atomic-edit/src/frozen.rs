//! The world as it was when an edit began.

use crate::Bounds;
use atomic_world::bulk::SectionEdit;
use atomic_world::overlay::{ChunkOverlaySnapshot, TenantWorld, snapshot_sections};
use atomic_world::section::{ChunkSection, SectionBiomes, SectionStorage};
use atomic_world::source::{BaseChunk, WorldSource};
use atomic_world::{ChunkPos, DimensionKind, blocks};
use dashmap::DashMap;
use rustc_hash::{FxBuildHasher, FxHashMap};
use std::cell::RefCell;
use std::sync::Arc;

pub type Sections = Arc<[Arc<ChunkSection>]>;

/// Blocks can be read from it.
pub trait View {
    fn get(&self, p: [i32; 3]) -> u16;
    fn biome(&self, p: [i32; 3]) -> u8;
    /// Sky and block light before the edit.
    fn light(&self, p: [i32; 3]) -> (u8, u8);
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
}

pub struct Frozen {
    pub dim: DimensionKind,
    pub source: Arc<WorldSource>,
    /// Data of block entities where the edit may need it, as SNBT.
    pub nbt: FxHashMap<[i32; 3], Arc<str>>,
    /// Entities of the region, by place.
    pub entities: Vec<([f64; 3], Arc<str>)>,
    changes: Arc<FxHashMap<ChunkPos, ChunkOverlaySnapshot>>,
    painted: Arc<FxHashMap<(ChunkPos, u8), SectionBiomes>>,
    lit: Arc<FxHashMap<ChunkPos, Arc<atomic_world::lighting::ChunkLight>>>,
    cache: DashMap<ChunkPos, Sections, FxBuildHasher>,
}

impl Frozen {
    /// Look at the chunks of `b`. Reads outside of it see the generated terrain.
    pub fn of(w: &TenantWorld, b: Bounds) -> Self {
        let (from, to) = b.chunks();
        let inside = |c: &ChunkPos| (from.x..=to.x).contains(&c.x) && (from.z..=to.z).contains(&c.z);
        Self {
            dim: w.dimension.kind,
            source: w.source.clone(),
            nbt: FxHashMap::default(),
            entities: Vec::new(),
            changes: w.freeze(from, to).into(),
            painted: w
                .painted
                .iter()
                .filter(|(k, _)| inside(&k.0))
                .map(|(k, v)| (*k, v.clone()))
                .collect::<FxHashMap<_, _>>()
                .into(),
            lit: w
                .lit
                .iter()
                .filter(|(k, _)| inside(k))
                .map(|(k, v)| (*k, v.clone()))
                .collect::<FxHashMap<_, _>>()
                .into(),
            cache: DashMap::default(),
        }
    }

    pub fn count(&self) -> usize {
        self.dim.num_sections()
    }

    pub fn base(&self, c: ChunkPos) -> Arc<BaseChunk> {
        self.source.chunk(c)
    }

    /// Generate what is missing, on all threads.
    pub fn prepare(&self, list: &[ChunkPos]) {
        if list.iter().any(|c| self.source.cached(*c).is_none()) {
            generate(&self.source, list);
        }
    }

    pub fn sections(&self, c: ChunkPos) -> Sections {
        if let Some(s) = self.cache.get(&c) {
            return s.clone();
        }
        let snap = self.changes.get(&c).unwrap_or(&ChunkOverlaySnapshot::Unmodified);
        let s: Sections = snapshot_sections(&self.source, c, snap).into();
        self.cache.insert(c, s.clone());
        s
    }

    /// The light of a chunk when this was made.
    pub fn light_of(&self, c: ChunkPos) -> Arc<atomic_world::lighting::ChunkLight> {
        self.lit.get(&c).cloned().unwrap_or_else(|| self.base(c).light.clone())
    }

    /// The same world after some edits.
    pub fn after(&self, edits: &[SectionEdit]) -> Self {
        let out = Self {
            dim: self.dim,
            source: self.source.clone(),
            nbt: FxHashMap::default(),
            entities: Vec::new(),
            changes: self.changes.clone(),
            painted: self.painted.clone(),
            lit: self.lit.clone(),
            cache: DashMap::default(),
        };
        let mut by_chunk: FxHashMap<ChunkPos, Vec<&SectionEdit>> = FxHashMap::default();
        edits.iter().for_each(|e| by_chunk.entry(e.chunk).or_default().push(e));
        for (c, l) in by_chunk {
            let mut s = self.sections(c).to_vec();
            l.into_iter().for_each(|e| s[e.section as usize] = e.new.clone());
            out.cache.insert(c, s.into());
        }
        out
    }

    /// The biomes of a section, and whether somebody painted them.
    pub fn biomes(&self, c: ChunkPos, s: usize) -> (SectionBiomes, bool) {
        match self.painted.get(&(c, s as u8)) {
            Some(b) => (b.clone(), true),
            None => (self.base(c).sections[s].biomes.clone(), false),
        }
    }

    pub fn world(&self) -> Bounds {
        const FAR: i32 = 30_000_000;
        Bounds { from: [-FAR, self.dim.min_y(), -FAR], to: [FAR - 1, self.dim.max_y(), FAR - 1] }
    }
}

/// Generate these chunks if they are missing, 16 by 16 at once: with more, the generator would forget its work on
/// some before it came to those next to them, and take many times longer.
pub fn generate(source: &WorldSource, list: &[ChunkPos]) {
    let mut areas: FxHashMap<(i32, i32), Vec<ChunkPos>> = FxHashMap::default();
    list.iter().for_each(|c| areas.entry((c.x >> 4, c.z >> 4)).or_default().push(*c));
    let mut areas: Vec<_> = areas.into_iter().collect();
    areas.sort_unstable_by_key(|a| a.0);
    areas.iter().for_each(|a| drop(source.chunks(&a.1)));
}

/// Reads single blocks. Each thread has its own, which remembers where it was.
pub struct Reader<'a> {
    pub world: &'a Frozen,
    last: RefCell<Option<(ChunkPos, Sections)>>,
}

impl<'a> Reader<'a> {
    pub fn new(world: &'a Frozen) -> Self {
        Self { world, last: RefCell::new(None) }
    }

    pub fn section(&self, c: ChunkPos, s: usize) -> Arc<ChunkSection> {
        self.with(c, |l| l[s].clone())
    }

    /// The only block there is around `p`, 16 blocks each way.
    pub fn uniform(&self, [x, y, z]: [i32; 3]) -> Option<u16> {
        let up = y - self.min_y();
        if up < 0 || y > self.max_y() {
            return Some(blocks::AIR);
        }
        self.with(ChunkPos::from_block(x, z), |s| match s[(up >> 4) as usize].storage {
            SectionStorage::Uniform(st) => Some(st),
            _ => None,
        })
    }

    fn with<R>(&self, c: ChunkPos, f: impl FnOnce(&Sections) -> R) -> R {
        let mut last = self.last.borrow_mut();
        match &mut *last {
            Some((at, s)) if *at == c => f(s),
            _ => f(&last.insert((c, self.world.sections(c))).1),
        }
    }
}

impl View for Reader<'_> {
    #[inline]
    fn get(&self, [x, y, z]: [i32; 3]) -> u16 {
        let up = y - self.min_y();
        if up < 0 || y > self.max_y() {
            return blocks::AIR;
        }
        self.with(ChunkPos::from_block(x, z), |s| {
            s[(up >> 4) as usize].get((x & 15) as usize, (up & 15) as usize, (z & 15) as usize)
        })
    }

    fn biome(&self, [x, y, z]: [i32; 3]) -> u8 {
        let up = (y - self.min_y()).clamp(0, self.world.dim.height() - 1) as usize;
        let b = self.world.biomes(ChunkPos::from_block(x, z), up >> 4).0;
        b.get((x >> 2 & 3) as usize, up >> 2 & 3, (z >> 2 & 3) as usize)
    }

    fn light(&self, [x, y, z]: [i32; 3]) -> (u8, u8) {
        let c = ChunkPos::from_block(x, z);
        let base = self.world.base(c);
        let l = self.world.lit.get(&c).unwrap_or(&base.light);
        let up = y - self.min_y() + 16;
        let i = ((up & 15) << 8 | (z & 15) << 4 | x & 15) as usize;
        match l.sky.get((up >> 4).max(0) as usize) {
            Some(s) if up >= 0 => (s.get(i), l.block[(up >> 4) as usize].get(i)),
            _ => (15 * (up > 0 && self.world.dim == DimensionKind::Overworld) as u8, 0),
        }
    }

    fn min_y(&self) -> i32 {
        self.world.dim.min_y()
    }

    fn max_y(&self) -> i32 {
        self.world.dim.max_y()
    }
}
