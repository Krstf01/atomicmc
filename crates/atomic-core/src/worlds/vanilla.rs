//! Worlds of vanilla and of servers like Paper, from their region files. The folder they are in stays as it is.

use super::config::{Spot, WorldConfig};
use super::legacy::{self, CHUNKS_OF_TODAY, NOW};
use super::load::MAPS;
use super::save::WorldSave;
use super::schematic::{read_nbt, root, unpacked, write_into};
use crate::vanilla::gamerules::{GameRules, RULES};
use crate::vanilla::nbt::{Compound, Tag, to_snbt};
use crate::vanilla::server_state::Border;
use atomic_protocol::types::BlockPos;
use atomic_world::section::SectionBiomes;
use atomic_world::source::LevelType;
use atomic_world::world_map::{self, MapWriter, RawChunk};
use atomic_world::worldgen::proto::{ProtoBlockEntity, ProtoEntity};
use atomic_world::{ChunkPos, DimensionKind, blocks};
use parking_lot::Mutex;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct Imported {
    pub config: WorldConfig,
    pub save: WorldSave,
    pub notes: Vec<String>,
    pub unknown: BTreeMap<String, usize>,
}

const OLD: &str = "it has chunks from before 1.18. Open it once in Minecraft 1.21.8 with \"Optimize World\" (Edit World), and import it again";

/// The folders with `region` and `entities` of each dimension. Paper keeps the Nether and the End in folders of their
/// own next to the first one.
fn dimensions(folder: &Path) -> [Option<PathBuf>; 3] {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let beside = |end: &str, dim: &str| folder.with_file_name(format!("{name}{end}")).join(dim);
    let find = |all: Vec<PathBuf>| all.into_iter().find(|p| p.join("region").is_dir());
    [
        find(vec![folder.to_owned()]),
        find(vec![folder.join("DIM-1"), beside("_nether", "DIM-1")]),
        find(vec![folder.join("DIM1"), beside("_the_end", "DIM1")]),
    ]
}

pub fn import(folder: &Path, to: &Path) -> Result<Imported, String> {
    let mut out = match folder.join("level.dat") {
        level if level.is_file() => from_level(&read_nbt(&level).map_err(|e| format!("level.dat: {e}"))?),
        _ => {
            let notes = vec!["There is no level.dat, so there is nothing around what was built".into()];
            let config = WorldConfig { level: LevelType::Empty, ..WorldConfig::default() };
            Imported { config, save: WorldSave { day_time: 1000, ..WorldSave::default() }, notes, unknown: BTreeMap::new() }
        }
    };
    let found = dimensions(folder);
    if found.iter().all(Option::is_none) {
        return Err("there are no region files in it".into());
    }
    for (kind, dir) in [DimensionKind::Overworld, DimensionKind::TheNether, DimensionKind::TheEnd].into_iter().zip(&found) {
        let Some(dir) = dir else { continue };
        let done = dimension(kind, dir, &to.join(MAPS[kind as usize]))?;
        if done.chunks > 0 {
            out.notes.push(format!("{}: {} chunks", kind.registry_name().trim_start_matches("minecraft:"), done.chunks));
        }
        if done.broken > 0 {
            out.notes.push(format!("{} chunks cannot be read and were made anew", done.broken));
        }
        done.unknown.into_iter().for_each(|(name, n)| *out.unknown.entry(name).or_default() += n);
        if done.newest > NOW && !out.notes.iter().any(|n| n.contains("newer")) {
            out.notes.push("It is from a newer version than 1.21.8, so some things may be missing".into());
        }
    }
    if found[0].is_none() {
        out.config.entry = if found[1].is_some() { DimensionKind::TheNether } else { DimensionKind::TheEnd };
        out.config.spawn = None;
    }
    Ok(out)
}

