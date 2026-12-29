//! The fast part: whole sections at once, on all threads.

use crate::clip::{Decoder, Grid, NOTHING, whole};
use crate::frozen::{Frozen, Reader};
use crate::mask::{Mask, and};
use crate::noise::{Rng, hash};
use crate::pattern::{Nbt, Pattern, Random};
use crate::shape::{Cover, Shape};
use crate::{Bounds, add, sub};
use atomic_data::state_props;
use atomic_world::bulk::SectionEdit;
use atomic_world::overlay::{SectionBits, each_bit};
use atomic_world::section::{ChunkSection, SectionBiomes, SectionStorage};
use atomic_world::{ChunkPos, blocks};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::Arc;

pub type Bits = SectionBits;
pub const FULL: Bits = [u64::MAX; 64];

/// What an edit makes of some sections, with the data of new block entities.
#[derive(Default)]
pub struct Work {
    pub sections: Vec<SectionEdit>,
    pub nbt: Vec<([i32; 3], Nbt)>,
}

impl Work {
    fn join(mut self, mut o: Self) -> Self {
        if self.sections.len() < o.sections.len() {
            std::mem::swap(&mut self, &mut o);
        }
        self.sections.append(&mut o.sections);
        self.nbt.append(&mut o.nbt);
        self
    }

    pub fn changed(&self) -> u64 {
        self.sections.iter().map(|e| e.count() as u64).sum()
    }

    /// Both, one after the other. The second one was worked out after the first.
    pub fn then(self, o: Self) -> Self {
        let mut later: FxHashMap<(ChunkPos, u8), SectionEdit> =
            o.sections.into_iter().map(|e| ((e.chunk, e.section), e)).collect();
        let first = self.sections.into_iter().filter_map(|mut e| {
            if let Some(l) = later.remove(&(e.chunk, e.section)) {
                e.new = l.new;
                e.bits = match differing(&e.old, &e.new) {
                    Cover::None => return None,
                    Cover::All => None,
                    Cover::Some(b) => Some(Arc::from(b)),
                };
            }
            Some(e)
        });
        let mut sections: Vec<SectionEdit> = first.collect();
        sections.extend(later.into_values());
        let mut nbt = self.nbt;
        nbt.extend(o.nbt);
        Self { sections, nbt }
    }
}

/// Gather every other bit in the lower half.
fn squeeze(mut w: u64, bits: u8) -> u64 {
    match bits {
        2 => {
            w = (w | w >> 1) & 0x3333_3333_3333_3333;
            w = (w | w >> 2) & 0x0F0F_0F0F_0F0F_0F0F;
            w = (w | w >> 4) & 0x00FF_00FF_00FF_00FF;
            w = (w | w >> 8) & 0x0000_FFFF_0000_FFFF;
            (w | w >> 16) & 0xFFFF_FFFF
        }
        4 => {
            w = (w | w >> 3) & 0x0303_0303_0303_0303;
            w = (w | w >> 6) & 0x000F_000F_000F_000F;
            w = (w | w >> 12) & 0x0000_00FF_0000_00FF;
            (w | w >> 24) & 0xFFFF
        }
        8 => w.wrapping_mul(0x0102_0408_1020_4080) >> 56,
        _ => w,
    }
}

