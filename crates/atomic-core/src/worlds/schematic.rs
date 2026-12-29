//! Buildings from files: `.schem` of Sponge and WorldEdit (versions 1 to 3), `.litematic`, `.schematic` of MCEdit from
//! before 1.13, and `.nbt` of structure blocks. What a file is follows from what is in it, not from its name.

use super::legacy::{self, FLATTENED, NOW};
use crate::vanilla::nbt::{Compound, Tag, read_payload, to_snbt};
use atomic_protocol::types::{BlockPos, PacketReader};
use atomic_world::section::SectionBiomes;
use atomic_world::world_map::{self, MapWriter, RawChunk};
use atomic_world::worldgen::proto::{ProtoBlockEntity, ProtoEntity};
use atomic_world::{ChunkPos, DimensionKind, blocks};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

/// 512 MB of memory while one is read.
const MOST_BLOCKS: i64 = 256 << 20;
const MOST_BYTES: u64 = 2 << 30;

/// Endings of files that can be one.
pub const ENDINGS: [&str; 4] = ["schem", "schematic", "litematic", "nbt"];

enum Biomes {
    None,
    /// One for each column.
    Columns(Vec<u8>),
    /// One for each block.
    Blocks(Vec<u8>),
}

/// A building, from its lowest corner on.
pub struct Schematic {
    /// What sort of a file it was.
    pub form: &'static str,
    /// To the east, up, and to the south.
    pub size: [i32; 3],
    /// `(y * length + z) * width + x`
    pub(crate) states: Vec<u16>,
    biomes: Biomes,
    pub(crate) block_entities: Vec<([i32; 3], Compound)>,
    pub(crate) entities: Vec<([f64; 3], Compound)>,
    /// The lowest corner, as seen from who copied it.
    pub(crate) offset: Option<[i32; 3]>,
    /// Blocks this version does not have, and how many of them were left out.
    pub unknown: BTreeMap<String, usize>,
}

/// Read NBT from a file, packed in any way.
pub fn read_nbt(path: &Path) -> Result<Compound, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    let bytes = unpacked(&raw).map_err(|_| "it is packed in a way nobody can read, or there is a part missing")?;
    root(&bytes).ok_or_else(|| "it is no NBT, or there is a part missing".into())
}

pub fn unpacked(raw: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    match raw {
        [0x1f, 0x8b, ..] => flate2::read::MultiGzDecoder::new(raw).take(MOST_BYTES).read_to_end(&mut out)?,
        [0x78, ..] => flate2::read::ZlibDecoder::new(raw).take(MOST_BYTES).read_to_end(&mut out)?,
        _ => return Ok(raw.to_vec()),
    };
    Ok(out)
}

/// The compound at the root, whose name does not matter.
pub fn root(bytes: &[u8]) -> Option<Compound> {
    let mut r = PacketReader::new(bytes);
    if r.read_u8().ok()? != 10 {
        return None;
    }
    let name = r.read_u16().ok()?;
    r.read_bytes(usize::from(name)).ok()?;
    match read_payload(10, &mut r)? {
        Tag::Compound(c) => Some(c),
        _ => None,
    }
}

fn number(c: &Compound, key: &str) -> Option<i32> {
    c.get(key).and_then(Tag::as_f64).map(|v| v as i32)
}

fn list<'a>(c: &'a Compound, key: &str) -> &'a [Tag] {
    match c.get(key) {
        Some(Tag::List(l)) => l,
        _ => &[],
    }
}

fn compound<'a>(c: &'a Compound, key: &str) -> Option<&'a Compound> {
    c.get(key).and_then(Tag::as_compound)
}

fn ints(t: Option<&Tag>) -> Option<[i32; 3]> {
    match t? {
        Tag::IntArray(a) => <[i32; 3]>::try_from(a.as_slice()).ok(),
        Tag::List(l) if l.len() == 3 => Some([l[0].as_f64()? as i32, l[1].as_f64()? as i32, l[2].as_f64()? as i32]),
        _ => None,
    }
}

fn doubles(t: Option<&Tag>) -> Option<[f64; 3]> {
    match t? {
        Tag::List(l) if l.len() == 3 => Some([l[0].as_f64()?, l[1].as_f64()?, l[2].as_f64()?]),
        _ => None,
    }
}

/// `x`, `y` and `z` of a compound
fn xyz(c: Option<&Compound>) -> Option<[i32; 3]> {
    let c = c?;
    Some([number(c, "x")?, number(c, "y")?, number(c, "z")?])
}

/// Numbers of seven bits and a sign that more follow.
struct Varints<'a>(std::slice::Iter<'a, i8>);

impl Iterator for Varints<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let (mut value, mut shift) = (0u32, 0);
        loop {
            let b = *self.0.next()? as u8;
            value |= u32::from(b & 0x7F).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
        }
    }
}

