//! Vanilla Anvil (`.mca`) export of one tenant, triggered by `save-all`.
//!
//! Layout mirrors a Bukkit/Paper server directory so external tools (and the parity harness)
//! read AtomicMC worlds exactly like Paper's: `world/`, `world_nether/DIM-1/`,
//! `world_the_end/DIM1/`, each with `region/r.x.z.mca` (blocks + `block_entities`) and
//! `entities/r.x.z.mca`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use atomic_world::mca::{build_region_file, encode_chunks, MC_1_21_8_DATA_VERSION};
use atomic_world::running::{At, Moved, Tick};
use atomic_world::{ChunkPos, Dimension, DimensionKind, World};

use super::entity_nbt::{block_entity_nbt, block_state_nbt};
use super::nbt::{encode_root, write_named, Compound, Tag};
use super::selector::EntityKind;
use crate::tenant::{TenantInner, TenantRuntime};

fn dim_dir(root: &Path, dim: Dimension) -> std::path::PathBuf {
    match dim.kind {
        DimensionKind::Overworld => root.join("world"),
        DimensionKind::TheNether => root.join("world_nether").join("DIM-1"),
        DimensionKind::TheEnd => root.join("world_the_end").join("DIM1"),
    }
}

/// Block entity type id for the block at a block-entity position.
fn block_entity_id(state: u16) -> String {
    let name = atomic_data::block_def_for_state(state).name;
    if name.ends_with("shulker_box") {
        "minecraft:shulker_box".into()
    } else {
        format!("minecraft:{name}")
    }
}

impl TenantRuntime {
    /// Export this tenant's worlds to `root` (a per-tenant server directory).
    pub fn export_anvil(&self, root: &Path) -> std::io::Result<usize> {
        // Generating what is missing can take long. Nobody waits for it, and it is done on all threads.
        let wanted: Vec<_> = {
            let g = self.inner.lock();
            World::FIRST.dimensions().into_iter().filter_map(|dim| Some((g.world_for(dim)?.source.clone(), chunks_of(&g, dim)))).collect()
        };
        for (source, chunks) in wanted {
            source.make(chunks);
        }
        // The world only waits until everything is collected, not for the compression and the disk.
        let regions = collect(&self.inner.lock(), root);
        let files = regions.len();
        for (path, chunks) in regions {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(path, build_region_file(chunks))?;
        }
        Ok(files)
    }
}

/// Region files to write: where, and the uncompressed chunks in them.
type Regions = Vec<(PathBuf, Vec<(ChunkPos, Vec<u8>)>)>;

/// Sort chunks into the region files of a folder.
fn by_region(dir: &Path, chunks: Vec<(ChunkPos, Vec<u8>)>, out: &mut Regions) {
    let mut regions: BTreeMap<(i32, i32), Vec<(ChunkPos, Vec<u8>)>> = BTreeMap::new();
    for c in chunks {
        regions.entry((c.0.x.div_euclid(32), c.0.z.div_euclid(32))).or_default().push(c);
    }
    out.extend(regions.into_iter().map(|((x, z), l)| (dir.join(format!("r.{x}.{z}.mca")), l)));
}

/// Modified chunks, and those with block entities.
fn chunks_of(g: &TenantInner, dim: Dimension) -> BTreeSet<(i32, i32)> {
    let changed = g.world_for(dim).into_iter().flat_map(|w| w.chunks.keys().map(|c| (c.x, c.z)));
    let holding = g.block_entities.iter().filter(|(k, _)| k.0 == dim).map(|(k, _)| (k.1.x >> 4, k.1.z >> 4));
    changed.chain(holding).collect()
}

/// `SavedTick.saveTick`
fn ticks_nbt(l: &[Tick], name: impl Fn(u16) -> &'static str) -> Tag {
    let one = |&(x, y, z, what, left, priority): &Tick| {
        let mut c = Compound::new();
        c.put("i", Tag::String(format!("minecraft:{}", name(what))));
        c.put("p", Tag::Int(priority.into()));
        c.put("t", Tag::Int(left.clamp(i32::MIN.into(), i32::MAX.into()) as i32));
        c.put("x", Tag::Int(x));
        c.put("y", Tag::Int(y));
        c.put("z", Tag::Int(z));
        Tag::Compound(c)
    };
    Tag::List(l.iter().map(one).collect())
}