/// Every block of a section whose state is wanted.
pub fn state_bits(s: &ChunkSection, want: impl Fn(u16) -> bool) -> Bits {
    match &s.storage {
        SectionStorage::Uniform(b) => {
            if want(*b) {
                FULL
            } else {
                [0; 64]
            }
        }
        SectionStorage::Paletted { bits: width @ (1 | 2 | 4 | 8), palette, data } => {
            let hits: Vec<usize> = (0..palette.len()).filter(|i| want(palette[*i])).collect();
            if hits.is_empty() {
                return [0; 64];
            }
            if hits.len() == palette.len() {
                return FULL;
            }
            if hits.len() > 24 {
                return dense_bits(&s.to_dense(), want);
            }
            let w = *width as usize;
            let ones = u64::MAX / ((1u64 << w) - 1);
            let mut out = [0u64; 64];
            for (i, out) in out.iter_mut().enumerate() {
                for (j, word) in data[i * w..(i + 1) * w].iter().enumerate() {
                    let mut hit = 0;
                    for k in &hits {
                        // The lowest bit of every place that is not `k`.
                        let mut x = word ^ (ones * *k as u64);
                        if w > 4 {
                            x |= x >> 4;
                        }
                        if w > 2 {
                            x |= x >> 2;
                        }
                        if w > 1 {
                            x |= x >> 1;
                        }
                        hit |= !x & ones;
                    }
                    *out |= squeeze(hit, *width) << (j * 64 / w);
                }
            }
            out
        }
        _ => dense_bits(&s.to_dense(), want),
    }
}

fn dense_bits(l: &[u16; 4096], want: impl Fn(u16) -> bool) -> Bits {
    let mut last = (l[0], want(l[0]));
    let mut out = [0u64; 64];
    for (w, l) in out.iter_mut().zip(l.chunks_exact(64)) {
        for (i, st) in l.iter().enumerate() {
            if *st != last.0 {
                last = (*st, want(*st));
            }
            *w |= u64::from(last.1) << i;
        }
    }
    out
}

fn cover_of(b: Bits) -> Cover {
    if b == [0; 64] {
        Cover::None
    } else if b == FULL {
        Cover::All
    } else {
        Cover::Some(Box::new(b))
    }
}

pub fn dense_diff(a: &[u16; 4096], b: &[u16; 4096]) -> Cover {
    let mut out = [0u64; 64];
    for ((w, a), b) in out.iter_mut().zip(a.chunks_exact(64)).zip(b.chunks_exact(64)) {
        // In a form that becomes vector instructions.
        let mut hit = [0u8; 64];
        for i in 0..64 {
            hit[i] = u8::from(a[i] != b[i]);
        }
        for (k, l) in hit.chunks_exact(8).enumerate() {
            *w |= squeeze(u64::from_le_bytes([l[0], l[1], l[2], l[3], l[4], l[5], l[6], l[7]]), 8) << (k * 8);
        }
    }
    cover_of(out)
}

fn differing(a: &Arc<ChunkSection>, b: &Arc<ChunkSection>) -> Cover {
    if Arc::ptr_eq(a, b) {
        return Cover::None;
    }
    match (&a.storage, &b.storage) {
        (_, SectionStorage::Uniform(s)) => cover_of(state_bits(a, |t| t != *s)),
        (SectionStorage::Uniform(s), _) => cover_of(state_bits(b, |t| t != *s)),
        _ => dense_diff(&a.to_dense(), &b.to_dense()),
    }
}

/// The edit from one section to another; `None` if they are the same.
pub fn edit(chunk: ChunkPos, section: usize, old: Arc<ChunkSection>, new: Arc<ChunkSection>) -> Option<SectionEdit> {
    let bits = match differing(&old, &new) {
        Cover::None => return None,
        Cover::All => None,
        Cover::Some(b) => Some(Arc::from(b)),
    };
    Some(SectionEdit { chunk, section: section as u8, old, new, bits })
}

fn uniform(st: u16, biomes: &SectionBiomes) -> Arc<ChunkSection> {
    let mut s = ChunkSection::new_uniform(st, 0);
    s.biomes = biomes.clone();
    Arc::new(s)
}