/// `oak_log[axis=y]: 3` turned around
fn palette_of(c: &Compound) -> Vec<&str> {
    let most = c.0.iter().filter_map(|(_, v)| v.as_f64()).fold(0.0, f64::max) as usize;
    let mut out = vec![""; most.min(1 << 20) + 1];
    for (name, v) in &c.0 {
        if let Some(slot) = v.as_f64().and_then(|v| out.get_mut(v as usize)) {
            *slot = name;
        }
    }
    out
}

impl Schematic {
    fn empty(form: &'static str, size: [i32; 3]) -> Result<Self, String> {
        let volume = size.iter().map(|s| i64::from(*s)).product::<i64>();
        if size.iter().any(|s| *s <= 0) {
            return Err("there is nothing in it".into());
        }
        if volume > MOST_BLOCKS || size.iter().any(|s| *s > 60_000) {
            return Err(format!("{} x {} x {} blocks are too many. {} Million is the limit", size[0], size[1], size[2], MOST_BLOCKS >> 20));
        }
        let states = vec![blocks::AIR; volume as usize];
        Ok(Self { form, size, states, biomes: Biomes::None, block_entities: Vec::new(), entities: Vec::new(), offset: None, unknown: BTreeMap::new() })
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        Self::parse(&read_nbt(path)?)
    }

    /// Where nothing was copied, there is `structure_void`.
    pub(crate) fn with_gaps(path: &Path) -> Result<Self, String> {
        Self::parse_all(&read_nbt(path)?)
    }

    /// The biome of a block, if there are any.
    pub(crate) fn biome(&self, p: [i32; 3]) -> Option<u8> {
        match &self.biomes {
            Biomes::None => None,
            Biomes::Columns(l) => l.get((p[2] * self.size[0] + p[0]) as usize).copied(),
            Biomes::Blocks(l) => l.get(self.index(p)?).copied(),
        }
    }

    pub fn parse(nbt: &Compound) -> Result<Self, String> {
        let mut s = Self::parse_all(nbt)?;
        let void = atomic_data::default_state_by_name("structure_void");
        s.states.iter_mut().filter(|s| Some(**s) == void).for_each(|s| *s = blocks::AIR);
        Ok(s)
    }

    fn parse_all(nbt: &Compound) -> Result<Self, String> {
        // Version 3 of Sponge has everything one level deeper.
        let nbt = compound(nbt, "Schematic").unwrap_or(nbt);
        if nbt.get("Regions").is_some() {
            Self::litematic(nbt)
        } else if matches!(nbt.get("Blocks"), Some(Tag::ByteArray(_))) {
            Self::mcedit(nbt)
        } else if nbt.get("BlockData").is_some() || compound(nbt, "Blocks").is_some() {
            Self::sponge(nbt)
        } else if nbt.get("size").is_some() && nbt.get("blocks").is_some() {
            Self::structure(nbt)
        } else {
            Err("it is no schematic. There are .schem, .schematic, .litematic and .nbt of structure blocks".into())
        }
    }

    fn index(&self, [x, y, z]: [i32; 3]) -> Option<usize> {
        let [w, h, l] = self.size;
        let inside = (0..w).contains(&x) && (0..h).contains(&y) && (0..l).contains(&z);
        inside.then(|| (y as usize * l as usize + z as usize) * w as usize + x as usize)
    }

    fn at(&self, p: [i32; 3]) -> u16 {
        self.index(p).map_or(blocks::AIR, |i| self.states[i])
    }

    /// Every state of a palette, with those there are none of any more as air. `count` is told how many blocks follow.
    fn palette(&mut self, all: impl Iterator<Item = Result<u16, String>>) -> Vec<(u16, Option<String>)> {
        all.map(|s| match s {
            Ok(s) => (s, None),
            Err(name) => (blocks::AIR, Some(name)),
        })
        .collect()
    }

    fn put(&mut self, i: usize, (state, unknown): &(u16, Option<String>)) {
        self.states[i] = *state;
        if let Some(name) = unknown {
            *self.unknown.entry(name.clone()).or_default() += 1;
        }
    }

