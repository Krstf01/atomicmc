//! Whole sections at once: what bulk edits write into a world, and how that is saved.

use crate::lighting::ChunkLight;
use crate::overlay::{ChunkOverlay, ChunkOverlaySnapshot, Patch, SectionBits, TenantWorld, each_bit, listens};
use crate::section::{ChunkSection, SectionBiomes, SectionStorage};
use crate::source::Heightmaps;
use crate::{ChunkPos, SECTION_VOLUME};
use atomic_protocol::types::BlockPos;
use rustc_hash::FxHashMap;
use std::sync::{Arc, LazyLock};

const NOTED: u8 = 1;
const TICKS: u8 = 2;
/// When an edit changes more blocks of a section than this, the section is kept as a whole. That takes a little more
/// room, but nobody has to lay it over the generated terrain any more to read it.
const PARTLY: usize = 64;

/// What has to be looked at block by block, by state.
static KINDS: LazyLock<Box<[u8]>> = LazyLock::new(|| {
    let detector = atomic_data::block_id_by_name("daylight_detector");
    (0..atomic_data::state_count() as u16)
        .map(|st| {
            let noted = listens(st)
                || crate::poi::type_of(st).is_some()
                || Some(atomic_data::state_to_block_id(st)) == detector;
            let ticks = atomic_data::state_bits::randomly_ticking(st);
            noted as u8 * NOTED | ticks as u8 * TICKS
        })
        .collect()
});

fn any(s: &ChunkSection, kind: u8) -> bool {
    s.any_state(|st| KINDS[st as usize] & kind != 0)
}

/// One section after an edit.
#[derive(Clone)]
pub struct SectionEdit {
    pub chunk: ChunkPos,
    pub section: u8,
    pub old: Arc<ChunkSection>,
    pub new: Arc<ChunkSection>,
    /// Which blocks the edit changed; `None` for all of them.
    pub bits: Option<Arc<SectionBits>>,
}

impl SectionEdit {
    pub fn count(&self) -> usize {
        self.bits.as_ref().map_or(SECTION_VOLUME, |b| b.iter().map(|w| w.count_ones() as usize).sum())
    }

    /// Whether light is different afterwards.
    pub fn lights(&self) -> bool {
        // Mostly one look at what may be in there is enough.
        let mut first = None;
        let mut same =
            |st: u16| *first.get_or_insert(st) == st || !crate::lighting::differs(*first.get_or_insert(st), st);
        if !self.old.any_state(|st| !same(st)) && !self.new.any_state(|st| !same(st)) {
            return false;
        }
        let (old, new) = (self.old.to_dense(), self.new.to_dense());
        let (mut last, mut hit) = ((0, 0), false);
        let mut look = |i: usize| {
            if !hit && last != (old[i], new[i]) {
                last = (old[i], new[i]);
                hit = crate::lighting::differs(old[i], new[i]);
            }
        };
        match &self.bits {
            None => (0..SECTION_VOLUME).for_each(&mut look),
            Some(b) => each_bit(b, &mut look),
        }
        hit
    }

    /// Where a block of the section is.
    pub fn place(&self, min_y: i32, i: usize) -> BlockPos {
        BlockPos::new(
            self.chunk.x * 16 + (i & 15) as i32,
            min_y + self.section as i32 * 16 + (i >> 8) as i32,
            self.chunk.z * 16 + (i >> 4 & 15) as i32,
        )
    }

    /// The edit that takes this one back.
    pub fn back(self) -> Self {
        Self { old: self.new, new: self.old, ..self }
    }
}

fn blend(on: &Arc<ChunkSection>, new: &Arc<ChunkSection>, bits: &Option<Arc<SectionBits>>) -> Arc<ChunkSection> {
    Patch { data: new.clone(), changed: bits.clone() }.over(on)
}

impl TenantWorld {
    /// The changes of all chunks from `a` to `b`. Chunks without any are left out.
    pub fn freeze(&self, a: ChunkPos, b: ChunkPos) -> FxHashMap<ChunkPos, ChunkOverlaySnapshot> {
        let inside = |c: &ChunkPos| (a.x..=b.x).contains(&c.x) && (a.z..=b.z).contains(&c.z);
        let count = (b.x as i64 - a.x as i64 + 1) * (b.z as i64 - a.z as i64 + 1);
        if count > self.chunks.len() as i64 {
            return self.chunks.keys().filter(|c| inside(c)).map(|c| (*c, self.snapshot_blocks(*c))).collect();
        }
        let all = (a.x..=b.x).flat_map(|x| (a.z..=b.z).map(move |z| ChunkPos::new(x, z)));
        all.filter(|c| self.chunks.contains_key(c)).map(|c| (c, self.snapshot_blocks(c))).collect()
    }

