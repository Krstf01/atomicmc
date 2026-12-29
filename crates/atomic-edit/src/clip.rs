//! What somebody copied. The blocks are kept in sections, counted from the lowest corner, so that a big one takes little
//! memory and whole sections can be pasted as they are.

use crate::pattern::Nbt;
use crate::turn::Turn;
use crate::{Bounds, add, sub};
use atomic_world::section::{ChunkSection, SectionBiomes, SectionStorage};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::{Arc, LazyLock};

/// Stands for places that were not copied.
pub static NOTHING: LazyLock<u16> = LazyLock::new(|| atomic_data::default_state_by_name("structure_void").unwrap_or(0));

#[derive(Clone, Debug)]
pub struct Clipboard {
    pub size: [i32; 3],
    /// The lowest corner, as seen from who copied it.
    pub offset: [i32; 3],
    /// Where that was in the world.
    pub origin: [i32; 3],
    /// Sections along x, then z, then y.
    pub sections: Vec<Arc<ChunkSection>>,
    pub nbt: FxHashMap<[i32; 3], Nbt>,
    /// By their place from the lowest corner.
    pub entities: Vec<([f64; 3], Nbt)>,
    /// One for each 4x4x4 blocks, along x, then z, then y; where they begin does not matter much.
    pub biomes: Option<Vec<u8>>,
    /// How it was turned since it was copied, which entities are told when they are placed.
    pub turn: Turn,
}

/// Something made of sections.
pub trait Grid {
    /// By `[x, y, z] >> 4`; `None` where there is nothing.
    fn at(&self, s: [i32; 3]) -> Option<Arc<ChunkSection>>;
}

pub fn sections(size: [i32; 3]) -> [i32; 3] {
    size.map(|v| (v + 15) >> 4)
}

impl Grid for Clipboard {
    fn at(&self, s: [i32; 3]) -> Option<Arc<ChunkSection>> {
        let n = sections(self.size);
        let inside = (0..3).all(|i| (0..n[i]).contains(&s[i]));
        inside.then(|| self.sections[((s[1] * n[2] + s[2]) * n[0] + s[0]) as usize].clone())
    }
}

/// Decoded sections that are likely to be asked for again.
#[derive(Default)]
pub struct Decoder {
    known: Vec<([i32; 3], Option<Arc<ChunkSection>>, Box<[u16; 4096]>)>,
    next: usize,
}

impl Decoder {
    /// Index of a section, which stays valid until eight others were asked for.
    fn find(&mut self, g: &dyn Grid, s: [i32; 3]) -> usize {
        if let Some(i) = self.known.iter().position(|k| k.0 == s) {
            return i;
        }
        let i = if self.known.len() < 12 {
            self.known.push((s, None, Box::new([0; 4096])));
            self.known.len() - 1
        } else {
            self.next = (self.next + 1) % 12;
            self.next
        };
        let k = &mut self.known[i];
        (k.0, k.1) = (s, g.at(s));
        if let Some(c) = &k.1 {
            if !matches!(c.storage, SectionStorage::Uniform(_)) {
                *k.2 = c.to_dense();
            }
        }
        i
    }

