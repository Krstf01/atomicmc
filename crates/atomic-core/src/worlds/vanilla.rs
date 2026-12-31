//! Worlds of vanilla and of servers like Paper, from their region files. The folder they are in stays as it is.

use super::config::{DIFFICULTIES, Spot, WorldConfig};
use super::legacy::{self, CHUNKS_OF_TODAY, NOW};
use super::load::MAPS;
use super::save::WorldSave;
use super::schematic::{read_nbt, root, unpacked, write_into};
use crate::messages::{Message, Name, say};
use crate::mob::fight::Fight;
use crate::vanilla::gamerules::{GameRules, RULES};
use crate::vanilla::nbt::{Compound, Tag, to_snbt};
use crate::vanilla::server_state::Border;
use crate::vanilla::weather::Weather;
use atomic_protocol::types::BlockPos;
use atomic_world::running::{self, Moved, Running};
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
    pub notes: Vec<Message>,
    pub unknown: BTreeMap<String, usize>,
}

const OLD: &str = "it has chunks from before 1.18. Open it once in Minecraft 1.21.8 with \"Optimize World\" (Edit World), and import it again";
const LZ4: &str = "its regions are packed with LZ4. On a vanilla server, set region-file-compression=deflate in server.properties and start 1.21.8 once with --recreateRegionFiles. On Paper, set compression-format: ZLIB under unsupported-settings in config/paper-global.yml and start it once with --forceUpgrade --recreateRegionFiles. Then import it again";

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
            out.notes.push(say!("{}: {} chunks", Name(kind.registry_name().trim_start_matches("minecraft:")), done.chunks));
        }
        if done.broken > 0 {
            out.notes.push(say!("{} chunks cannot be read and were made anew", Name(done.broken)).warning());
        }
        done.unknown.into_iter().for_each(|(name, n)| *out.unknown.entry(name).or_default() += n);
        if done.newest > NOW && !out.notes.iter().any(|n| n.plain().contains("newer")) {
            out.notes.push(Message::from("It is from a newer version than 1.21.8, so some things may be missing").warning());
        }
    }
    // Paper keeps the fight in the level.dat beside the End.
    let beside = found[2].as_deref().and_then(Path::parent).map(|p| p.join("level.dat"));
    if let Some(nbt) = beside.and_then(|level| read_nbt(&level).ok()) {
        let fight = nbt.get("Data").and_then(|d| d.as_compound()?.get("DragonFight")?.as_compound());
        out.save.fight = fight.map(|f| Box::new(Fight::load(f, out.config.seed as i64)));
    }
    out.notes.extend(left_out(folder, &found));
    if found[0].is_none() {
        out.config.entry = if found[1].is_some() { DimensionKind::TheNether } else { DimensionKind::TheEnd };
        out.config.spawn = None;
    }
    Ok(out)
}