/// `PistonMovingBlockEntity.saveAdditional`
fn moved_nbt((x, y, z, m): &At<Moved>) -> Tag {
    let mut c = Compound::new();
    c.put("id", Tag::String("minecraft:piston".into()));
    c.put("x", Tag::Int(*x));
    c.put("y", Tag::Int(*y));
    c.put("z", Tag::Int(*z));
    c.put("blockState", Tag::Compound(block_state_nbt(m.state)));
    c.put("facing", Tag::Int(m.facing.into()));
    c.put("progress", Tag::Float(m.progress));
    c.put("extending", Tag::Byte(m.extending.into()));
    c.put("source", Tag::Byte(m.source.into()));
    c.put("keepPacked", Tag::Byte(0));
    Tag::Compound(c)
}

/// Everything the export writes, as the world is now.
fn collect(g: &TenantInner, root: &Path) -> Regions {
    let mut out = Regions::new();
    let views = g.entity_views();
    for dim in World::FIRST.dimensions() {
        let Some(world) = g.world_for(dim) else { continue };
        let base = dim_dir(root, dim);
        let mut running = world.running(g.meta.world_age.max(0) as u64).by_chunk();

        let mut chunk_bes: BTreeMap<(i32, i32), Vec<Tag>> = BTreeMap::new();
        for (&(bdim, pos), be) in g.block_entities.iter() {
            if bdim != dim {
                continue;
            }
            let mut c = block_entity_nbt(be);
            if let Some(extra) = g.block_entity_extra.get(&(bdim, pos)) {
                for (k, v) in &extra.0 {
                    c.put(k.clone(), v.clone());
                }
            }
            if let Some(song) = g.block_entities.song_ticks(&(dim, pos)) {
                c.put("ticks_since_song_started", Tag::Long(song as i64));
            }
            let id = block_entity_id(world.get_block(pos));
            match id.as_str() {
                "minecraft:comparator" => {
                    c.put("OutputSignal", Tag::Int(world.comparator_output(pos) as i32));
                }
                "minecraft:crafter" => {
                    c.put("crafting_ticks_remaining", Tag::Int(g.block_entities.crafting_left(&(dim, pos)) as i32));
                }
                // They are not among these, see `moved_nbt`.
                "minecraft:moving_piston" => continue,
                _ => {}
            }
            c.put("id", Tag::String(id));
            c.put("x", Tag::Int(pos.x));
            c.put("y", Tag::Int(pos.y));
            c.put("z", Tag::Int(pos.z));
            c.put("components", Tag::Compound(Compound::new()));
            c.put("keepPacked", Tag::Byte(0));
            chunk_bes.entry((pos.x.div_euclid(16), pos.z.div_euclid(16))).or_default().push(Tag::Compound(c));
        }
        let mut all = chunks_of(g, dim);
        // Water can also flow where nothing has changed yet.
        all.extend(running.iter().filter(|(_, r)| !r.is_still()).map(|(c, _)| (c.x, c.z)));
        let chunks = all
            .into_iter()
            .map(|(x, z)| {
                let mut extra = Vec::new();
                let mut bes = chunk_bes.remove(&(x, z)).unwrap_or_default();
                let r = running.remove(&ChunkPos { x, z }).unwrap_or_default();
                bes.extend(r.pistons.iter().map(moved_nbt));
                write_named("block_ticks", &ticks_nbt(&r.blocks, |b| atomic_data::BLOCKS[b as usize].name), &mut extra);
                write_named("fluid_ticks", &ticks_nbt(&r.fluids, atomic_world::fluids::name), &mut extra);
                write_named("block_entities", &Tag::List(bes), &mut extra);
                (ChunkPos { x, z }, extra)
            })
            .collect();
        by_region(&base.join("region"), encode_chunks(world, chunks), &mut out);

        // Entities (players are saved separately, as in vanilla).
        let mut ent_chunks: BTreeMap<(i32, i32), Vec<Tag>> = BTreeMap::new();
        for e in views.iter().filter(|e| e.dim == dim && e.kind != EntityKind::Player) {
            let mut c = Compound::new();
            c.put("id", Tag::String(format!("minecraft:{}", e.type_name)));
            for (k, v) in g.entity_nbt(e, false).0 {
                c.put(k, v);
            }
            let key = ((e.pos.0.floor() as i32).div_euclid(16), (e.pos.2.floor() as i32).div_euclid(16));
            ent_chunks.entry(key).or_default().push(Tag::Compound(c));
        }
        let chunks = ent_chunks
            .into_iter()
            .map(|((x, z), ents)| {
                let mut root_c = Compound::new();
                root_c.put("DataVersion", Tag::Int(MC_1_21_8_DATA_VERSION));
                root_c.put("Position", Tag::IntArray(vec![x, z]));
                root_c.put("Entities", Tag::List(ents));
                (ChunkPos { x, z }, encode_root(&root_c))
            })
            .collect();
        by_region(&base.join("entities"), chunks, &mut out);
    }
    out
}