fn from_level(nbt: &Compound) -> Imported {
    let empty = Compound::new();
    let data = nbt.get("Data").and_then(Tag::as_compound).unwrap_or(&empty);
    let number = |k: &str| data.get(k).and_then(Tag::as_f64);
    let mut notes = Vec::new();
    let gen_settings = data.get("WorldGenSettings").and_then(Tag::as_compound);
    // A long does not fit into a double.
    let long = |t: Option<&Tag>| match t {
        Some(Tag::Long(v)) => Some(*v as u64),
        _ => None,
    };
    let seed = long(gen_settings.and_then(|w| w.get("seed"))).or_else(|| long(data.get("RandomSeed"))).unwrap_or(0);
    let generator = gen_settings
        .and_then(|w| w.get("dimensions")?.as_compound()?.get("minecraft:overworld")?.as_compound()?.get("generator")?.as_compound());
    let word = |c: Option<&Compound>, k: &str| c.and_then(|c| c.get(k)).and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:").to_string();
    let level = match word(generator, "type").as_str() {
        "flat" if is_default_flat(generator) => LevelType::Flat,
        "flat" | "debug" => {
            notes.push("Around what was there, the World is empty: its flat layers are not the ones of vanilla".into());
            LevelType::Empty
        }
        _ => {
            let settings = word(generator, "settings");
            if !matches!(settings.as_str(), "" | "overworld") {
                notes.push(format!("New chunks have normal terrain, because {settings} is not there"));
            }
            LevelType::Normal
        }
    };
    let mut config = WorldConfig { level, seed, ..WorldConfig::default() };
    if let (Some(x), Some(y), Some(z)) = (number("SpawnX"), number("SpawnY"), number("SpawnZ")) {
        let yaw = number("SpawnAngle").unwrap_or(0.0) as f32;
        config.spawn = Some(Spot { yaw, ..Spot::on(BlockPos::new(x as i32, y as i32, z as i32)) }.rounded());
    }
    if let Some(rules) = data.get("GameRules").and_then(Tag::as_compound) {
        for (name, value) in &rules.0 {
            let Some(idx) = GameRules::index_of(name) else { continue };
            // Only what somebody has changed; everything else follows the Instance.
            if let Some(v) = value.as_str().and_then(|v| GameRules::value_of(idx, v)).filter(|v| *v != RULES[idx].2) {
                config.own.set_rule(idx, Some(v));
            }
        }
    }
    let standard = Border::default();
    let border = Border {
        x: number("BorderCenterX").unwrap_or(0.0),
        z: number("BorderCenterZ").unwrap_or(0.0),
        from: number("BorderSize").unwrap_or(standard.from),
        to: number("BorderSize").unwrap_or(standard.to),
        damage: number("BorderDamagePerBlock").unwrap_or(standard.damage),
        buffer: number("BorderSafeZone").unwrap_or(standard.buffer),
        warning_time: number("BorderWarningTime").map_or(standard.warning_time, |v| v as i32),
        warning_blocks: number("BorderWarningBlocks").map_or(standard.warning_blocks, |v| v as i32),
        ..standard
    };
    let same = (border.to - standard.to).abs() < 1.0 && border.x == 0.0 && border.z == 0.0;
    let day_time = match data.get("DayTime") {
        Some(Tag::Long(t)) => *t,
        _ => 1000,
    };
    let save = WorldSave { day_time, border: (!same).then_some(border), ..WorldSave::default() };
    Imported { config, save, notes, unknown: BTreeMap::new() }
}

/// Bedrock, two dirt and grass.
fn is_default_flat(generator: Option<&Compound>) -> bool {
    let layers = generator.and_then(|g| g.get("settings")?.as_compound()?.get("layers"));
    let Some(Tag::List(l)) = layers else { return false };
    let one = |t: &Tag| {
        let c = t.as_compound()?;
        Some((c.get("block")?.as_str()?.trim_start_matches("minecraft:").to_string(), c.get("height")?.as_f64()? as i32))
    };
    let l: Vec<_> = l.iter().filter_map(one).collect();
    l == [("bedrock".to_string(), 1), ("dirt".to_string(), 2), ("grass_block".to_string(), 1)]
}

struct Done {
    chunks: usize,
    broken: usize,
    newest: i32,
    unknown: BTreeMap<String, usize>,
}

/// What is wrong with a chunk.
enum Bad {
    /// It is not whole yet, so it is made anew.
    Unfinished,
    Broken,
    Old,
}

#[derive(Default)]
struct Found {
    newest: i32,
    broken: usize,
    unknown: BTreeMap<String, usize>,
}

type Region = (i32, i32);

/// Region files of a folder by their place.
fn regions(folder: &Path) -> BTreeMap<Region, PathBuf> {
    let place = |name: &str| {
        let mut parts = name.strip_prefix("r.")?.strip_suffix(".mca")?.split('.');
        let place = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        parts.next().is_none().then_some(place)
    };
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter_map(|e| Some((place(&e.file_name().to_string_lossy())?, e.path()))).collect()
}