/// Call `f` with every section of some bounds, on all threads.
pub fn sections(w: &Frozen, b: Bounds, f: impl Fn(&Reader, ChunkPos, usize, [i32; 3]) -> Option<Work> + Sync) -> Work {
    let b = b.meet(w.world());
    if b.is_empty() {
        return Work::default();
    }
    let min = w.dim.min_y();
    let ((a, z), low, high) = (b.chunks(), ((b.from[1] - min) >> 4) as usize, ((b.to[1] - min) >> 4) as usize);
    let list: Vec<ChunkPos> = (a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect();
    let mut out = Work::default();
    // Chunks that nobody needs any more can go while the next ones are generated.
    for list in list.chunks(4096) {
        w.prepare(list);
        let some = list
            .par_iter()
            .with_min_len(4)
            .fold(Work::default, |mut out, c| {
                let r = Reader::new(w);
                for s in low..=high {
                    if let Some(mut work) = f(&r, *c, s, [c.x * 16, min + s as i32 * 16, c.z * 16]) {
                        out.sections.append(&mut work.sections);
                        out.nbt.append(&mut work.nbt);
                    }
                }
                out
            })
            .reduce(Work::default, Work::join);
        out = out.join(some);
    }
    out
}

fn one(e: Option<SectionEdit>) -> Option<Work> {
    e.map(|e| Work { sections: vec![e], nbt: Vec::new() })
}

/// Set the blocks of a shape that fit a mask.
pub fn set(w: &Frozen, shape: &Shape, mask: &Mask, pattern: &Pattern, seed: u64) -> Work {
    let nbt = pattern.has_nbt();
    sections(w, shape.bounds(), |r, c, s, low| {
        let cover = shape.cover(low);
        if matches!(cover, Cover::None) {
            return None;
        }
        let old = r.section(c, s);
        let mut out = set_section(r, c, s, low, old, cover, mask, pattern, seed)?;
        if nbt {
            for e in &out.sections {
                find_nbt(e, low, pattern, &mut out.nbt);
            }
        }
        Some(out)
    })
}

fn find_nbt(e: &SectionEdit, low: [i32; 3], pattern: &Pattern, out: &mut Vec<([i32; 3], Nbt)>) {
    if !e.new.any_state(state_props::has_block_entity) {
        return;
    }
    let bits = and(&state_bits(&e.new, state_props::has_block_entity), e.bits.as_deref().unwrap_or(&FULL));
    each_bit(&bits, |i| {
        let l = [i & 15, i >> 8, i >> 4 & 15];
        let p = add(low, l.map(|v| v as i32));
        out.extend(pattern.nbt(p, e.new.get(l[0], l[1], l[2])).map(|n| (p, n)));
    });
}

#[allow(clippy::too_many_arguments)]
fn set_section(
    r: &Reader,
    c: ChunkPos,
    s: usize,
    low: [i32; 3],
    old: Arc<ChunkSection>,
    cover: Cover,
    mask: &Mask,
    pattern: &Pattern,
    seed: u64,
) -> Option<Work> {
    let cover = match (cover, mask) {
        (cover, Mask::All) => cover,
        (Cover::All, m) => cover_of(m.bits(r, low, &old, &FULL)),
        (Cover::Some(b), m) => cover_of(m.bits(r, low, &old, &b)),
        (Cover::None, _) => return None,
    };
    let where_ = match (&cover, pattern) {
        (Cover::None, _) => return None,
        (Cover::All, Pattern::One(st) | Pattern::With(st, _)) => {
            return one(edit(c, s, old.clone(), uniform(*st, &old.biomes)));
        }
        (Cover::All, Pattern::Random(p)) if p.plain.as_ref().is_some_and(|p| p.len() <= 16) => {
            return one(edit(c, s, old.clone(), Arc::new(random(p, &old.biomes, hash(seed, low)))));
        }
        (Cover::All, _) => &FULL,
        (Cover::Some(b), _) => &**b,
    };
    if let (Some(st), Some(new)) = (pattern.one(), renamed(&old, where_, pattern)) {
        debug_assert!(new.any_state(|s| s == st));
        return one(Some(SectionEdit {
            chunk: c,
            section: s as u8,
            old,
            new: Arc::new(new),
            bits: Some(Arc::new(*where_)),
        }));
    }
    let before = old.to_dense();
    let mut dense = before;
    let mut rng = Rng::new(hash(seed, low));
    match pattern {
        Pattern::One(st) | Pattern::With(st, _) => {
            for (w, l) in where_.iter().zip(dense.chunks_exact_mut(64)) {
                match *w {
                    0 => {}
                    u64::MAX => l.fill(*st),
                    w => l.iter_mut().enumerate().for_each(|(i, b)| *b = if w >> i & 1 == 1 { *st } else { *b }),
                }
            }
        }
        Pattern::Random(p) if p.plain.is_some() => {
            let plain = p.plain.as_deref().unwrap_or(&[]);
            let mut spare = None;
            each_bit(where_, |i| {
                let n = spare.take().unwrap_or_else(|| {
                    let n = rng.next();
                    spare = Some((n >> 32) as u32);
                    n as u32
                });
                dense[i] = plain[p.pick(n)];
            });
        }
        Pattern::Noise { of, kind, scale, seed } if of.plain.is_some() => {
            let plain = of.plain.as_deref().unwrap_or(&[]);
            each_row(where_, low, |i, p, bits| {
                let row = kind.row(*seed, p, *scale);
                for k in (0..16).filter(|k| bits >> k & 1 == 1) {
                    dense[i + k] = plain[of.place(row[k])];
                }
            });
        }
        _ => each_bit(where_, |i| {
            let p = add(low, [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32]);
            dense[i] = pattern.get(r, p, before[i], &mut rng);
        }),
    }
    finish(c, s, old, &before, &dense)
}

/// Sixteen blocks along x at a time: the number of the first one, where it is, and which of them are meant.
pub fn each_row(bits: &Bits, low: [i32; 3], mut f: impl FnMut(usize, [i32; 3], u16)) {
    for i in (0..4096).step_by(16) {
        let row = (bits[i >> 6] >> (i & 63)) as u16;
        if row != 0 {
            f(i, add(low, [0, (i >> 8) as i32, (i >> 4 & 15) as i32]), row);
        }
    }
}

/// The edit that turns a section into these blocks
pub fn finish(
    c: ChunkPos,
    s: usize,
    old: Arc<ChunkSection>,
    before: &[u16; 4096],
    after: &[u16; 4096],
) -> Option<Work> {
    let bits = match dense_diff(before, after) {
        Cover::None => return None,
        Cover::All => None,
        Cover::Some(b) => Some(Arc::from(b)),
    };
    let new = Arc::new(ChunkSection::from_dense(after, old.biomes.clone()));
    one(Some(SectionEdit { chunk: c, section: s as u8, old, new, bits }))
}

/// All of one state become another one that was not there yet: only the palette changes.
fn renamed(old: &ChunkSection, where_: &Bits, pattern: &Pattern) -> Option<ChunkSection> {
    let to = pattern.one()?;
    let SectionStorage::Paletted { bits, palette, data } = &old.storage else { return None };
    let first = where_.iter().position(|w| *w != 0)? << 6;
    let i = first | where_[first >> 6].trailing_zeros() as usize;
    let from = old.get(i & 15, i >> 8, i >> 4 & 15);
    if palette.contains(&to) || state_bits(old, |s| s == from) != *where_ {
        return None;
    }
    let count = where_.iter().map(|w| w.count_ones() as u16).sum::<u16>();
    let non_air = old.non_air_count - count * u16::from(!blocks::is_air(from)) + count * u16::from(!blocks::is_air(to));
    let palette = palette.iter().map(|s| if *s == from { to } else { *s }).collect();
    let new = ChunkSection {
        non_air_count: non_air,
        biomes: old.biomes.clone(),
        storage: SectionStorage::Paletted { bits: *bits, palette, data: data.clone() },
    };
    Some(new)
}

/// A whole section of random blocks.
fn random(p: &Random, biomes: &SectionBiomes, seed: u64) -> ChunkSection {
    let plain = p.plain.as_deref().unwrap_or(&[]);
    let bits: u8 = match plain.len() {
        0..=2 => 1,
        3..=4 => 2,
        _ => 4,
    };
    let mut rng = Rng::new(seed);
    let per = 64 / bits as usize;
    let mut air = 0u16;
    let mut data = vec![0u64; 4096 / per].into_boxed_slice();
    let empty: [bool; 16] = std::array::from_fn(|i| plain.get(i).is_some_and(|s| blocks::is_air(*s)));
    let any_air = empty.contains(&true);
    for w in data.iter_mut() {
        for i in (0..per).step_by(2) {
            let n = rng.next();
            let (a, b) = (p.pick(n as u32), p.pick((n >> 32) as u32));
            *w |= (a as u64 | (b as u64) << bits) << (i * bits as usize);
            if any_air {
                air += u16::from(empty[a]) + u16::from(empty[b]);
            }
        }
    }
    ChunkSection {
        non_air_count: 4096 - air,
        biomes: biomes.clone(),
        storage: SectionStorage::Paletted { bits, palette: plain.into(), data },
    }
}

/// What is put somewhere: a grid, its bounds, and where its zero goes. Later ones win.
pub struct Piece<'a> {
    pub grid: &'a (dyn Grid + Sync),
    pub bounds: Bounds,
    pub to: [i32; 3],
}