    /// Write a section. `fresh` says that nothing changed here since the edit was worked out; otherwise only the
    /// blocks of the edit are written, and `e` is corrected to say what they were just now.
    pub fn write_section(&mut self, e: &mut SectionEdit, fresh: bool) {
        let count = self.dimension.num_sections();
        let s = e.section as usize;
        if s >= count {
            return;
        }
        if !fresh {
            let now = self.section_now(e.chunk, s);
            // Sections from the disk do not know their biomes, so only blocks count.
            if !Arc::ptr_eq(&now, &e.old) && now.storage != e.old.storage {
                e.new = blend(&now, &e.new, &e.bits);
                e.old = now;
            }
        }
        if any(&e.old, NOTED) || any(&e.new, NOTED) {
            self.note(e);
        }
        if any(&e.new, TICKS) {
            *self.touched_sections.entry(e.chunk).or_default() |= 1 << s;
        }
        let o = self.chunks.entry(e.chunk).or_insert_with(|| ChunkOverlay::Dense(vec![None; count]));
        if let ChunkOverlay::Sparse(_) = o {
            let sparse = std::mem::replace(o, ChunkOverlay::Dense(Vec::new()));
            *o = ChunkOverlay::Dense(sparse.into_dense(count));
        }
        let ChunkOverlay::Dense(l) = o else { return };
        l.resize(count.max(l.len()), None);
        let changed = match (&e.bits, l[s].take()) {
            (None, _) => None,
            _ if e.count() > PARTLY => None,
            (Some(b), None) => Some(b.clone()),
            (Some(_), Some(Patch { changed: None, .. })) => None,
            (Some(b), Some(Patch { changed: Some(mut old), .. })) => {
                if b.iter().zip(old.iter()).any(|(b, o)| b & !o != 0) {
                    Arc::make_mut(&mut old).iter_mut().zip(b.iter()).for_each(|(o, b)| *o |= b);
                }
                Some(old).filter(|b| b.iter().any(|w| *w != u64::MAX))
            }
        };
        l[s] = Some(Patch { data: e.new.clone(), changed });
        self.section_written(e.chunk, e.section);
    }

    /// Points of interest, listeners and daylight detectors.
    fn note(&mut self, e: &SectionEdit) {
        let (old, new) = (e.old.to_dense(), e.new.to_dense());
        let detector = atomic_data::block_id_by_name("daylight_detector");
        let min_y = self.dimension.min_y();
        for i in 0..SECTION_VOLUME {
            let (a, b) = (old[i], new[i]);
            if a == b || (KINDS[a as usize] | KINDS[b as usize]) & NOTED == 0 {
                continue;
            }
            let p = e.place(min_y, i);
            self.poi_changed(p, a, b);
            let block = |st| Some(atomic_data::state_to_block_id(st));
            if block(b) == detector {
                self.daylight_detectors.insert(p);
            } else if block(a) == detector {
                self.daylight_detectors.remove(&p);
            }
            if listens(b) {
                self.listeners.insert(p);
            } else if listens(a) {
                self.listeners.remove(&p);
            }
            if listens(a) && block(a) != block(b) {
                self.deafened.push(p);
            }
        }
    }

    /// Everything that was written into sections as a whole since the last time.
    pub fn take_dirty_sections(&mut self) -> Vec<(ChunkPos, u8, Patch)> {
        let mut list: Vec<_> = std::mem::take(&mut self.dirty_sections).into_iter().collect();
        list.sort_unstable_by_key(|(c, s)| (c.x, c.z, *s));
        let patch = |(c, s): (ChunkPos, u8)| match self.chunks.get(&c) {
            Some(ChunkOverlay::Dense(l)) => Some((c, s, l.get(s as usize)?.clone()?)),
            _ => None,
        };
        list.into_iter().filter_map(patch).collect()
    }

    /// Sections of a save, on top of what is already there.
    pub fn load_sections(&mut self, list: Vec<(ChunkPos, u8, Patch)>) {
        let count = self.dimension.num_sections();
        for (c, s, p) in list {
            if s as usize >= count {
                continue;
            }
            let old = self.chunks.remove(&c).map_or_else(|| vec![None; count], |o| o.into_dense(count));
            let o = self.chunks.entry(c).or_insert(ChunkOverlay::Dense(old));
            let ChunkOverlay::Dense(l) = o else { continue };
            l.resize(count.max(l.len()), None);
            if any(&p.data, TICKS) {
                *self.touched_sections.entry(c).or_default() |= 1 << s;
            }
            l[s as usize] = Some(match (l[s as usize].take(), &p.changed) {
                (Some(old), Some(bits)) => {
                    let mut all = **bits;
                    match &old.changed {
                        Some(b) => all.iter_mut().zip(b.iter()).for_each(|(a, b)| *a |= b),
                        None => all = [u64::MAX; 64],
                    }
                    let changed = all.iter().any(|w| *w != u64::MAX).then(|| Arc::new(all));
                    Patch { data: p.over(&old.data), changed }
                }
                _ => p,
            });
            self.total_mutations += 1;
        }
    }

