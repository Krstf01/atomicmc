//! Terrain that comes from a file instead of a generator: a schematic or a world of vanilla, converted once into
//! finished chunks. What players change is kept elsewhere, so the file never changes after it was made.
//!
//! The file starts with a magic number and the place of the index at its end. The index has the place of every chunk,
//! sorted by position.

use crate::chunk_store::{pack, unpack};
use crate::lighting::ChunkLight;
use crate::section::{ChunkSection, SectionBiomes, SectionInterner};
use crate::source::{BaseChunk, Heightmaps};
use crate::view::{BlockView, ShapeLevel};
use crate::vredstone::{Dir, rel};
use crate::worldgen::biome;
use crate::worldgen::proto::{ProtoBlockEntity, ProtoEntity};
use crate::{ChunkPos, DimensionKind};
use atomic_protocol::types::BlockPos;
use parking_lot::RwLock;
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The last number is the version of the block states in it.
const MAGIC: &[u8; 16] = b"ATOMICMAP1.21.8\n";
const ENTRY: usize = 20;

#[derive(Clone, Copy)]
struct Entry {
    chunk: ChunkPos,
    at: u64,
    len: u32,
}

/// One dimension of a World as it was imported.
pub struct WorldMap {
    /// Different for every file that is opened, also if a new one has the path of an old one.
    pub(crate) id: u64,
    /// Its folder can get another name while it is open.
    path: RwLock<PathBuf>,
    index: Box<[Entry]>,
    /// Whether somebody has heard that it cannot be read.
    told: AtomicBool,
}

fn order(c: ChunkPos) -> (i32, i32) {
    (c.x, c.z)
}

fn broken(path: &Path) -> Error {
    Error::new(ErrorKind::InvalidData, format!("{} is broken, or from another version", path.display()))
}

impl WorldMap {
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        static IDS: AtomicU64 = AtomicU64::new(1);
        let mut f = File::open(path)?;
        let mut head = [0u8; 28];
        f.read_exact(&mut head).map_err(|_| broken(path))?;
        let at = u64::from_le_bytes(head[16..24].try_into().unwrap_or_default());
        let count = u32::from_le_bytes(head[24..].try_into().unwrap_or_default()) as usize;
        let whole = f.metadata()?.len();
        if &head[..16] != MAGIC || at.checked_add((count * ENTRY) as u64) != Some(whole) {
            return Err(broken(path));
        }
        f.seek(SeekFrom::Start(at))?;
        let mut f = BufReader::new(f);
        let mut index = Vec::with_capacity(count);
        for _ in 0..count {
            let mut b = [0u8; ENTRY];
            f.read_exact(&mut b)?;
            let word = |i: usize| [b[i], b[i + 1], b[i + 2], b[i + 3]];
            index.push(Entry {
                chunk: ChunkPos::new(i32::from_le_bytes(word(0)), i32::from_le_bytes(word(4))),
                at: u32::from_le_bytes(word(8)) as u64 | (u32::from_le_bytes(word(12)) as u64) << 32,
                len: u32::from_le_bytes(word(16)),
            });
        }
        if !index.is_sorted_by_key(|e| order(e.chunk)) {
            return Err(broken(path));
        }
        Ok(Arc::new(Self {
            id: IDS.fetch_add(1, Ordering::Relaxed),
            path: RwLock::new(path.to_owned()),
            index: index.into(),
            told: AtomicBool::new(false),
        }))
    }

    fn find(&self, c: ChunkPos) -> Option<&Entry> {
        self.index.binary_search_by_key(&order(c), |e| order(e.chunk)).ok().map(|i| &self.index[i])
    }

    pub fn has(&self, c: ChunkPos) -> bool {
        self.find(c).is_some()
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// The same file is somewhere else now.
    pub fn moved(&self, path: PathBuf) {
        *self.path.write() = path;
        self.told.store(false, Ordering::Relaxed);
    }

    /// A chunk of it. If it cannot be read, somebody is told once.
    pub(crate) fn load(&self, c: ChunkPos) -> Option<Result<BaseChunk>> {
        let e = self.find(c)?;
        let path = self.path.read().clone();
        let read = || {
            let mut f = File::open(&path)?;
            f.seek(SeekFrom::Start(e.at))?;
            let mut b = vec![0u8; e.len as usize];
            f.read_exact(&mut b)?;
            unpack(&b).ok_or_else(|| broken(&path))
        };
        let chunk = read();
        if let (Err(e), false) = (&chunk, self.told.swap(chunk.is_err(), Ordering::Relaxed)) {
            eprintln!("Terrain of a World cannot be read: {}: {e}", path.display());
        }
        Some(chunk)
    }
}

/// Writes a [`WorldMap`]. Without [`MapWriter::finish`] there is only a temporary file.
pub struct MapWriter {
    file: BufWriter<File>,
    path: PathBuf,
    at: u64,
    index: Vec<Entry>,
}