pub struct Paste<'a> {
    /// Different for every paste, from [`unique`].
    pub id: u64,
    pub pieces: Vec<Piece<'a>>,
    /// Which blocks of the source are taken, by state.
    pub only: Option<&'a (dyn Fn(u16) -> bool + Sync)>,
    /// Only these places, before they are moved.
    pub shape: Option<&'a Shape>,
}

pub fn unique() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Put pieces into the world.
pub fn paste(w: &Frozen, how: &Paste, mask: &Mask) -> Work {
    let place = |p: &Piece| p.bounds.by(p.to);
    let Some(b) = how.pieces.iter().map(place).reduce(Bounds::join) else { return Work::default() };
    sections(w, b, |r, c, s, low| {
        let own = Bounds { from: low, to: low.map(|v| v + 15) };
        let mut dense = None;
        for p in &how.pieces {
            if own.meet(place(p)).is_empty() {
                continue;
            }
            let from = sub(low, p.to);
            let all = p.bounds.meet(own.by(p.to.map(|v| -v))).volume() == 4096;
            if let Some(section) = whole(p.grid, from).filter(|_| all && how.shape.is_none()) {
                let taken = |st| st != *NOTHING && how.only.is_none_or(|f| f(st));
                if !section.any_state(taken) {
                    continue;
                }
                if !section.any_state(|st| !taken(st)) {
                    dense = Some(Err(section));
                    continue;
                }
            }
            let to = match &mut dense {
                Some(Ok(d)) => d,
                Some(Err(section)) => {
                    let d: Box<[u16; 4096]> = Box::new(section.to_dense());
                    dense = Some(Ok(d));
                    let Some(Ok(d)) = &mut dense else { return None };
                    d
                }
                None => {
                    let Ok(d) = dense.insert(Ok(Box::new([*NOTHING; 4096]))) else { return None };
                    d
                }
            };
            thread_local! {
                static DECODER: std::cell::RefCell<((u64, usize), Decoder)> = Default::default();
            }
            DECODER.with_borrow_mut(|(of, d)| {
                // Sections of another grid, or of an edit before.
                let key = (how.id, std::ptr::from_ref(p.grid) as *const () as usize);
                if *of != key {
                    (*of, *d) = (key, Decoder::default());
                }
                if how.only.is_none() && how.shape.is_none() {
                    let mut new = [*NOTHING; 4096];
                    d.gather(p.grid, from, p.bounds, &mut new);
                    to.iter_mut().zip(new).for_each(|(a, b)| *a = if b == *NOTHING { *a } else { b });
                    return;
                }
                let mut new = [*NOTHING; 4096];
                d.gather(p.grid, from, p.bounds, &mut new);
                let inside = match how.shape.map(|s| cover_at(s, from)) {
                    None | Some(Cover::All) => FULL,
                    Some(Cover::None) => return,
                    Some(Cover::Some(b)) => *b,
                };
                let mut last = (*NOTHING, false);
                each_bit(&inside, |i| {
                    if new[i] != last.0 {
                        last = (new[i], new[i] != *NOTHING && how.only.is_none_or(|f| f(new[i])));
                    }
                    if last.1 {
                        to[i] = new[i];
                    }
                });
            });
        }
        let old = r.section(c, s);
        let dense = match dense? {
            Err(section) if mask.is_all() => {
                let new = if section.biomes == old.biomes {
                    section
                } else {
                    Arc::new(ChunkSection { biomes: old.biomes.clone(), ..(*section).clone() })
                };
                return one(edit(c, s, old, new));
            }
            Err(section) => Box::new(section.to_dense()),
            Ok(d) => d,
        };
        let before = old.to_dense();
        let mut after = before;
        if mask.is_all() {
            after.iter_mut().zip(dense.iter()).for_each(|(a, b)| *a = if *b == *NOTHING { *a } else { *b });
        } else {
            let there = dense_bits(&dense, |s| s != *NOTHING);
            each_bit(&mask.bits(r, low, &old, &there), |i| after[i] = dense[i]);
        }
        finish(c, s, old, &before, &after)
    })
}