    /// Copy the 16x16x16 blocks from `low` on, but only those inside `only`. Places without a section stay as they are.
    pub fn gather(&mut self, g: &dyn Grid, low: [i32; 3], only: Bounds, out: &mut [u16; 4096]) {
        let box_ = Bounds { from: low, to: low.map(|v| v + 15) }.meet(only);
        if box_.is_empty() {
            return;
        }
        let (a, b) = (box_.from.map(|v| v >> 4), box_.to.map(|v| v >> 4));
        for sy in a[1]..=b[1] {
            for sz in a[2]..=b[2] {
                for sx in a[0]..=b[0] {
                    let i = self.find(g, [sx, sy, sz]);
                    let (_, Some(section), dense) = &self.known[i] else { continue };
                    let base = [sx * 16, sy * 16, sz * 16];
                    let part = box_.meet(Bounds { from: base, to: base.map(|v| v + 15) });
                    let n = (part.to[0] - part.from[0] + 1) as usize;
                    for y in part.from[1]..=part.to[1] {
                        for z in part.from[2]..=part.to[2] {
                            let to = (((y - low[1]) << 8) | ((z - low[2]) << 4) | (part.from[0] - low[0])) as usize;
                            let from =
                                (((y - base[1]) << 8) | ((z - base[2]) << 4) | (part.from[0] - base[0])) as usize;
                            match section.storage {
                                SectionStorage::Uniform(s) => out[to..to + n].fill(s),
                                _ => out[to..to + n].copy_from_slice(&dense[from..from + n]),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The section as it is if a box of 16 blocks begins exactly where one does.
pub fn whole(g: &dyn Grid, low: [i32; 3]) -> Option<Arc<ChunkSection>> {
    (low.iter().all(|v| v & 15 == 0)).then(|| g.at(low.map(|v| v >> 4)))?
}

impl Clipboard {
    pub fn bounds(&self) -> Bounds {
        Bounds { from: [0; 3], to: self.size.map(|v| v - 1) }
    }

    /// Make one from a function that fills each section, given its lowest corner.
    pub fn build(
        size: [i32; 3],
        fill: impl Fn([i32; 3], &mut [u16; 4096]) -> Option<Arc<ChunkSection>> + Sync,
    ) -> Vec<Arc<ChunkSection>> {
        let n = sections(size);
        (0..n[0] * n[1] * n[2])
            .into_par_iter()
            .map(|i| {
                let low = [i % n[0] * 16, i / n[0] / n[2] * 16, i / n[0] % n[2] * 16];
                let mut dense = [*NOTHING; 4096];
                fill(low, &mut dense)
                    .unwrap_or_else(|| Arc::new(ChunkSection::from_dense(&dense, SectionBiomes::Uniform(0))))
            })
            .collect()
    }

    /// From blocks along x, then z, then y.
    pub fn from_blocks(size: [i32; 3], blocks: &[u16]) -> Vec<Arc<ChunkSection>> {
        let [w, _, l] = size.map(|v| v as usize);
        Self::build(size, |low, dense| {
            let n = (size[0] - low[0]).min(16) as usize;
            for y in 0..(size[1] - low[1]).min(16) as usize {
                for z in 0..(size[2] - low[2]).min(16) as usize {
                    let from = ((y + low[1] as usize) * l + z + low[2] as usize) * w + low[0] as usize;
                    dense[y << 8 | z << 4..][..n].copy_from_slice(&blocks[from..from + n]);
                }
            }
            None
        })
    }

    /// All blocks along x, then z, then y.
    pub fn blocks(&self) -> Vec<u16> {
        let [w, h, l] = self.size.map(|v| v as usize);
        let mut out = vec![0u16; w * h * l];
        let n = sections(self.size);
        out.par_chunks_mut(w * l * 16).enumerate().for_each(|(sy, layer)| {
            for sz in 0..n[2] {
                for sx in 0..n[0] {
                    let Some(dense) = self.at([sx, sy as i32, sz]).map(|s| s.to_dense()) else { continue };
                    let run = (self.size[0] - sx * 16).min(16) as usize;
                    for y in 0..layer.len() / (w * l) {
                        for z in 0..(self.size[2] - sz * 16).min(16) as usize {
                            let to = (y * l + z + sz as usize * 16) * w + sx as usize * 16;
                            layer[to..to + run].copy_from_slice(&dense[y << 8 | z << 4..][..run]);
                        }
                    }
                }
            }
        });
        out
    }

    /// `None` where nothing was copied.
    pub fn get(&self, p: [i32; 3]) -> Option<u16> {
        if !self.bounds().has(p) {
            return None;
        }
        let s = self.at(p.map(|v| v >> 4))?;
        Some(s.get((p[0] & 15) as usize, (p[1] & 15) as usize, (p[2] & 15) as usize)).filter(|s| *s != *NOTHING)
    }

    pub fn biome(&self, p: [i32; 3]) -> Option<u8> {
        let n = self.size.map(|v| (v + 3) >> 2);
        let q = p.map(|v| v >> 2);
        let inside = (0..3).all(|i| (0..n[i]).contains(&q[i]));
        self.biomes.as_ref().filter(|_| inside).map(|b| b[((q[1] * n[2] + q[2]) * n[0] + q[0]) as usize])
    }

    pub fn turned(&self, t: Turn) -> Self {
        let size = t.point(self.size).map(i32::abs);
        // The lowest corner afterwards, from the lowest corner before.
        let ends = Bounds::new([0; 3], t.point(self.size.map(|v| v - 1)));
        let back = t.back();
        let source = |p: [i32; 3]| back.point(add(p, ends.from));
        let sections = Self::build(size, |low, dense| {
            // A box of the source that has everything that goes here.
            let own = Bounds::new(source(low), source(low.map(|v| v + 15)));
            if let Some(Some(s)) =
                whole(self, own.from).map(|s| if let SectionStorage::Uniform(s) = s.storage { Some(s) } else { None })
            {
                return Some(Arc::new(ChunkSection::new_uniform(t.state(s), 0)));
            }
            let mut from = [*NOTHING; 4096];
            Decoder::default().gather(self, own.from, self.bounds(), &mut from);
            let mut states = t.states();
            let index = |p: [i32; 3]| (p[1] << 8 | p[2] << 4 | p[0]) as usize;
            let zero = sub(source(low), own.from);
            let steps = [[1, 0, 0], [0, 1, 0], [0, 0, 1]].map(|d| back.point(d));
            let (mut last, mut turned) = (*NOTHING, *NOTHING);
            for y in 0..16 {
                for z in 0..16 {
                    for x in 0..16 {
                        let p: [i32; 3] =
                            std::array::from_fn(|i| zero[i] + steps[0][i] * x + steps[1][i] * y + steps[2][i] * z);
                        let st = from[index(p)];
                        if st != last {
                            (last, turned) = (st, states(st));
                        }
                        dense[index([x, y, z])] = turned;
                    }
                }
            }
            None
        });
        let move_ = |p: [i32; 3]| sub(t.point(p), ends.from);
        let biomes = self.biomes.as_ref().map(|_| {
            let n = size.map(|v| (v + 3) >> 2);
            let one = |i: i32| {
                let q = [i % n[0] * 4, i / n[0] / n[2] * 4, i / n[0] % n[2] * 4];
                self.biome(source(std::array::from_fn(|i| q[i].min(size[i] - 1)))).unwrap_or(0)
            };
            (0..n[0] * n[1] * n[2]).map(one).collect()
        });
        let entities = self.entities.iter().map(|(p, n)| {
            // A block goes from its corner to the next one, so the middle is what turns.
            let q = t.place(p.map(|v| v - 0.5));
            (std::array::from_fn(|i| q[i] + 0.5 - f64::from(ends.from[i])), n.clone())
        });
        Self {
            size,
            offset: add(t.point(self.offset), ends.from),
            origin: self.origin,
            sections,
            nbt: self.nbt.iter().map(|(p, n)| (move_(*p), n.clone())).collect(),
            entities: entities.collect(),
            biomes,
            turn: self.turn.then(t),
        }
    }
}

/// A frozen world as a grid. Below and above it there is nothing.
impl Grid for crate::Frozen {
    fn at(&self, [x, y, z]: [i32; 3]) -> Option<Arc<ChunkSection>> {
        let i = y - (self.dim.min_y() >> 4);
        let inside = (0..self.count() as i32).contains(&i);
        inside.then(|| self.sections(atomic_world::ChunkPos::new(x, z))[i as usize].clone())
    }
}

/// The terrain of a generator.
pub struct Terrain(pub Arc<atomic_world::source::WorldSource>);

impl Grid for Terrain {
    fn at(&self, [x, y, z]: [i32; 3]) -> Option<Arc<ChunkSection>> {
        let i = usize::try_from(y - (self.0.dim.min_y() >> 4)).ok()?;
        self.0.chunk(atomic_world::ChunkPos::new(x, z)).sections.get(i).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipboard_turns_around() {
        let size = [21, 18, 35];
        let blocks: Vec<u16> = (0..21 * 18 * 35u32).map(|i| (i * 7919 % 25_000) as u16).collect();
        let nbt = [([3, 4, 5], Nbt::from("{}"))].into_iter().collect();
        let c = Clipboard {
            size,
            offset: [-3, 2, 9],
            origin: [0; 3],
            sections: Clipboard::from_blocks(size, &blocks),
            nbt,
            entities: vec![([0.5, 0.0, 0.5], "{}".into())],
            biomes: None,
            turn: Turn::SAME,
        };
        assert_eq!(c.blocks(), blocks);
        for t in [
            Turn::quarters(1, 1),
            Turn::quarters(0, 3),
            Turn::quarters(2, 1),
            Turn::mirror(0),
            Turn::mirror(1).then(Turn::quarters(1, 2)),
        ] {
            let d = c.turned(t);
            let from = add(d.offset, [0; 3]);
            for p in [[0, 0, 0], [20, 17, 34], [3, 4, 5], [16, 1, 33]] {
                // Seen from who copied it, everything went where the turn says.
                let there = sub(t.point(add(p, c.offset)), from);
                let was = blocks[((p[1] * 35 + p[2]) * 21 + p[0]) as usize];
                assert_eq!(d.get(there), Some(t.state(was)).filter(|s| *s != *NOTHING), "{t:?} {p:?}");
            }
            assert!(d.nbt.contains_key(&sub(t.point(add([3, 4, 5], c.offset)), from)));
            let back = d.turned(t.back());
            assert_eq!((back.size, back.offset, &back.nbt), (c.size, c.offset, &c.nbt));
            assert_eq!(back.entities[0].0, [0.5, 0.0, 0.5]);
        }
    }
}