impl MapWriter {
    pub fn create(path: &Path) -> Result<Self> {
        let mut file = BufWriter::with_capacity(1 << 18, File::create(path.with_extension("tmp"))?);
        file.write_all(MAGIC)?;
        file.write_all(&[0; 12])?;
        Ok(Self { file, path: path.to_owned(), at: 28, index: Vec::new() })
    }

    pub fn add(&mut self, c: ChunkPos, packed: &[u8]) -> Result<()> {
        self.file.write_all(packed)?;
        self.index.push(Entry { chunk: c, at: self.at, len: packed.len() as u32 });
        self.at += packed.len() as u64;
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.index.sort_unstable_by_key(|e| order(e.chunk));
        for e in &self.index {
            let numbers = [
                e.chunk.x.to_le_bytes(),
                e.chunk.z.to_le_bytes(),
                (e.at as u32).to_le_bytes(),
                ((e.at >> 32) as u32).to_le_bytes(),
            ];
            self.file.write_all(numbers.as_flattened())?;
            self.file.write_all(&e.len.to_le_bytes())?;
        }
        self.file.seek(SeekFrom::Start(16))?;
        self.file.write_all(&self.at.to_le_bytes())?;
        self.file.write_all(&(self.index.len() as u32).to_le_bytes())?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        drop(self.file);
        std::fs::rename(self.path.with_extension("tmp"), &self.path)
    }
}

/// A chunk on its way into a [`WorldMap`], from the bottom to the top.
#[derive(Clone, Default)]
pub struct RawChunk {
    pub sections: Vec<Arc<ChunkSection>>,
    pub block_entities: Vec<ProtoBlockEntity>,
    pub entities: Vec<ProtoEntity>,
}

/// A section of blocks as `y << 8 | z << 4 | x`, and the names of its biomes in the same order for 4x4x4 blocks each.
pub fn section(blocks: &[u16; 4096], biomes: SectionBiomes) -> Arc<ChunkSection> {
    SectionInterner::global().intern(ChunkSection::from_dense(blocks, biomes))
}

pub fn no_section() -> Arc<ChunkSection> {
    SectionInterner::global().intern(ChunkSection::new_empty(void()))
}

/// The biome where nothing is.
pub fn void() -> SectionBiomes {
    SectionBiomes::Uniform(biome::biome_id("the_void"))
}

/// The number of a biome, if there is one of that name.
pub fn biome_by_name(name: &str) -> Option<u8> {
    let name = name.trim_start_matches("minecraft:");
    (0..biome::BIOME_COUNT as u8).find(|b| biome::biome_name(*b) == name)
}

/// Blocks seen from outside of any World.
struct Seen<'a> {
    kind: DimensionKind,
    get: &'a dyn Fn(BlockPos) -> u16,
}

impl BlockView for Seen<'_> {
    fn get_block(&self, pos: BlockPos) -> u16 {
        (self.get)(pos)
    }

    fn dimension(&self) -> DimensionKind {
        self.kind
    }

    fn raw_brightness(&self, _: BlockPos) -> u8 {
        15
    }
}

impl ShapeLevel for Seen<'_> {
    fn schedule(&mut self, _: BlockPos, _: u16, _: u64, _: i8) {}

    fn schedule_fluid(&mut self, _: BlockPos, _: u16, _: u64) {}

    fn has_scheduled(&self, _: BlockPos, _: u16) -> bool {
        false
    }

    fn random_int(&mut self, _: i32) -> i32 {
        0
    }

    fn repeater_locked(&self, _: BlockPos, _: u16) -> bool {
        false
    }
}

/// Whether a block looks different next to others, such as a fence.
pub fn connects(state: u16) -> bool {
    use atomic_data::BlockClass as C;
    let any = [
        C::FenceBlock,
        C::IronBarsBlock,
        C::WallBlock,
        C::StairBlock,
        C::FenceGateBlock,
        C::RedStoneWireBlock,
        C::TripWireBlock,
        C::ChorusPlantBlock,
        C::GrassBlock,
        C::MyceliumBlock,
        C::SnowyDirtBlock,
    ];
    any.into_iter().any(|c| atomic_data::is_instance(state, c))
}

/// What such a block looks like among those around it.
pub fn connected(kind: DimensionKind, get: &dyn Fn(BlockPos) -> u16, pos: BlockPos, state: u16) -> u16 {
    use atomic_data::BlockClass as C;
    let mut seen = Seen { kind, get };
    if atomic_data::is_instance(state, C::StairBlock) {
        return crate::vredstone::connected_stairs(&seen, pos, state);
    }
    if atomic_data::is_instance(state, C::RedStoneWireBlock) {
        return crate::vredstone::wire_connection_state(&seen, pos, state);
    }
    Dir::ALL.into_iter().fold(state, |state, d| {
        let next = rel(pos, d);
        let there = get(next);
        match crate::behavior::update_shape(&mut seen, pos, state, d, next, there) {
            0 => state,
            new => new,
        }
    })
}