/// The NBT of a chunk in a region file, or `None` when there is none.
fn chunk_nbt(region: &[u8], path: &Path, c: ChunkPos) -> Option<Result<Compound, Bad>> {
    let slot = ((c.z & 31) * 32 + (c.x & 31)) as usize * 4;
    let entry = u32::from_be_bytes(region.get(slot..slot + 4)?.try_into().ok()?);
    let from = (entry >> 8) as usize * 4096;
    if from == 0 {
        return None;
    }
    let read = || {
        let head = region.get(from..from + 5)?;
        let len = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        let inside;
        let packed = if head[4] & 128 != 0 {
            // Too big for the region: it has a file of its own.
            inside = std::fs::read(path.with_file_name(format!("c.{}.{}.mcc", c.x, c.z))).ok()?;
            inside.as_slice()
        } else {
            region.get(from + 5..from + 4 + len)?
        };
        // LZ4, which servers can choose, is not among them.
        if !matches!(head[4] & 127, 1..=3) {
            return None;
        }
        root(&unpacked(packed).ok()?)
    };
    Some(read().ok_or(Bad::Broken))
}

/// Numbers of `bits` bits, none of which goes over the end of a long.
fn packed(data: &[i64], bits: usize, i: usize) -> usize {
    let each = 64 / bits;
    let long = data.get(i / each).copied().unwrap_or(0) as u64;
    (long >> ((i % each) * bits)) as usize & ((1 << bits) - 1)
}

fn bits_for(n: usize) -> usize {
    (usize::BITS - n.saturating_sub(1).leading_zeros()) as usize
}

fn chunk(kind: DimensionKind, nbt: &Compound, found: Option<&Mutex<Found>>) -> Result<RawChunk, Bad> {
    let version = nbt.get("DataVersion").and_then(Tag::as_f64).unwrap_or(0.0) as i32;
    if version < CHUNKS_OF_TODAY {
        return Err(Bad::Old);
    }
    let status = nbt.get("Status").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:");
    if status != "full" {
        return Err(Bad::Unfinished);
    }
    let mut out = RawChunk { sections: vec![world_map::no_section(); kind.num_sections()], ..RawChunk::default() };
    let Some(Tag::List(sections)) = nbt.get("sections") else { return Err(Bad::Broken) };
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    for s in sections.iter().filter_map(Tag::as_compound) {
        let y = s.get("Y").and_then(Tag::as_f64).unwrap_or(-100.0) as i32 - (kind.min_y() >> 4);
        let Some(slot) = usize::try_from(y).ok().and_then(|y| out.sections.get_mut(y)) else { continue };
        let mut dense = [blocks::AIR; 4096];
        if let Some(states) = s.get("block_states").and_then(Tag::as_compound) {
            let Some(Tag::List(palette)) = states.get("palette") else { return Err(Bad::Broken) };
            let palette: Vec<Result<u16, String>> = palette.iter().map(|t| legacy::from_palette(t, version)).collect();
            let data = match states.get("data") {
                Some(Tag::LongArray(l)) => l.as_slice(),
                _ => &[],
            };
            let bits = bits_for(palette.len()).max(4);
            for (i, b) in dense.iter_mut().enumerate() {
                let n = if palette.len() > 1 { packed(data, bits, i) } else { 0 };
                match palette.get(n) {
                    Some(Ok(state)) => *b = *state,
                    Some(Err(name)) => *unknown.entry(name.clone()).or_default() += 1,
                    None => return Err(Bad::Broken),
                }
            }
        }
        let plains = world_map::biome_by_name("plains").unwrap_or(0);
        let mut biomes = SectionBiomes::Uniform(plains);
        if let Some(b) = s.get("biomes").and_then(Tag::as_compound) {
            if let Some(Tag::List(palette)) = b.get("palette") {
                let palette: Vec<u8> = palette.iter().map(|t| t.as_str().and_then(world_map::biome_by_name).unwrap_or(plains)).collect();
                biomes = match (b.get("data"), palette.as_slice()) {
                    (Some(Tag::LongArray(l)), [_, _, ..]) => {
                        let bits = bits_for(palette.len());
                        SectionBiomes::from_quarts(&std::array::from_fn(|i| palette.get(packed(l, bits, i)).copied().unwrap_or(plains)))
                    }
                    _ => SectionBiomes::Uniform(palette.first().copied().unwrap_or(plains)),
                };
            }
        }
        *slot = world_map::section(&dense, biomes);
    }
    if let Some(Tag::List(l)) = nbt.get("block_entities") {
        for c in l.iter().filter_map(Tag::as_compound) {
            let place = |k: &str| c.get(k).and_then(Tag::as_f64).map(|v| v as i32);
            let (Some(x), Some(y), Some(z)) = (place("x"), place("y"), place("z")) else { continue };
            let mut data = c.clone();
            legacy::block_entity(&mut data, version);
            let id = data.get("id").and_then(Tag::as_str).unwrap_or("").to_string();
            out.block_entities.push(ProtoBlockEntity { pos: BlockPos::new(x, y, z), id, nbt: to_snbt(&Tag::Compound(data)) });
        }
    }
    if let Some(found) = found {
        let mut f = found.lock();
        f.newest = f.newest.max(version);
        unknown.into_iter().for_each(|(name, n)| *f.unknown.entry(name).or_default() += n);
    }
    Ok(out)
}