/// What a World has no place for.
fn left_out(folder: &Path, found: &[Option<PathBuf>; 3]) -> Option<Message> {
    let data = |path: &Path| read_nbt(path).ok()?.get("data")?.as_compound().cloned();
    let some = |c: &Compound, k: &str| match c.get(k) {
        Some(Tag::List(l)) => !l.is_empty(),
        Some(Tag::LongArray(l)) => !l.is_empty(),
        _ => false,
    };
    let any = |dir: &str, is: &dyn Fn(&str) -> bool| {
        std::fs::read_dir(folder.join(dir)).into_iter().flatten().flatten().any(|e| is(&e.file_name().to_string_lossy()))
    };
    let mut l = Vec::new();
    if data(&folder.join("data/scoreboard.dat")).is_some_and(|c| some(&c, "Objectives") || some(&c, "Teams")) {
        l.push("scoreboard and teams");
    }
    if any("data", &|name| name.starts_with("map_")) {
        l.push("what is drawn on maps");
    }
    // Paper makes the one called bukkit by itself.
    if any("datapacks", &|name| name != "bukkit") {
        l.push("datapacks");
    }
    // Up to 1.21.4 they were a list of numbers.
    let forced = |c: &Compound| {
        let ticket = |t: &Tag| t.as_compound().and_then(|t| t.get("type")?.as_str()).is_some_and(|t| t.trim_start_matches("minecraft:") == "forced");
        some(c, "Forced") || matches!(c.get("tickets"), Some(Tag::List(l)) if l.iter().any(ticket))
    };
    if found.iter().flatten().any(|dir| data(&dir.join("data/chunks.dat")).is_some_and(|c| forced(&c))) {
        l.push("which chunks /forceload keeps");
    }
    (!l.is_empty()).then(|| say!("Not taken over: {}", l.join(", ")).warning())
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
                notes.push(say!("New chunks have normal terrain, because {} is not there", Name(settings)));
            }
            LevelType::Normal
        }
    };
    if level == LevelType::Normal && gen_settings.and_then(|w| w.get("generate_features")?.as_f64()) == Some(0.0) {
        notes.push("It was made without structures, but new chunks will have them".into());
    }
    if let Some(name) = number("Difficulty").and_then(|d| DIFFICULTIES.get(d as usize)) {
        let hardcore = if number("hardcore").is_some_and(|v| v != 0.0) { " and hardcore" } else { "" };
        notes.push(say!("It was {}. Now it is as the Instance; `/world set` can give it a difficulty of its own", Name(format!("{name}{hardcore}"))));
    }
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
    let (ticks, on) = (|k: &str| number(k).unwrap_or(0.0) as i32, |k: &str| number(k).is_some_and(|v| v != 0.0));
    let weather = Weather {
        clear_time: ticks("clearWeatherTime"),
        rain_time: ticks("rainTime"),
        thunder_time: ticks("thunderTime"),
        rain: on("raining"),
        thunder: on("thundering"),
        ..Weather::default()
    };
    let save = WorldSave { day_time, weather, border: (!same).then_some(border), ..WorldSave::default() };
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
    /// LZ4, which servers can choose.
    Packed,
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
        if !matches!(head[4] & 127, 1..=3) {
            return None;
        }
        root(&unpacked(packed).ok()?)
    };
    if region.get(from + 4).is_some_and(|kind| kind & 127 == 4) {
        return Some(Err(Bad::Packed));
    }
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
            if palette.len() > 1 && data.len() < 4096usize.div_ceil(64 / bits) {
                return Err(Bad::Broken);
            }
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
                let one = |t: &Tag| {
                    let name = t.as_str().unwrap_or("");
                    world_map::biome_by_name(name).unwrap_or_else(|| {
                        *unknown.entry(format!("biome {name}")).or_default() += 1;
                        plains
                    })
                };
                let palette: Vec<u8> = palette.iter().map(one).collect();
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
    out.running = running(nbt, version);
    if let Some(found) = found {
        let mut f = found.lock();
        f.newest = f.newest.max(version);
        unknown.into_iter().for_each(|(name, n)| *f.unknown.entry(name).or_default() += n);
    }
    Ok(out)
}

