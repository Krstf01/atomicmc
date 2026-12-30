//! Terrain that comes from a file instead of a generator: a schematic or a world of vanilla, converted once into
//! finished chunks. What players change is kept elsewhere, so the file never changes after it was made.
//!
//! The file starts with a magic number and the place of the index at its end. The index has the place of every chunk,
//! sorted by position.

use crate::chunk_store::{pack, unpack};
use crate::lighting::ChunkLight;
use crate::section::{ChunkSection, SectionBiomes, SectionInterner};
use crate::source::{BaseChunk, Heightmaps};
use crate::worldgen::biome;
use crate::worldgen::proto::{ProtoBlockEntity, ProtoEntity};
use crate::view::{BlockView, ShapeLevel};
use crate::vredstone::{Dir, rel};
use crate::{ChunkPos, DimensionKind};
use atomic_protocol::types::BlockPos;
use parking_lot::{Mutex, RwLock};
use rustc_hash::FxHashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use std::time::SystemTime;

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
    /// Different for every file, also if a new one has the path of an old one.
    pub(crate) id: u64,
    /// Every place the file is known to be at. Instances made from one Template have the same file, and folders can get
    /// another name while it is open.
    paths: RwLock<Vec<PathBuf>>,
    who: Option<Identity>,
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

/// Volume, number on it, length and age of a file. The same for all hard links to it.
type Identity = (u64, u64, u64, Option<SystemTime>);

#[cfg(unix)]
fn identity(f: &File) -> Option<Identity> {
    use std::os::unix::fs::MetadataExt;
    let m = f.metadata().ok()?;
    Some((m.dev(), m.ino(), m.len(), m.modified().ok()))
}

#[cfg(windows)]
fn identity(f: &File) -> Option<Identity> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let m = f.metadata().ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the file is open, and `info` is there for the whole call.
    let known = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } != 0;
    let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
    known.then(|| (u64::from(info.dwVolumeSerialNumber), number, m.len(), m.modified().ok()))
}

#[cfg(not(any(unix, windows)))]
fn identity(_: &File) -> Option<Identity> {
    None
}

fn opened() -> &'static Mutex<FxHashMap<Identity, Weak<WorldMap>>> {
    static ALL: OnceLock<Mutex<FxHashMap<Identity, Weak<WorldMap>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

impl WorldMap {
    /// Open a file. Hard links to one that is open already share it, and with it every chunk in memory.
    pub fn open(path: &Path) -> Result<Arc<Self>> {
        let Some(who) = identity(&File::open(path)?) else { return Self::read(path, None) };
        let mut all = opened().lock();
        if let Some(known) = all.get(&who).and_then(Weak::upgrade) {
            known.moved(path.to_owned());
            return Ok(known);
        }
        let new = Self::read(path, Some(who))?;
        all.retain(|_, m| m.strong_count() > 0);
        all.insert(who, Arc::downgrade(&new));
        Ok(new)
    }