/// The cover of a box that begins anywhere.
fn cover_at(s: &Shape, low: [i32; 3]) -> Cover {
    if low.iter().all(|v| v & 15 == 0) {
        return s.cover(low);
    }
    let mut out = [0u64; 64];
    for (k, w) in out.iter_mut().enumerate() {
        let (y, z) = (low[1] + (k >> 2) as i32, low[2] + (k & 3) as i32 * 4);
        *w = (0..4).fold(0, |a, i| a | u64::from(s.row(low[0], y, z + i, 16)) << (16 * i));
    }
    cover_of(out)
}

/// How many blocks of a shape fit.
pub fn count(w: &Frozen, shape: &Shape, mask: &Mask) -> u64 {
    let sum = std::sync::atomic::AtomicU64::new(0);
    sections(w, shape.bounds(), |r, c, s, low| {
        let among = match shape.cover(low) {
            Cover::None => return None,
            Cover::All => FULL,
            Cover::Some(b) => *b,
        };
        let n: u64 = mask.bits(r, low, &r.section(c, s), &among).iter().map(|w| u64::from(w.count_ones())).sum();
        sum.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
        None
    });
    sum.into_inner()
}

/// How many there are of every state.
pub fn distribution(w: &Frozen, shape: &Shape, mask: &Mask) -> FxHashMap<u16, u64> {
    let sum = std::sync::Mutex::new(FxHashMap::default());
    sections(w, shape.bounds(), |r, c, s, low| {
        let among = match shape.cover(low) {
            Cover::None => return None,
            Cover::All => FULL,
            Cover::Some(b) => *b,
        };
        let section = r.section(c, s);
        let bits = mask.bits(r, low, &section, &among);
        let mut own: FxHashMap<u16, u64> = FxHashMap::default();
        if let SectionStorage::Uniform(st) = section.storage {
            own.insert(st, bits.iter().map(|w| u64::from(w.count_ones())).sum());
        } else {
            let dense = section.to_dense();
            each_bit(&bits, |i| *own.entry(dense[i]).or_default() += 1);
        }
        let mut sum = sum.lock().unwrap_or_else(|e| e.into_inner());
        own.into_iter().filter(|o| o.1 > 0).for_each(|(st, n)| *sum.entry(st).or_default() += n);
        None
    });
    sum.into_inner().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_of_states() {
        for kinds in [1usize, 2, 3, 9, 40, 300] {
            let mut rng = Rng::new(kinds as u64);
            let dense: [u16; 4096] = std::array::from_fn(|_| rng.below(kinds as u32) as u16 * 3);
            let s = ChunkSection::from_dense(&dense, SectionBiomes::Uniform(0));
            for want in [|s: u16| s == 0, |s| s == 3 || s == 24, |s| s % 2 == 0, |_| false] {
                let b = state_bits(&s, want);
                for (i, st) in dense.iter().enumerate() {
                    assert_eq!(b[i >> 6] >> (i & 63) & 1 == 1, want(*st), "{kinds} {i}");
                }
            }
        }
    }
}
