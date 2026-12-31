//! Bringing Worlds in from their folders, and taking them out again.

use super::config::{FILE, WorldConfig};
use super::save::{self, Blocks, WorldSave, there};
use super::Realm;
use crate::features::{Settled, terrain};
use crate::survival_persist::hydrate_block_entities;
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::persist::{restore_block_extras, restore_entities};
use atomic_protocol::types::BlockPos;
use atomic_world::source::LevelType;
use atomic_world::world_map::WorldMap;
use atomic_world::{DimensionKind, World};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Files of terrain, by the kind of their dimension.
pub const MAPS: [&str; 3] = ["overworld.map", "the_nether.map", "the_end.map"];

/// Everything in the folder of a World.
pub struct Found {
    pub world: World,
    pub config: WorldConfig,
    maps: [Option<Arc<WorldMap>>; 3],
    save: Option<WorldSave>,
    blocks: Blocks,
    settled: Option<Settled>,
}

impl Found {
    /// `generates` says whether terrain is made for it, see [`crate::features`].
    pub fn read(folder: &Path, name: &str, generates: bool) -> Result<Self, String> {
        let mut config = WorldConfig::read(&folder.join(FILE))?;
        let mut maps = [None, None, None];
        for (slot, file) in maps.iter_mut().zip(MAPS) {
            let path = folder.join(file);
            *slot = match WorldMap::open(&path) {
                Ok(map) => Some(map),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            };
        }
        let (save, blocks) = save::read(folder)?;
        let settled = (!generates).then(|| {
            let kinds = [DimensionKind::Overworld, DimensionKind::TheNether, DimensionKind::TheEnd];
            let changed = kinds.into_iter().zip(&blocks).flat_map(|(kind, b)| b.chunks().map(move |c| (kind, c)));
            let (land, seen) = save.as_ref().map_or((None, &[][..]), |s: &WorldSave| (s.land.as_deref(), s.populated.as_slice()));
            Settled::new(land, seen, changed)
        });
        if config.spawn.is_none() && config.level == LevelType::Normal {
            // Looking for it takes a while. Better now than when everybody waits.
            let map = maps[config.entry as usize].as_ref();
            let source = terrain(config.entry, config.seed, config.level, map, settled.as_ref());
            config.spawn = super::make::find_spawn(&config, World::named(name), source);
        }
        Ok(Self { world: World::named(name), config, maps, save, blocks, settled })
    }
}

/// The Worlds in a folder beside the first one, by name.
pub fn list(folder: &Path) -> Result<BTreeMap<String, WorldConfig>, String> {
    let mut all = BTreeMap::new();
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(all),
        Err(e) => return Err(format!("{}: {e}", folder.display())),
    };
    for entry in entries.flatten() {
        let path = entry.path().join(FILE);
        let name = entry.file_name().to_string_lossy().into_owned();
        // Folders in the making begin with a dot.
        if name.starts_with('.') || !path.is_file() {
            continue;
        }
        if name == World::FIRST_NAME {
            return Err(format!("{}: the World {name} has the settings of the Instance, so it cannot have a file of its own", path.display()));
        }
        if !World::valid_name(&name) {
            return Err(format!("{}: {name:?} cannot be the name of a World. Use up to 32 lower case letters, digits, - and _", path.display()));
        }
        all.insert(name, WorldConfig::read(&path)?);
    }
    Ok(all)
}

impl TenantRuntime {
    /// Remember what the files say about a World, so that `network reload` only finds what others changed.
    pub(crate) fn know_world(&self, world: World, config: Option<WorldConfig>) {
        let Some(home) = &self.home else { return };
        let instance = home.instance();
        let mut known = instance.known_worlds.lock();
        match config {
            Some(config) => drop(known.insert(world.name().into(), config)),
            None => drop(known.remove(world.name())),
        }
    }

    /// Where the Worlds beside the first one are.
    pub(crate) fn worlds_folder(&self) -> Option<PathBuf> {
        self.home.as_ref().map(|home| home.instance().more_worlds.clone())
    }