    fn read(path: &Path, who: Option<Identity>) -> Result<Arc<Self>> {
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
        Ok(Arc::new(Self { id: IDS.fetch_add(1, Ordering::Relaxed), paths: RwLock::new(vec![path.to_owned()]), who, index: index.into(), told: AtomicBool::new(false) }))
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

    /// The same file is there, too.
    pub fn moved(&self, path: PathBuf) {
        let mut paths = self.paths.write();
        paths.retain(|p| *p != path);
        paths.insert(0, path);
        self.told.store(false, Ordering::Relaxed);
    }

    /// Open it wherever it still is.
    fn file(&self) -> Result<File> {
        let paths = self.paths.read().clone();
        let mut why = None;
        for path in &paths {
            match File::open(path) {
                // Something else may have the name of a folder that was there before.
                Ok(f) if why.is_some() && identity(&f) != self.who => {}
                Ok(f) => {
                    if why.is_some() {
                        // The folders before this one are gone.
                        self.paths.write().retain(|p| p == path || p.exists());
                    }
                    return Ok(f);
                }
                Err(e) => why = Some(e),
            }
        }
        Err(why.unwrap_or_else(|| ErrorKind::NotFound.into()))
    }

    /// A chunk of it. If it cannot be read, somebody is told once.
    pub(crate) fn load(&self, c: ChunkPos) -> Option<Result<BaseChunk>> {
        let e = self.find(c)?;
        let read = || {
            let mut f = self.file()?;
            f.seek(SeekFrom::Start(e.at))?;
            let mut b = vec![0u8; e.len as usize];
            f.read_exact(&mut b)?;
            unpack(&b).ok_or_else(|| broken(&self.place()))
        };
        let chunk = read();
        if let (Err(e), false) = (&chunk, self.told.swap(chunk.is_err(), Ordering::Relaxed)) {
            eprintln!("Terrain of a World cannot be read: {}: {e}", self.place().display());
        }
        Some(chunk)
    }

    fn place(&self) -> PathBuf {
        self.paths.read().first().cloned().unwrap_or_default()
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
            let numbers = [e.chunk.x.to_le_bytes(), e.chunk.z.to_le_bytes(), (e.at as u32).to_le_bytes(), ((e.at >> 32) as u32).to_le_bytes()];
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
        C::FenceBlock, C::IronBarsBlock, C::WallBlock, C::StairBlock, C::FenceGateBlock, C::RedStoneWireBlock, C::TripWireBlock,
        C::ChorusPlantBlock, C::GrassBlock, C::MyceliumBlock, C::SnowyDirtBlock,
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
        spawning: Arc::default(),
        heights: Box::new(Heightmaps::compute(&chunk.sections, kind.min_y())),
        light: Arc::new(ChunkLight::compute(kind, near, &[])),
        ticking: crate::source::ticking_sections(&chunk.sections),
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
        drop(s);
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
    fn hard_links_share_what_is_in_memory() {
        let kind = DimensionKind::Overworld;
        let dir = std::env::temp_dir().join(format!("atomic-map-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (one, two, copy) = (dir.join("one.map"), dir.join("two.map"), dir.join("copy.map"));
        let mut dense = [0u16; 4096];
        dense[..256].fill(atomic_data::default_state_by_name("stone").unwrap());
        let mut raw = RawChunk { sections: vec![no_section(); kind.num_sections()], ..Default::default() };
        raw.sections[8] = section(&dense, void());
        let mut near = [raw.sections.as_slice(); 9];
        near[4] = &raw.sections;
        let mut w = MapWriter::create(&one).unwrap();
        for x in 0..2 {
            w.add(ChunkPos::new(x, 0), &finish(kind, &raw, &near)).unwrap();
        }
        w.finish().unwrap();
        std::fs::hard_link(&one, &two).unwrap();
        std::fs::copy(&one, &copy).unwrap();
        let source = |path: &Path| WorldSource::settled(kind, 1, LevelType::Empty, Some(WorldMap::open(path).unwrap()), Default::default());
        let (a, b, c) = (source(&one), source(&two), source(&copy));
        assert!(Arc::ptr_eq(&a, &b) && !Arc::ptr_eq(&a, &c));
        a.chunk(ChunkPos::new(0, 0));
        // One of the Instances goes away, and something else gets its name.
        std::fs::remove_file(&two).unwrap();
        assert_ne!(b.block(BlockPos::new(16, 64, 0)), 0);
        std::fs::remove_file(&one).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_empty_world_has_a_place_to_stand() {
        let s = WorldSource::get(DimensionKind::Overworld, 9, LevelType::Empty);
        let stone = atomic_data::default_state_by_name("stone").unwrap();
        let at = s.spawn();
        assert_eq!(at, BlockPos::new(0, 64, 0));
        let count = (-20..20).flat_map(|x| (-20..20).map(move |z| (x, z))).filter(|(x, z)| s.block(BlockPos::new(*x, 63, *z)) == stone).count();
        assert_eq!(count, 25);
        assert_eq!((s.block(BlockPos::new(-2, 63, 2)), s.block(BlockPos::new(3, 63, 0)), s.block(at)), (stone, 0, 0));
        assert!(s.generator().is_none());
        assert!(WorldSource::get(DimensionKind::TheNether, 9, LevelType::Empty).generator().is_some());
    }
}