    fn sponge(nbt: &Compound) -> Result<Self, String> {
        let side = |k: &str| number(nbt, k).map(|v| v & 0xFFFF).ok_or(format!("{k} is missing"));
        let mut s = Self::empty(".schem", [side("Width")?, side("Height")?, side("Length")?])?;
        let form = number(nbt, "Version").unwrap_or(1);
        let old = compound(nbt, "Metadata").and_then(|m| Some([number(m, "WEOffsetX")?, number(m, "WEOffsetY")?, number(m, "WEOffsetZ")?]));
        s.offset = if form >= 3 { ints(nbt.get("Offset")) } else { old };
        // Version 1 had none, and was made for 1.13.
        let version = number(nbt, "DataVersion").unwrap_or(FLATTENED);
        let deep = compound(nbt, "Blocks");
        let (palette, data, entities) = match deep {
            Some(b) => (compound(b, "Palette"), b.get("Data"), list(b, "BlockEntities")),
            None => {
                let l = list(nbt, "BlockEntities");
                (compound(nbt, "Palette"), nbt.get("BlockData"), if l.is_empty() { list(nbt, "TileEntities") } else { l })
            }
        };
        let palette = palette.ok_or("the palette is missing")?;
        let names = palette_of(palette);
        let palette = s.palette(names.iter().map(|n| if n.is_empty() { Ok(blocks::AIR) } else { legacy::written(n, version).ok_or(n.to_string()) }));
        let Some(Tag::ByteArray(data)) = data else { return Err("the blocks are missing".into()) };
        let mut numbers = Varints(data.iter());
        for i in 0..s.states.len() {
            let n = numbers.next().ok_or("there are fewer blocks than it says")?;
            let state = palette.get(n as usize).ok_or("a block is not in the palette")?;
            s.put(i, state);
        }
        let split = |t: &Tag, inline: &[&str]| -> Option<(Tag, Compound)> {
            let c = t.as_compound()?;
            let mut data = match compound(c, "Data") {
                Some(d) => d.clone(),
                None => {
                    let mut d = c.clone();
                    inline.iter().for_each(|k| drop(d.remove(k)));
                    d
                }
            };
            data.put("id", c.get("Id").or(c.get("id"))?.clone());
            Some((c.get("Pos")?.clone(), data))
        };
        for (pos, mut data) in entities.iter().filter_map(|t| split(t, &["Id", "Pos", "ContentVersion"])) {
            legacy::block_entity(&mut data, version);
            s.block_entities.extend(ints(Some(&pos)).map(|p| (p, data)));
        }
        let offset = ints(nbt.get("Offset")).unwrap_or_default().map(f64::from);
        for (pos, mut data) in list(nbt, "Entities").iter().filter_map(|t| split(t, &["Id", "Pos", "ContentVersion"])) {
            let Some(p) = doubles(Some(&pos)) else { continue };
            // Version 2 has the places of the world it was copied from.
            let near = [p[0] - offset[0], p[1] - offset[1], p[2] - offset[2]];
            let first = if form < 3 { near } else { p };
            let place = if s.holds(first) { first } else if s.holds(p) { p } else { near };
            legacy::entity(&mut data, version);
            s.add_entity(place, data);
        }
        let biomes = |palette: Option<&Compound>, data: Option<&Tag>| -> Option<Vec<u8>> {
            let palette: Vec<u8> = palette_of(palette?).iter().map(|n| world_map::biome_by_name(n).unwrap_or(0)).collect();
            let Some(Tag::ByteArray(data)) = data else { return None };
            Some(Varints(data.iter()).map(|n| palette.get(n as usize).copied().unwrap_or(0)).collect())
        };
        let columns = s.size[0] as usize * s.size[2] as usize;
        if let Some(b) = compound(nbt, "Biomes").and_then(|b| biomes(compound(b, "Palette"), b.get("Data"))).filter(|b| b.len() == s.states.len()) {
            s.biomes = Biomes::Blocks(b);
        } else if let Some(b) = biomes(compound(nbt, "BiomePalette"), nbt.get("BiomeData")).filter(|b| b.len() == columns) {
            s.biomes = Biomes::Columns(b);
        }
        Ok(s)
    }