/// Redstone, liquids and pistons that were not finished when the chunk was saved.
fn running(nbt: &Compound, version: i32) -> Running {
    let list = |k: &str| match nbt.get(k) {
        Some(Tag::List(l)) => l.iter().filter_map(Tag::as_compound).collect(),
        _ => Vec::new(),
    };
    let num = |c: &Compound, k: &str| c.get(k).and_then(Tag::as_f64);
    let place = |c: &Compound| Some((num(c, "x")? as i32, num(c, "y")? as i32, num(c, "z")? as i32));
    let ticks = |k: &str, id: &dyn Fn(&str) -> Option<u16>| -> Vec<running::Tick> {
        let one = |c: &Compound| {
            let ((x, y, z), what) = (place(c)?, id(c.get("i")?.as_str()?.trim_start_matches("minecraft:"))?);
            Some((x, y, z, what, num(c, "t").unwrap_or(0.0) as i64, num(c, "p").unwrap_or(0.0) as i8))
        };
        // In the order they run, as far as the file has it.
        let mut l: Vec<_> = list(k).into_iter().filter_map(one).collect();
        l.sort_by_key(|t| (t.4, t.5));
        l
    };
    let mut out = Running {
        blocks: ticks("block_ticks", &|n| atomic_data::block_id_by_name(n)),
        fluids: ticks("fluid_ticks", &atomic_world::fluids::by_name),
        ..Running::default()
    };
    for c in list("block_entities") {
        let Some((x, y, z)) = place(c) else { continue };
        match c.get("id").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:") {
            "comparator" => out.comparators.push((x, y, z, num(c, "OutputSignal").unwrap_or(0.0).clamp(0.0, 15.0) as u8)),
            "piston" => {
                let on = |k: &str| num(c, k).unwrap_or(0.0) != 0.0;
                let state = c.get("blockState").and_then(|t| legacy::from_palette(t, version).ok()).unwrap_or(blocks::AIR);
                let facing = num(c, "facing").unwrap_or(0.0) as u8;
                let progress = num(c, "progress").unwrap_or(0.0) as f32;
                out.pistons.push((x, y, z, Moved { state, facing, extending: on("extending"), source: on("source"), progress }));
            }
            "jukebox" => {
                if let Some(t) = num(c, "ticks_since_song_started") {
                    out.songs.push((x, y, z, t as u32));
                }
            }
            "crafter" => {
                let left = num(c, "crafting_ticks_remaining").unwrap_or(0.0) as u8;
                out.crafters.extend((left > 0).then_some((x, y, z, left)));
            }
            _ => {}
        }
    }
    out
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
                Err(Bad::Packed) => return Err(LZ4.into()),
                Err(Bad::Broken) => found.lock().broken += own(&c) as usize,
                Err(Bad::Unfinished) => {}
            }
        }
        if let Some(path) = with_entities.get(at) {
            let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            for (c, raw) in chunks.iter_mut().filter(|(c, _)| own(c)) {
                match chunk_nbt(&bytes, path, *c) {
                    Some(Ok(nbt)) => raw.entities = entities(&nbt),
                    Some(Err(Bad::Packed)) => return Err(LZ4.into()),
                    _ => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::nbt::{encode_root, parse_snbt_compound};

    fn region(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 8192];
        file[..4].copy_from_slice(&[0, 0, 2, 1]);
        file.extend((body.len() as u32 + 1).to_be_bytes());
        file.push(kind);
        file.extend(body);
        file
    }

    #[test]
    fn weather_fight_and_what_is_left_out() {
        let dir = std::env::temp_dir().join(format!("atomic-import-{}", uuid::Uuid::new_v4()));
        let (world, end) = (dir.join("world"), dir.join("world_the_end"));
        let write = |path: PathBuf, snbt: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, encode_root(&parse_snbt_compound(snbt).unwrap())).unwrap();
        };
        write(world.join("level.dat"), "{Data:{raining:1b,thundering:1b,rainTime:700,thunderTime:300,Difficulty:3b,hardcore:1b,WorldGenSettings:{seed:5L,generate_features:0b}}}");
        // As Paper has it
        write(end.join("level.dat"), "{Data:{DragonFight:{NeedsStateScanning:0b,DragonKilled:1b,PreviouslyKilled:1b,ExitPortalLocation:[I;0,60,0],Gateways:[I;4,2]}}}");
        write(world.join("data/scoreboard.dat"), "{data:{Objectives:[{Name:\"a\"}]}}");
        write(world.join("data/map_0.dat"), "{data:{}}");
        write(world.join("data/chunks.dat"), "{data:{tickets:[{type:\"minecraft:forced\",chunk_pos:[I;0,0]}]}}");
        std::fs::create_dir_all(world.join("datapacks/bukkit")).unwrap();
        std::fs::create_dir_all(world.join("region")).unwrap();
        std::fs::create_dir_all(end.join("DIM1/region")).unwrap();
        let to = dir.join("to");
        std::fs::create_dir_all(&to).unwrap();

        let done = import(&world, &to).unwrap_or_else(|e| panic!("{e}"));
        let w = done.save.weather;
        assert_eq!((w.rain, w.thunder, w.rain_time, w.thunder_time), (true, true, 700, 300));
        let fight = serde_json::to_value(done.save.fight).unwrap();
        assert_eq!((&fight["killed"], &fight["needs_scan"]), (&true.into(), &false.into()));
        assert_eq!((fight["portal"].to_string(), fight["gateways"].to_string()), ("[0,60,0]".into(), "[4,2]".into()));
        let notes = done.notes.iter().map(Message::plain).collect::<Vec<_>>().join("\n");
        for expected in ["hard and hardcore", "without structures", "scoreboard and teams, what is drawn on maps, which chunks /forceload keeps"] {
            assert!(notes.contains(expected), "{expected}: {notes}");
        }
        assert!(!notes.contains("datapacks"), "{notes}");

        // Nobody should find out later that everything was made anew.
        std::fs::write(world.join("region/r.0.0.mca"), region(4, b"whatever")).unwrap();
        let why = import(&world, &to).err().unwrap();
        assert!(why.contains("LZ4") && why.contains("region-file-compression") && why.contains("paper-global.yml"), "{why}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn half_a_chunk_is_broken_and_unknown_biomes_are_named() {
        let read = |data: &str, biome: &str| {
            let snbt = format!(
                "{{DataVersion:4440,Status:\"minecraft:full\",sections:[{{Y:0b,block_states:{{palette:[{{Name:\"minecraft:air\"}},{{Name:\"minecraft:stone\"}}],data:[L;{data}]}},biomes:{{palette:[\"{biome}\"]}}}}]}}"
            );
            let found = Mutex::new(Found::default());
            let ok = chunk(DimensionKind::Overworld, &parse_snbt_compound(&snbt).unwrap(), Some(&found)).is_ok();
            (ok, found.into_inner().unknown.into_keys().collect::<Vec<_>>())
        };
        let whole = vec!["0L"; 256].join(",");
        assert_eq!(read(&whole, "minecraft:plains"), (true, vec![]));
        assert_eq!(read(&whole, "somemod:moon"), (true, vec!["biome somemod:moon".to_string()]));
        assert!(!read("0L,0L", "minecraft:plains").0);
    }
}