    /// Light and heights that were worked out elsewhere. Without `tops`, they are looked at again when somebody asks.
    pub fn set_light(&mut self, c: ChunkPos, light: Arc<ChunkLight>, tops: Option<Box<Heightmaps>>) {
        self.install_light(c, light, tops);
    }
}

/// Sections for a file.
pub fn encode_sections(list: &[(ChunkPos, u8, Patch)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(list.len() * 64);
    for (c, s, p) in list {
        out.extend(c.x.to_le_bytes());
        out.extend(c.z.to_le_bytes());
        out.push(*s);
        out.push(p.changed.is_some() as u8);
        for w in p.changed.iter().flat_map(|b| b.iter()) {
            out.extend(w.to_le_bytes());
        }
        match &p.data.storage {
            SectionStorage::Uniform(st) => {
                out.push(0);
                out.extend(st.to_le_bytes());
            }
            SectionStorage::Paletted { bits, palette, data } => {
                out.push(*bits);
                out.extend((palette.len() as u16).to_le_bytes());
                palette.iter().for_each(|st| out.extend(st.to_le_bytes()));
                data.iter().for_each(|w| out.extend(w.to_le_bytes()));
            }
            SectionStorage::Direct(l) => {
                out.push(16);
                l.iter().for_each(|st| out.extend(st.to_le_bytes()));
            }
        }
    }
    out
}

/// What [`encode_sections`] wrote; `None` if it is broken.
pub fn decode_sections(mut b: &[u8]) -> Option<Vec<(ChunkPos, u8, Patch)>> {
    fn take<'a>(b: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
        let (a, rest) = b.split_at_checked(n)?;
        *b = rest;
        Some(a)
    }
    let state =
        |b: &[u8]| Some(u16::from_le_bytes([b[0], b[1]])).filter(|st| (*st as usize) < atomic_data::state_count());
    let word = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap_or_default());
    let mut out = Vec::new();
    while !b.is_empty() {
        let head = take(&mut b, 10)?;
        let int = |i: usize| i32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let changed = match head[9] {
            0 => None,
            _ => {
                let mut bits = [0u64; 64];
                bits.iter_mut().zip(take(&mut b, 512)?.chunks_exact(8)).for_each(|(w, b)| *w = word(b));
                Some(Arc::new(bits))
            }
        };
        let mut data = match take(&mut b, 1)?[0] {
            0 => ChunkSection::new_uniform(state(take(&mut b, 2)?)?, 0),
            bits @ (1 | 2 | 4 | 8) => {
                let len = take(&mut b, 2)?;
                let len = u16::from_le_bytes([len[0], len[1]]) as usize;
                if len == 0 || len > 1 << bits {
                    return None;
                }
                let mut palette = take(&mut b, len * 2)?.chunks_exact(2).map(state).collect::<Option<Vec<u16>>>()?;
                // Whatever the words say, there is something there.
                palette.resize(1 << bits, palette[0]);
                let data = take(&mut b, SECTION_VOLUME / 8 * bits as usize)?.chunks_exact(8).map(word).collect();
                let storage = SectionStorage::Paletted { bits, palette: palette.into(), data };
                ChunkSection { non_air_count: 0, biomes: SectionBiomes::Uniform(0), storage }
            }
            16 => {
                let mut l = Box::new([0u16; SECTION_VOLUME]);
                for (st, b) in l.iter_mut().zip(take(&mut b, SECTION_VOLUME * 2)?.chunks_exact(2)) {
                    *st = state(b)?;
                }
                ChunkSection { non_air_count: 0, biomes: SectionBiomes::Uniform(0), storage: SectionStorage::Direct(l) }
            }
            _ => return None,
        };
        data.compact();
        out.push((ChunkPos::new(int(0), int(4)), head[8], Patch { data: Arc::new(data), changed }));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks;
    use crate::overlay::pack_local_pos;
    use crate::section::SectionInterner;

    fn edit(w: &TenantWorld, c: ChunkPos, s: u8, bits: Option<SectionBits>, st: u16) -> SectionEdit {
        let old = w.sections(c)[s as usize].clone();
        let mut dense = old.to_dense();
        (0..4096).filter(|i| bits.is_none_or(|b| b[i >> 6] >> (i & 63) & 1 == 1)).for_each(|i| dense[i] = st);
        let new = Arc::new(ChunkSection::from_dense(&dense, old.biomes.clone()));
        SectionEdit { chunk: c, section: s, old, new, bits: bits.map(Arc::new) }
    }

    fn same(a: &TenantWorld, b: &TenantWorld) {
        for (x, z) in [(0, 0), (1, 0)] {
            for (s, t) in a.sections(ChunkPos::new(x, z)).iter().zip(b.sections(ChunkPos::new(x, z))) {
                assert!(s.to_dense() == t.to_dense() && s.biomes == t.biomes && s.non_air_count == t.non_air_count);
            }
        }
    }

    #[test]
    fn a_section_from_the_disk_is_not_merged_again() {
        let mut w = TenantWorld::flat(3);
        let c = ChunkPos::new(0, 0);
        w.write_section(&mut edit(&w, c, 4, None, blocks::STONE), true);
        let mut e = edit(&w, c, 4, None, blocks::DIAMOND_BLOCK);
        // Read again, it is another section with the same blocks and other biomes.
        e.old = Arc::new(ChunkSection { biomes: SectionBiomes::Uniform(7), ..(*e.old).clone() });
        let new = e.new.clone();
        w.write_section(&mut e, false);
        assert!(Arc::ptr_eq(&e.new, &new));
    }

    #[test]
    fn sections_mix_with_single_blocks() {
        let i = SectionInterner::new();
        let mut w = TenantWorld::flat(3);
        let c = ChunkPos::new(0, 0);
        w.set_block_raw(BlockPos::new(1, 5, 1), blocks::DIAMOND_BLOCK, &i);
        let mut half = [0u64; 64];
        half[..32].fill(u64::MAX);
        w.write_section(&mut edit(&w, c, 4, Some(half), blocks::STONE), true);
        assert_eq!(w.get_block(BlockPos::new(3, 0, 3)), blocks::STONE);
        assert_eq!(w.get_block(BlockPos::new(3, 7, 3)), blocks::STONE);
        assert_eq!(w.get_block(BlockPos::new(3, 8, 3)), blocks::AIR);
        w.set_block_raw(BlockPos::new(3, 7, 3), blocks::AIR, &i);
        w.set_block_raw(BlockPos::new(3, 9, 3), blocks::STONE, &i);
        w.set_block_raw(BlockPos::new(3, 80, 3), blocks::STONE, &i);
        for (y, st) in [(7, blocks::AIR), (8, blocks::AIR), (9, blocks::STONE), (80, blocks::STONE)] {
            assert_eq!(w.get_block(BlockPos::new(3, y, 3)), st, "{y}");
        }
        assert_eq!(w.sections(c)[4].get(3, 9, 3), blocks::STONE);

        // Somebody was faster.
        let mut late = edit(&w, c, 5, Some(half), blocks::DIAMOND_BLOCK);
        w.set_block_raw(BlockPos::new(0, 31, 0), blocks::STONE, &i);
        w.set_block_raw(BlockPos::new(0, 16, 0), blocks::STONE, &i);
        w.write_section(&mut late, false);
        assert_eq!(w.get_block(BlockPos::new(0, 31, 0)), blocks::STONE);
        assert_eq!(w.get_block(BlockPos::new(0, 16, 0)), blocks::DIAMOND_BLOCK);
        assert_eq!(late.old.get(0, 0, 0), blocks::STONE);

        w.write_section(&mut edit(&w, ChunkPos::new(1, 0), 6, None, blocks::STONE), true);
        let saved = decode_sections(&encode_sections(&w.take_dirty_sections())).unwrap();
        assert_eq!(saved.len(), 3);
        let mut again = TenantWorld::flat(3);
        again.load_deltas(&w.take_dirty_deltas());
        again.load_sections(saved);
        same(&w, &again);
        // All of it as a save of a whole World has it.
        let mut third = TenantWorld::flat(3);
        let (blocks, sections) = w.all_changes();
        third.load_deltas(&blocks);
        third.load_sections(sections);
        same(&w, &third);
        assert_eq!(pack_local_pos(1, 5, 1, 0), 5 << 8 | 17);
    }

    #[test]
    fn broken_sections_are_refused() {
        let w = [(ChunkPos::new(-5, 9), 3, Patch { data: Arc::new(ChunkSection::new_uniform(1, 0)), changed: None })];
        let b = encode_sections(&w);
        assert_eq!(decode_sections(&b).unwrap()[0].0, ChunkPos::new(-5, 9));
        assert!(decode_sections(&b[..b.len() - 1]).is_none());
    }

    #[test]
    fn light_only_when_it_matters() {
        let s = |st| Arc::new(ChunkSection::new_uniform(st, 0));
        let e =
            |a, b| SectionEdit { chunk: ChunkPos::new(0, 0), section: 0, old: s(a), new: s(b), bits: None }.lights();
        assert!(
            !e(blocks::STONE, blocks::DIAMOND_BLOCK) && e(blocks::STONE, blocks::AIR) && e(blocks::STONE, blocks::LAVA)
        );
    }
}