    fn litematic(nbt: &Compound) -> Result<Self, String> {
        struct Region<'a> {
            nbt: &'a Compound,
            /// The corner it was begun at, and the lowest one.
            begin: [i32; 3],
            low: [i32; 3],
            size: [i32; 3],
        }
        let version = number(nbt, "MinecraftDataVersion").unwrap_or(FLATTENED);
        let mut regions = Vec::new();
        for (name, r) in &compound(nbt, "Regions").ok_or("the regions are missing")?.0 {
            let c = r.as_compound().ok_or("a region is empty")?;
            let (Some(begin), Some(size)) = (xyz(compound(c, "Position")), xyz(compound(c, "Size"))) else {
                return Err(format!("the region {name:?} has no size"));
            };
            let low = std::array::from_fn(|i| if size[i] < 0 { begin[i] + size[i] + 1 } else { begin[i] });
            regions.push(Region { nbt: c, begin, low, size: size.map(i32::abs) });
        }
        let low: [i32; 3] = std::array::from_fn(|i| regions.iter().map(|r| r.low[i]).min().unwrap_or(0));
        let high: [i32; 3] = std::array::from_fn(|i| regions.iter().map(|r| r.low[i].saturating_add(r.size[i])).max().unwrap_or(0));
        let mut s = Self::empty(".litematic", std::array::from_fn(|i| high[i].saturating_sub(low[i])))?;
        for r in &regions {
            let palette = list(r.nbt, "BlockStatePalette");
            let palette = s.palette(palette.iter().map(|t| legacy::from_palette(t, version)));
            let Some(Tag::LongArray(data)) = r.nbt.get("BlockStates") else { return Err("the blocks are missing".into()) };
            let bits = (usize::BITS - palette.len().saturating_sub(1).leading_zeros()).max(2) as usize;
            let mask = (1u64 << bits) - 1;
            let from: [i32; 3] = std::array::from_fn(|i| r.low[i] - low[i]);
            let [w, h, l] = r.size;
            let mut bit = 0usize;
            for y in 0..h {
                for z in 0..l {
                    for x in 0..w {
                        // A number may begin in one long and end in the next.
                        let (word, shift) = (bit >> 6, bit & 63);
                        bit += bits;
                        let first = *data.get(word).ok_or("there are fewer blocks than it says")? as u64;
                        let mut n = first >> shift;
                        if shift + bits > 64 {
                            n |= (*data.get(word + 1).ok_or("there are fewer blocks than it says")? as u64) << (64 - shift);
                        }
                        let state = palette.get((n & mask) as usize).ok_or("a block is not in the palette")?;
                        // Where regions overlap, air does not take anything away.
                        if let Some(i) = s.index([from[0] + x, from[1] + y, from[2] + z]).filter(|_| state.0 != blocks::AIR || state.1.is_some()) {
                            s.put(i, state);
                        }
                    }
                }
            }
            for c in list(r.nbt, "TileEntities").iter().filter_map(Tag::as_compound) {
                let Some(p) = xyz(Some(c)) else { continue };
                let mut data = c.clone();
                legacy::block_entity(&mut data, version);
                s.block_entities.push((std::array::from_fn(|i| p[i] + from[i]), data));
            }
            for c in list(r.nbt, "Entities").iter().filter_map(Tag::as_compound) {
                let Some(p) = doubles(c.get("Pos")) else { continue };
                let mut data = c.clone();
                legacy::entity(&mut data, version);
                s.add_entity(std::array::from_fn(|i| p[i] + f64::from(r.begin[i] - low[i])), data);
            }
        }
        Ok(s)
    }

    fn structure(nbt: &Compound) -> Result<Self, String> {
        let mut s = Self::empty(".nbt", ints(nbt.get("size")).ok_or("the size is missing")?)?;
        let version = number(nbt, "DataVersion").unwrap_or(NOW);
        let palette = match list(nbt, "palettes").first() {
            Some(Tag::List(first)) => first.as_slice(),
            _ => list(nbt, "palette"),
        };
        let palette = s.palette(palette.iter().map(|t| legacy::from_palette(t, version)));
        for b in list(nbt, "blocks").iter().filter_map(Tag::as_compound) {
            let (Some(p), Some(state)) = (ints(b.get("pos")), number(b, "state").and_then(|n| palette.get(n as usize))) else { continue };
            let Some(i) = s.index(p) else { continue };
            s.put(i, state);
            if let Some(data) = compound(b, "nbt") {
                let mut data = data.clone();
                legacy::block_entity(&mut data, version);
                s.block_entities.push((p, data));
            }
        }
        for e in list(nbt, "entities").iter().filter_map(Tag::as_compound) {
            if let (Some(p), Some(data)) = (doubles(e.get("pos")), compound(e, "nbt")) {
                let mut data = data.clone();
                legacy::entity(&mut data, version);
                s.add_entity(p, data);
            }
        }
        Ok(s)
    }

    fn mcedit(nbt: &Compound) -> Result<Self, String> {
        let side = |k: &str| number(nbt, k).map(|v| v & 0xFFFF).ok_or(format!("{k} is missing"));
        let mut s = Self::empty(".schematic", [side("Width")?, side("Height")?, side("Length")?])?;
        s.offset = number(nbt, "WEOffsetX").and_then(|x| Some([x, number(nbt, "WEOffsetY")?, number(nbt, "WEOffsetZ")?]));
        if nbt.get("Materials").and_then(Tag::as_str).is_some_and(|m| m == "Pocket" || m == "Classic") {
            return Err("it is not from the Java Edition".into());
        }
        let bytes = |k: &str| match nbt.get(k) {
            Some(Tag::ByteArray(b)) => b.as_slice(),
            _ => &[],
        };
        let (ids, data, more) = (bytes("Blocks"), bytes("Data"), bytes("AddBlocks"));
        if ids.len() < s.states.len() || data.len() < s.states.len() {
            return Err("there are fewer blocks than it says".into());
        }
        for i in 0..s.states.len() {
            let high = more.get(i >> 1).map_or(0, |b| if i & 1 == 0 { *b as u8 & 15 } else { *b as u8 >> 4 });
            let (id, data) = (u16::from(ids[i] as u8) | u16::from(high) << 8, data[i] as u8 & 15);
            let state = legacy::numbered(id, data);
            s.states[i] = state;
            if state == blocks::AIR && id != 0 {
                *s.unknown.entry(format!("number {id}")).or_default() += 1;
            }
        }
        for c in list(nbt, "TileEntities").iter().filter_map(Tag::as_compound) {
            let Some(p) = xyz(Some(c)) else { continue };
            if let Some(i) = s.index(p) {
                s.states[i] = legacy::with_data(s.states[i], c);
                let mut data = c.clone();
                legacy::block_entity(&mut data, 0);
                s.block_entities.push((p, data));
            }
        }
        for c in list(nbt, "Entities").iter().filter_map(Tag::as_compound) {
            if let Some(p) = doubles(c.get("Pos")).filter(|p| s.holds(*p)) {
                let mut data = c.clone();
                legacy::entity(&mut data, 0);
                s.add_entity(p, data);
            }
        }
        s.connect();
        Ok(s)
    }

    /// Before 1.13, fences, panes, stairs and doors did not say what they look like next to others.
    fn connect(&mut self) {
        let [w, h, l] = self.size;
        let each = |f: &mut dyn FnMut([i32; 3])| (0..h).for_each(|y| (0..l).for_each(|z| (0..w).for_each(|x| f([x, y, z]))));
        each(&mut |p| {
            let (lower, above) = (self.at(p), [p[0], p[1] + 1, p[2]]);
            let upper = self.at(above);
            let half = |s: u16| atomic_data::block_state::get_property(s, "half");
            if legacy::is_door(lower) && legacy::is_door(upper) && half(lower) == Some("lower") && half(upper) == Some("upper") {
                let (a, b) = legacy::whole_door(lower, upper);
                if let (Some(i), Some(j)) = (self.index(p), self.index(above)) {
                    (self.states[i], self.states[j]) = (a, b);
                }
            }
        });
        // Walls look at what the first round made of the others.
        for _ in 0..2 {
            let mut new = Vec::new();
            each(&mut |p| {
                let old = self.at(p);
                if !world_map::connects(old) {
                    return;
                }
                let get = |q: BlockPos| self.at([q.x, q.y, q.z]);
                let state = world_map::connected(DimensionKind::Overworld, &get, BlockPos::new(p[0], p[1], p[2]), old);
                if state != old {
                    new.extend(self.index(p).map(|i| (i, state)));
                }
            });
            new.into_iter().for_each(|(i, state)| self.states[i] = state);
        }
    }

    fn holds(&self, p: [f64; 3]) -> bool {
        p.iter().zip(self.size).all(|(v, s)| (-1.0..=f64::from(s) + 1.0).contains(v))
    }

    fn add_entity(&mut self, at: [f64; 3], mut data: Compound) {
        let Some(id) = data.get("id").and_then(Tag::as_str) else { return };
        let name = id.trim_start_matches("minecraft:").to_string();
        if atomic_data::entity_id_by_name(&name).is_none() || name == "player" || !self.holds(at) {
            return;
        }
        // Where it hangs is told anew when it is placed.
        if data.get("block_pos").is_some() {
            data.put("block_pos", Tag::IntArray(at.iter().map(|v| v.floor() as i32).collect()));
        }
        self.entities.push((at, data));
    }

    pub fn entities(&self) -> usize {
        self.entities.len()
    }

    /// Where its lowest corner goes: around the middle of the World, and on the height people build at if it fits.
    pub fn corner(&self, kind: DimensionKind) -> Result<[i32; 3], String> {
        let [w, h, l] = self.size;
        if h > kind.height() {
            return Err(format!("it is {h} blocks high, and a World has room for {}", kind.height()));
        }
        Ok([-(w / 2), 64.min(kind.max_y() + 1 - h), -(l / 2)])
    }

    /// Write it as the terrain of a World.
    pub fn write_map(&self, kind: DimensionKind, corner: [i32; 3], path: &Path) -> Result<usize, String> {
        let [w, _, l] = self.size;
        let (a, b) = (ChunkPos::from_block(corner[0], corner[2]), ChunkPos::from_block(corner[0] + w - 1, corner[2] + l - 1));
        let all: Vec<ChunkPos> = (a.x..=b.x).flat_map(|x| (a.z..=b.z).map(move |z| ChunkPos::new(x, z))).collect();
        let mut chunks: FxHashMap<ChunkPos, RawChunk> = all.par_iter().map(|c| (*c, self.chunk(kind, corner, *c))).collect();
        for (p, data) in &self.block_entities {
            if crate::vanilla::cmd_world::default_block_entity(self.at(*p)).is_some() {
                let pos = BlockPos::new(p[0] + corner[0], p[1] + corner[1], p[2] + corner[2]);
                let id = data.get("id").and_then(Tag::as_str).unwrap_or("").to_string();
                if let Some(c) = chunks.get_mut(&ChunkPos::from_block(pos.x, pos.z)) {
                    c.block_entities.push(ProtoBlockEntity { pos, id, nbt: to_snbt(&Tag::Compound(data.clone())) });
                }
            }
        }
        for (p, data) in &self.entities {
            let at: [f64; 3] = std::array::from_fn(|i| p[i] + f64::from(corner[i]));
            let mut data = data.clone();
            legacy::attached(&mut data, corner);
            let id = data.get("id").and_then(Tag::as_str).unwrap_or("").to_string();
            // Somebody at the very edge stands in the last chunk.
            let c = ChunkPos::new((at[0].floor() as i32 >> 4).clamp(a.x, b.x), (at[2].floor() as i32 >> 4).clamp(a.z, b.z));
            if let Some(c) = chunks.get_mut(&c) {
                c.entities.push(ProtoEntity { pos: at, id, nbt: to_snbt(&Tag::Compound(data)) });
            }
        }
        write_chunks(kind, &all, &|c| chunks.get(&c), path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(all.len())
    }

    fn chunk(&self, kind: DimensionKind, corner: [i32; 3], c: ChunkPos) -> RawChunk {
        let nothing = world_map::no_section();
        let section = |i: usize| {
            let low = [c.x * 16, kind.min_y() + i as i32 * 16, c.z * 16];
            if low[1] + 16 <= corner[1] || low[1] >= corner[1] + self.size[1] {
                return nothing.clone();
            }
            let mut dense = [blocks::AIR; 4096];
            for (k, slot) in dense.iter_mut().enumerate() {
                let p = [low[0] + (k & 15) as i32 - corner[0], low[1] + (k >> 8) as i32 - corner[1], low[2] + (k >> 4 & 15) as i32 - corner[2]];
                *slot = self.at(p);
            }
            let quart = |q: usize| {
                let p = [
                    (low[0] + (q & 3) as i32 * 4 - corner[0]).clamp(0, self.size[0] - 1),
                    (low[1] + (q >> 4) as i32 * 4 - corner[1]).clamp(0, self.size[1] - 1),
                    (low[2] + (q >> 2 & 3) as i32 * 4 - corner[2]).clamp(0, self.size[2] - 1),
                ];
                match &self.biomes {
                    Biomes::None => 0,
                    Biomes::Columns(b) => b[p[2] as usize * self.size[0] as usize + p[0] as usize],
                    Biomes::Blocks(b) => self.index(p).map_or(0, |i| b[i]),
                }
            };
            let biomes = match self.biomes {
                Biomes::None => world_map::void(),
                _ => SectionBiomes::from_quarts(&std::array::from_fn(quart)),
            };
            world_map::section(&dense, biomes)
        };
        RawChunk { sections: (0..kind.num_sections()).map(section).collect(), ..RawChunk::default() }
    }
}