fn entities(nbt: &Compound) -> Vec<ProtoEntity> {
    let version = nbt.get("DataVersion").and_then(Tag::as_f64).unwrap_or(0.0) as i32;
    let Some(Tag::List(l)) = nbt.get("Entities") else { return Vec::new() };
    let one = |t: &Tag| {
        let mut data = t.as_compound()?.clone();
        legacy::entity(&mut data, version);
        let id = data.get("id")?.as_str()?.to_string();
        let pos = match data.get("Pos")? {
            Tag::List(l) if l.len() == 3 => [l[0].as_f64()?, l[1].as_f64()?, l[2].as_f64()?],
            _ => return None,
        };
        atomic_data::entity_id_by_name(id.trim_start_matches("minecraft:"))?;
        Some(ProtoEntity { pos, id, nbt: to_snbt(&Tag::Compound(data)) })
    };
    l.iter().filter_map(one).collect()
}

/// Region files that were needed last. Chunks at the edge of one look at the next.
#[derive(Default)]
struct Files(FxHashMap<Region, Vec<u8>>);

impl Files {
    fn bring(&mut self, at: Region, all: &BTreeMap<Region, PathBuf>) -> Result<(), String> {
        self.0.retain(|r, _| (r.0 - at.0).abs() <= 1 && (r.1 - at.1).abs() <= 1);
        for r in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (at.0 + x, at.1 + z))) {
            if let (Some(path), false) = (all.get(&r), self.0.contains_key(&r)) {
                self.0.insert(r, std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?);
            }
        }
        Ok(())
    }
}

fn dimension(kind: DimensionKind, dir: &Path, to: &Path) -> Result<Done, String> {
    let (all, with_entities) = (regions(&dir.join("region")), regions(&dir.join("entities")));
    let write = |e: std::io::Error| format!("{}: {e}", to.display());
    let mut out = MapWriter::create(to).map_err(write)?;
    let (mut files, mut count) = (Files::default(), 0);
    let found = Mutex::new(Found::default());
    for at in all.keys() {
        files.bring(*at, &all)?;
        let mut chunks: FxHashMap<ChunkPos, RawChunk> = FxHashMap::default();
        // Those around it are only there for the light.
        let (x0, z0) = (at.0 * 32, at.1 * 32);
        let wanted: Vec<ChunkPos> = (x0 - 1..=x0 + 32).flat_map(|x| (z0 - 1..=z0 + 32).map(move |z| ChunkPos::new(x, z))).collect();
        let own = |c: &ChunkPos| (c.x >> 5, c.z >> 5) == *at;
        let read = |c: &ChunkPos| {
            let r = (c.x >> 5, c.z >> 5);
            let nbt = chunk_nbt(files.0.get(&r)?, all.get(&r)?, *c)?;
            Some((*c, nbt.and_then(|nbt| chunk(kind, &nbt, own(c).then_some(&found)))))
        };
        let results: Vec<(ChunkPos, Result<RawChunk, Bad>)> = wanted.par_iter().filter_map(read).collect();
        for (c, result) in results {
            match result {
                Ok(raw) => drop(chunks.insert(c, raw)),
                Err(Bad::Old) => return Err(OLD.into()),
                Err(Bad::Broken) => found.lock().broken += own(&c) as usize,
                Err(Bad::Unfinished) => {}
            }
        }
        if let Some(path) = with_entities.get(at) {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (c, raw) in chunks.iter_mut().filter(|(c, _)| own(c)) {
                if let Some(Ok(nbt)) = chunk_nbt(&bytes, path, *c) {
                    raw.entities = entities(&nbt);
                }
            }
        }
        let mine: Vec<ChunkPos> = wanted.into_iter().filter(|c| own(c) && chunks.contains_key(c)).collect();
        write_into(&mut out, kind, &mine, &|c| chunks.get(&c)).map_err(write)?;
        count += mine.len();
    }
    out.finish().map_err(write)?;
    let found = found.into_inner();
    Ok(Done { chunks: count, broken: found.broken, newest: found.newest, unknown: found.unknown })
}