    /// Bring in all Worlds of the Instance when it wakes up. One that cannot be read stays out, and its files as they are.
    pub(crate) fn wake_worlds(&self, g: &mut TenantInner) {
        let Some(folder) = self.worlds_folder() else { return };
        self.open_scene(g, World::FIRST);
        let all = match list(&folder) {
            Ok(all) => all,
            Err(why) => {
                tracing::error!("The Worlds beside {} stay closed. {why}", World::FIRST_NAME);
                return;
            }
        };
        for name in all.into_iter().filter(|(_, config)| config.loaded).map(|(name, _)| name) {
            match Found::read(&folder.join(&name), &name, g.features().world_generation) {
                Ok(found) => self.add_world(g, found),
                Err(why) => tracing::error!("The World {name} stays closed. {why}"),
            }
        }
    }

    pub(crate) fn add_world(&self, g: &mut TenantInner, found: Found) {
        let Found { world, config, maps, save, mut blocks, settled } = found;
        if g.worlds.has(world) {
            return;
        }
        let mut realm = Realm::new(world, config, maps);
        let save = save.unwrap_or_else(|| WorldSave { day_time: 1000, ..WorldSave::default() });
        (realm.day_time, realm.border, realm.weather, realm.fight) = (save.day_time, save.border, save.weather, save.fight);
        realm.weather.prepare();
        (realm.raining, realm.thundering) = (realm.weather.raining(), realm.weather.thundering());
        (realm.settled, realm.time_chosen) = (settled, save.time_chosen);
        let at = g.worlds.more.partition_point(|r| r.world.name() < world.name());
        g.worlds.more.insert(at, realm);
        g.settle_sky(world);
        for kind in [DimensionKind::Overworld, DimensionKind::TheNether, DimensionKind::TheEnd] {
            let changed = std::mem::take(&mut blocks[kind as usize]);
            let painted = crate::vanilla::cmd_more::painted(&save.painted, kind);
            if !changed.is_empty() || !painted.is_empty() {
                let w = g.worlds.get_mut(world.dimension(kind));
                changed.load(w);
                w.painted = painted;
            }
        }
        if let Some(realm) = g.worlds.realm_mut(world) {
            realm.saved = realm.mutations();
        }
        g.populated.add(world, &save.populated);
        for (key, state) in hydrate_block_entities(&save.block_entities, world) {
            g.block_entities.insert(key, state);
        }
        restore_block_extras(g, &save.block_entity_extra, world);
        g.resume(world, save.running);
        restore_entities(self, g, &save.entities, world);
        self.open_scene(g, world);
    }

    /// Take a World out of the running Instance, with everything in it. Nobody may be there any more.
    pub(crate) fn drop_world(&self, g: &mut TenantInner, world: World) {
        debug_assert!(!world.is_first());
        let stays = |d: atomic_world::Dimension| d.world != world;
        g.mobs.retain(|e| stays(e.dimension));
        g.vehicles.retain(|e| stays(e.dimension));
        g.dropped_items.retain(|e| stays(e.dimension));
        g.primed_tnts.retain(|e| stays(e.dimension));
        g.xp_orbs.retain(|e| stays(e.dimension));
        g.falling_blocks.retain(|e| stays(e.dimension));
        g.arrows.retain(|e| stays(e.dimension));
        g.generic_entities.retain(|e| stays(e.dimension));
        g.block_entities.forget(world);
        g.block_entity_extra.retain(|k, _| stays(k.0));
        g.campfires.retain(|k| stays(k.0));
        g.sculk.ears.retain(|k, _| stays(k.0));
        g.sculk.spreading.retain(|k, _| stays(k.0));
        g.unpopulated.retain(|k| stays(k.0));
        g.inhabited.retain(|k, _| stays(k.0));
        g.populated.forget(world);
        g.state.forced.retain(|f| stays(f.0));
        g.tickets.forget(world);
        g.state.raids.retain(|r| stays(r.dim()));
        g.worlds.more.retain(|r| r.world != world);
        self.close_scene(g, world);
        self.tidy_riding(g);
        g.survival_dirty = true;
    }
}

/// `(kind, x, y, z)` of a save as a place in a World.
pub fn key(world: World, kind: u8, x: i32, y: i32, z: i32) -> (atomic_world::Dimension, BlockPos) {
    (there(world, kind), BlockPos::new(x, y, z))
}