/// Work out light and heights of a chunk and pack it. `near` has the sections of the 3x3 chunks around it, x major,
/// with the chunk itself in the middle.
pub fn finish(kind: DimensionKind, chunk: &RawChunk, near: &[&[Arc<ChunkSection>]; 9]) -> Vec<u8> {
    pack(&BaseChunk {
        heights: Box::new(Heightmaps::compute(&chunk.sections, kind.min_y())),
        light: Arc::new(ChunkLight::compute(kind, near, &[])),
        sections: chunk.sections.clone().into(),
        block_entities: chunk.block_entities.clone().into(),
        entities: chunk.entities.clone().into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::{LevelType, WorldSource};

    #[test]
    fn a_map_takes_the_place_of_terrain() {
        let kind = DimensionKind::Overworld;
        let dir = std::env::temp_dir().join(format!("atomic-map-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("overworld.map");
        let stone = atomic_data::default_state_by_name("stone").unwrap();
        let mut dense = [0u16; 4096];
        dense[..256].fill(stone);
        let mut raw = RawChunk { sections: vec![no_section(); kind.num_sections()], ..Default::default() };
        raw.sections[8] = section(&dense, void());
        raw.entities.push(ProtoEntity { pos: [1.5, 65.0, 2.5], id: "minecraft:pig".into(), nbt: "{Age:1}".into() });
        let nothing = vec![no_section(); kind.num_sections()];
        let mut near = [nothing.as_slice(); 9];
        near[4] = &raw.sections;
        let mut w = MapWriter::create(&path).unwrap();
        for c in [ChunkPos::new(5, -3), ChunkPos::new(-2, 7)] {
            w.add(c, &finish(kind, &raw, &near)).unwrap();
        }
        w.finish().unwrap();

        let map = WorldMap::open(&path).unwrap();
        assert!(map.has(ChunkPos::new(-2, 7)) && !map.has(ChunkPos::new(0, 0)) && map.len() == 2);
        let s = WorldSource::with_map(kind, 1, LevelType::Empty, map);
        assert_eq!(s.block(BlockPos::new(5 * 16, 64, -3 * 16)), stone);
        assert_eq!(s.block(BlockPos::new(0, 63, 0)), 0, "no platform next to a map");
        assert_eq!(s.chunk(ChunkPos::new(-2, 7)).entities[0].nbt, "{Age:1}");
        assert_eq!(s.chunk(ChunkPos::new(-2, 7)).heights.motion_blocking[0], 65);
        // Its folder gets another name while it is open. What was not looked at yet comes from there.
        let map = WorldMap::open(&path).unwrap();
        let s = WorldSource::with_map(kind, 1, LevelType::Empty, map.clone());
        std::fs::rename(&path, dir.join("other.map")).unwrap();
        assert_eq!(s.block(BlockPos::new(5 * 16, 64, -3 * 16)), 0);
        assert!(s.request(ChunkPos::new(5, -3)).is_none(), "nothing wrong is remembered");
        map.moved(dir.join("other.map"));
        assert_eq!(s.block(BlockPos::new(5 * 16, 64, -3 * 16)), stone);
        // The same path with something else in it.
        let mut w = MapWriter::create(&path).unwrap();
        w.add(ChunkPos::new(0, 0), &finish(kind, &raw, &near)).unwrap();
        w.finish().unwrap();
        let again = WorldSource::with_map(kind, 1, LevelType::Empty, WorldMap::open(&path).unwrap());
        assert_eq!(again.block(BlockPos::new(5 * 16, 64, -3 * 16)), 0);
        std::fs::write(&path, b"ATOMICMAP1.21.8\n and more that is no map").unwrap();
        assert!(WorldMap::open(&path).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_world_has_a_place_to_stand() {
        let s = WorldSource::get(DimensionKind::Overworld, 9, LevelType::Empty);
        let stone = atomic_data::default_state_by_name("stone").unwrap();
        let at = s.spawn();
        assert_eq!(at, BlockPos::new(0, 64, 0));
        let count = (-20..20)
            .flat_map(|x| (-20..20).map(move |z| (x, z)))
            .filter(|(x, z)| s.block(BlockPos::new(*x, 63, *z)) == stone)
            .count();
        assert_eq!(count, 25);
        assert_eq!((s.block(BlockPos::new(-2, 63, 2)), s.block(BlockPos::new(3, 63, 0)), s.block(at)), (stone, 0, 0));
        assert!(s.generator().is_none());
        assert!(WorldSource::get(DimensionKind::TheNether, 9, LevelType::Empty).generator().is_some());
    }
}