/// Work out the light of chunks and write them. Whatever is not there is empty.
pub fn write_chunks<'a>(
    kind: DimensionKind, all: &[ChunkPos], chunk: &(dyn Fn(ChunkPos) -> Option<&'a RawChunk> + Sync), path: &Path,
) -> std::io::Result<()> {
    let mut out = MapWriter::create(path)?;
    write_into(&mut out, kind, all, chunk)?;
    out.finish()
}

pub fn write_into<'a>(
    out: &mut MapWriter, kind: DimensionKind, all: &[ChunkPos], chunk: &(dyn Fn(ChunkPos) -> Option<&'a RawChunk> + Sync),
) -> std::io::Result<()> {
    let nothing = vec![world_map::no_section(); kind.num_sections()];
    for some in all.chunks(512) {
        let one = |c: &ChunkPos| {
            let near = std::array::from_fn(|i| {
                let n = ChunkPos::new(c.x + (i / 3) as i32 - 1, c.z + (i % 3) as i32 - 1);
                chunk(n).map_or(nothing.as_slice(), |c| c.sections.as_slice())
            });
            chunk(*c).map(|raw| (*c, world_map::finish(kind, raw, &near)))
        };
        let packed: Vec<_> = some.par_iter().filter_map(one).collect();
        for (c, bytes) in packed {
            out.add(c, &bytes)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::nbt::{encode_root, parse_snbt_compound};
    use atomic_data::block_state::state_to_string;

    fn show(s: &Schematic, p: [i32; 3]) -> String {
        state_to_string(s.at(p)).trim_start_matches("minecraft:").to_string()
    }

    fn parse(snbt: &str) -> Result<Schematic, String> {
        Schematic::parse(&parse_snbt_compound(snbt).unwrap())
    }

    #[test]
    fn all_versions_of_sponge() {
        // Two wide, one high, two long: stone, chest, unknown, grass
        let old = r#"{Version:2,DataVersion:2586,Width:2s,Height:1s,Length:2s,Offset:[I;100,64,-7],
            Palette:{"minecraft:stone":0,"minecraft:chest[facing=west,type=single,waterlogged=false]":1,"mod:thing":2,"minecraft:grass":130},
            BlockData:[B;0b,1b,2b,-126b,1b],
            BlockEntities:[{Id:"minecraft:chest",Pos:[I;1,0,0],Items:[{Slot:0b,id:"minecraft:diamond",Count:5b}]}],
            Entities:[{Id:"minecraft:pig",Pos:[100.5d,64.0d,-6.5d]}],
            BiomePalette:{"minecraft:desert":0},BiomeData:[B;0b,0b,0b,0b]}"#;
        let s = parse(old).unwrap();
        assert_eq!((s.size, s.form), ([2, 1, 2], ".schem"));
        assert_eq!([show(&s, [0, 0, 0]), show(&s, [0, 0, 1]), show(&s, [1, 0, 1])], ["stone", "air", "short_grass"]);
        assert!(show(&s, [1, 0, 0]).starts_with("chest[facing=west"));
        assert_eq!(s.unknown, BTreeMap::from([("mod:thing".to_string(), 1)]));
        assert!(to_snbt(&Tag::Compound(s.block_entities[0].1.clone())).contains("count: 5"));
        assert_eq!(s.entities[0].0, [0.5, 0.0, 0.5]);
        assert!(matches!(&s.biomes, Biomes::Columns(b) if b.len() == 4 && b[0] == world_map::biome_by_name("desert").unwrap()));

        let new = r#"{Schematic:{Version:3,DataVersion:4440,Width:1s,Height:2s,Length:1s,Offset:[I;5,5,5],
            Blocks:{Palette:{"minecraft:oak_sign[rotation=3]":0,"minecraft:air":1},Data:[B;0b,1b],
                BlockEntities:[{Id:"minecraft:sign",Pos:[I;0,0,0],Data:{is_waxed:1b}}]},
            Biomes:{Palette:{"minecraft:plains":0,"minecraft:taiga":1},Data:[B;0b,1b]},
            Entities:[{Id:"minecraft:cow",Pos:[0.5d,1.0d,0.5d],Data:{Age:3}}]}}"#;
        let s = parse(new).unwrap();
        assert!(show(&s, [0, 0, 0]).starts_with("oak_sign[rotation=3"));
        let sign = &s.block_entities[0].1;
        assert_eq!((sign.get("is_waxed"), sign.get("id").and_then(Tag::as_str)), (Some(&Tag::Byte(1)), Some("minecraft:sign")));
        assert_eq!((s.entities[0].0, s.entities.len()), ([0.5, 1.0, 0.5], 1));
        assert!(matches!(&s.biomes, Biomes::Blocks(b) if b[1] == world_map::biome_by_name("taiga").unwrap()));
        assert!(parse(&old.replace("[B;0b,1b,2b,-126b,1b]", "[B;0b,1b]")).is_err_and(|e| e.contains("fewer blocks")));
        assert!(parse(&old.replace("Width:2s", "Width:0s")).is_err());
    }

    #[test]
    fn regions_of_litematica() {
        // Three states take two bits. The second region goes to the west and overlaps with air.
        let s = parse(
            r#"{MinecraftDataVersion:3955,Regions:{
                a:{Position:{x:0,y:0,z:0},Size:{x:3,y:1,z:1},BlockStatePalette:[{Name:"minecraft:air"},{Name:"minecraft:stone"},{Name:"minecraft:oak_log",Properties:{axis:"x"}}],
                    BlockStates:[L;25L],TileEntities:[],Entities:[{id:"minecraft:pig",Pos:[1.5d,0.0d,0.5d]}]},
                b:{Position:{x:0,y:1,z:0},Size:{x:-2,y:-2,z:1},BlockStatePalette:[{Name:"minecraft:air"},{Name:"minecraft:dirt"}],
                    BlockStates:[L;17L],TileEntities:[],Entities:[]}}}"#,
        )
        .unwrap();
        assert_eq!(s.size, [4, 2, 1]);
        let row = |y: i32| (0..4).map(|x| show(&s, [x, y, 0])).collect::<Vec<_>>();
        // The first of the second region is at x -1, y 0; its third one above it.
        assert_eq!(row(0), ["dirt", "stone", "oak_log[axis=x]", "stone"]);
        assert_eq!(row(1), ["dirt", "air", "air", "air"]);
        assert_eq!(s.entities[0].0, [2.5, 0.0, 0.5]);
    }

    #[test]
    fn numbers_that_go_over_the_edge_of_a_long() {
        let palette: String = (0..17).map(|i| format!("{{Name:\"minecraft:light\",Properties:{{level:\"{}\"}}}},", i % 16)).collect();
        // Five bits each: the 13th begins at bit 60.
        let mut longs = [0u64; 2];
        for i in 0..20usize {
            let (v, bit) = ((i as u64 * 7) % 16, i * 5);
            longs[bit >> 6] |= v << (bit & 63);
            if (bit & 63) + 5 > 64 {
                longs[(bit >> 6) + 1] |= v >> (64 - (bit & 63));
            }
        }
        let s = parse(&format!(
            "{{MinecraftDataVersion:4440,Regions:{{r:{{Position:{{x:0,y:0,z:0}},Size:{{x:20,y:1,z:1}},BlockStatePalette:[{}],BlockStates:[L;{}L,{}L]}}}}}}",
            palette.trim_end_matches(','), longs[0] as i64, longs[1] as i64
        ))
        .unwrap();
        for i in 0..20 {
            assert!(show(&s, [i, 0, 0]).contains(&format!("level={},", i * 7 % 16)), "{i}: {}", show(&s, [i, 0, 0]));
        }
    }

    #[test]
    fn structures_and_old_schematics() {
        let s = parse(
            r#"{DataVersion:3465,size:[2,1,1],palette:[{Name:"minecraft:stone"},{Name:"minecraft:structure_void"}],
                blocks:[{pos:[0,0,0],state:0},{pos:[1,0,0],state:1}],entities:[]}"#,
        )
        .unwrap();
        assert_eq!([show(&s, [0, 0, 0]), show(&s, [1, 0, 0])], ["stone", "air"]);

        // A fence between stone and another fence, a door, a red bed and something nobody knows
        let s = parse(
            r#"{Materials:"Alpha",Width:4s,Height:2s,Length:1s,Blocks:[B;1b,85b,85b,64b,0b,26b,-2b,64b],Data:[B;0b,0b,0b,5b,0b,0b,0b,9b],
                TileEntities:[{id:"Bed",x:1,y:1,z:0,color:14}]}"#,
        )
        .unwrap();
        assert_eq!(show(&s, [1, 0, 0]), "oak_fence[east=true,north=false,south=false,waterlogged=false,west=true]");
        assert!(show(&s, [3, 0, 0]).contains("hinge=right") && show(&s, [3, 1, 0]).contains("open=true"));
        assert!(show(&s, [1, 1, 0]).starts_with("red_bed["));
        assert_eq!(s.unknown.keys().collect::<Vec<_>>(), ["number 254"]);
        assert!(parse("{a:1}").is_err_and(|e| e.contains("no schematic")));
    }

    #[test]
    fn a_building_becomes_terrain() {
        let nbt = parse_snbt_compound(
            r#"{Version:2,DataVersion:4440,Width:40s,Height:1s,Length:1s,Palette:{"minecraft:stone":0},BlockData:[B;0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b,0b],
                Entities:[{Id:"minecraft:pig",Pos:[3.5d,0.0d,0.5d]}]}"#,
        )
        .unwrap();
        let dir = std::env::temp_dir().join(format!("atomic-schem-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("line.schem");
        // Packed like the real ones
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut z, &encode_root(&nbt)).unwrap();
        std::fs::write(&file, z.finish().unwrap()).unwrap();
        let s = Schematic::read(&file).unwrap();
        let corner = s.corner(DimensionKind::Overworld).unwrap();
        assert_eq!(corner, [-20, 64, 0]);
        let chunks = s.write_map(DimensionKind::Overworld, corner, &dir.join("overworld.map")).unwrap();
        assert_eq!(chunks, 4);
        let map = atomic_world::world_map::WorldMap::open(&dir.join("overworld.map")).unwrap();
        let source = atomic_world::source::WorldSource::with_map(DimensionKind::Overworld, 0, atomic_world::source::LevelType::Empty, map);
        let stone = atomic_data::default_state_by_name("stone").unwrap();
        let count = (-40..40).filter(|x| source.block(BlockPos::new(*x, 64, 0)) == stone).count();
        assert_eq!(count, 40);
        assert_eq!(source.chunk(ChunkPos::new(-2, 0)).entities[0].pos, [-16.5, 64.0, 0.5]);
        assert!(Schematic::read(&dir.join("none.schem")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
