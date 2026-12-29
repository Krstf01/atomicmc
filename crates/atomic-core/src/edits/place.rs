//! Puts what was worked out into the world, a few milliseconds at a time, and keeps what was there before.

use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::cmd_world::{default_block_entity, default_block_entity_extra};
use crate::vanilla::entity_nbt::be_nbt;
use crate::vanilla::nbt::{Compound, Tag, parse_snbt_compound};
use crate::vanilla::selector::{EntityKind, EntityView};
use atomic_data::state_props::has_block_entity;
use atomic_data::state_to_block_id;
use atomic_edit::{BiomeEdit, Frozen, Shape, Turn};
use atomic_protocol::types::BlockPos;
use atomic_world::bulk::SectionEdit;
use atomic_world::overlay::each_bit;
use atomic_world::section::SectionStorage;
use atomic_world::{ChunkPos, Dimension};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

/// Players get single blocks up to this many in a chunk, and the whole chunk otherwise.
const SINGLE: usize = 1024;
/// Up to this many blocks, light is brought up to date from block to block.
const FEW: u64 = 4096;

/// Data of a block entity.
#[derive(Clone)]
enum Data {
    Text(Arc<str>),
    Tags(Compound),
}

struct Entity {
    /// The one it was before, if it only comes back.
    id: Option<Uuid>,
    at: [f64; 3],
    nbt: Compound,
}

/// Something that can be put into the world, and be taken back afterwards.
pub(super) struct Step {
    pub dim: Dimension,
    pub changed: u64,
    pub bytes: usize,
    pub at: Instant,
    sections: Vec<SectionEdit>,
    /// Whether light is different after each of the sections.
    lights: Vec<bool>,
    /// Block entities that go away, and those that come.
    remove: Vec<BlockPos>,
    place: Vec<(BlockPos, Option<Data>)>,
    biomes: Vec<BiomeEdit>,
    spawn: Vec<Entity>,
    /// Entities that go away: those of a region, and single ones.
    clear: Option<Arc<Shape>>,
    discard: Vec<Uuid>,
}

fn bytes(s: &SectionEdit) -> usize {
    let own = match &s.old.storage {
        SectionStorage::Uniform(_) => 64,
        SectionStorage::Paletted { palette, data, .. } => 96 + palette.len() * 2 + data.len() * 8,
        SectionStorage::Direct(_) => 8300,
    };
    std::mem::size_of::<SectionEdit>() + own + if s.bits.is_some() { 528 } else { 0 }
}

/// How entities stand after a turn, and where they hang.
fn turned(mut nbt: Compound, at: [f64; 3], turn: Option<Turn>) -> Compound {
    let cell = at.map(|v| v.floor() as i32);
    if nbt.get("block_pos").is_some() {
        nbt.put("block_pos", Tag::IntArray(cell.to_vec()));
    }
    let Some(t) = turn else { return nbt };
    if let Some(Tag::List(l)) = nbt.get("Rotation") {
        if let [yaw, pitch] = l[..].iter().filter_map(Tag::as_f64).collect::<Vec<_>>()[..] {
            let (sin, cos) = yaw.to_radians().sin_cos();
            // Far away the corner of a block does not matter.
            let far = |v: [f64; 3]| t.point(v.map(|v| (v * 1e6) as i32)).map(f64::from);
            let d = far([-sin, 0.0, cos]);
            if d[0] != 0.0 || d[2] != 0.0 {
                let yaw = (-d[0]).atan2(d[2]).to_degrees();
                nbt.put("Rotation", Tag::List(vec![Tag::Float(yaw as f32), Tag::Float(pitch as f32)]));
            }
        }
    }
    const SIDES: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
    const LEVEL: [[i32; 3]; 4] = [[0, 0, 1], [-1, 0, 0], [0, 0, -1], [1, 0, 0]];
    for (key, sides) in [("Facing", &SIDES[..]), ("facing", &LEVEL[..])] {
        let old = nbt.get(key).and_then(Tag::as_f64).and_then(|v| sides.get(v as usize));
        if let Some(i) = old.and_then(|d| sides.iter().position(|s| *s == t.point(*d))) {
            nbt.put(key, Tag::Byte(i as i8));
        }
    }
    nbt
}

/// Everything but players within a region, with its data.
pub(super) fn entities(g: &TenantInner, dim: Dimension, r: &Shape) -> Vec<(EntityView, Compound)> {
    let inside = |v: &EntityView| {
        let at = [v.pos.0, v.pos.1, v.pos.2].map(|v| v.floor() as i32);
        v.dim == dim && v.kind != EntityKind::Player && r.has(at)
    };
    let with = |v: EntityView| {
        let mut c = g.entity_nbt(&v, false);
        c.put("id", Tag::String(format!("minecraft:{}", v.type_name)));
        (v, c)
    };
    g.entity_views().into_iter().filter(inside).map(with).collect()
}

impl Step {
    pub fn new(
        w: &Frozen,
        sections: Vec<SectionEdit>,
        nbt: Vec<([i32; 3], Arc<str>)>,
        biomes: Vec<BiomeEdit>,
        spawn: Vec<([f64; 3], Arc<str>)>,
        clear: Option<Arc<Shape>>,
        turn: Option<Turn>,
    ) -> Self {
        let min_y = w.dim.min_y();
        let mut data: FxHashMap<BlockPos, Arc<str>> = nbt.into_iter().map(|([x, y, z], n)| (BlockPos::new(x, y, z), n)).collect();
        // What is in each section: light, places to clear, places to fill, blocks, memory.
        let look = |e: &SectionEdit| {
            let (mut remove, mut place) = (Vec::new(), Vec::new());
            if e.old.any_state(has_block_entity) || e.new.any_state(has_block_entity) {
                let (old, new) = (e.old.to_dense(), e.new.to_dense());
                let mut one = |i: usize| {
                    let (a, b) = (old[i], new[i]);
                    let same = state_to_block_id(a) == state_to_block_id(b);
                    let p = e.place(min_y, i);
                    let known = data.get(&p).cloned();
                    if a == b && known.is_none() || same && known.is_none() {
                        return;
                    }
                    if has_block_entity(a) {
                        remove.push(p);
                    }
                    if has_block_entity(b) {
                        place.push((p, known.map(Data::Text)));
                    }
                };
                match &e.bits {
                    None => (0..4096).for_each(&mut one),
                    Some(b) => each_bit(b, &mut one),
                }
            }
            (e.lights(), remove, place, e.count() as u64, bytes(e))
        };
        let all: Vec<_> = sections.par_iter().map(look).collect();
        let (mut remove, mut place, mut lights) = (Vec::new(), Vec::new(), Vec::with_capacity(all.len()));
        let (mut changed, mut size) = (0, 0);
        for (l, r, p, n, b) in all {
            lights.push(l);
            remove.extend(r);
            place.extend(p);
            changed += n;
            size += b;
        }
        // Blocks that stay the same but have something else in them.
        place.iter().for_each(|(p, _)| drop(data.remove(p)));
        for (p, n) in data {
            remove.push(p);
            place.push((p, Some(Data::Text(n))));
        }
        let entity = |(at, n): ([f64; 3], Arc<str>)| {
            let mut nbt = parse_snbt_compound(&n).ok()?;
            ["UUID", "Pos", "Passengers", "leash"].iter().for_each(|k| drop(nbt.remove(k)));
            Some(Entity { id: None, at, nbt: turned(nbt, at, turn) })
        };
        let spawn: Vec<Entity> = spawn.into_iter().filter_map(entity).collect();
        size += biomes.len() * 200 + (spawn.len() + place.len()) * 512;
        Self {
            // The World is set by whoever knows it.
            dim: atomic_world::Dimension::OVERWORLD,
            changed,
            bytes: size,
            at: Instant::now(),
            sections,
            lights,
            remove,
            place,
            biomes,
            spawn,
            clear,
            discard: Vec::new(),
        }
    }

    /// Take these away.
    pub fn discard(entities: Vec<Uuid>) -> Self {
        Self {
            dim: atomic_world::Dimension::OVERWORLD,
            changed: entities.len() as u64,
            bytes: 1024 * entities.len(),
            at: Instant::now(),
            sections: Vec::new(),
            lights: Vec::new(),
            remove: Vec::new(),
            place: Vec::new(),
            biomes: Vec::new(),
            spawn: Vec::new(),
            clear: None,
            discard: entities,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sections.is_empty() && self.place.is_empty() && self.biomes.is_empty() && self.spawn.is_empty() && self.clear.is_none()
    }
}

/// A step on its way into the world. Each part of it becomes its own opposite.
pub(super) struct Placing {
    step: Step,
    /// How many block entities were taken away, sections placed and block entities put in.
    at: [usize; 3],
    /// Block entities as they were.
    old: Vec<(BlockPos, Option<Data>)>,
}

impl Placing {
    pub fn new(step: Step) -> Self {
        let old = Vec::with_capacity(step.remove.len());
        Self { step, at: [0; 3], old }
    }

    /// What takes it back.
    pub fn finish(self, dim: Dimension) -> Step {
        let Self { step: mut s, old, .. } = self;
        s.dim = dim;
        s.remove = std::mem::replace(&mut s.place, old).into_iter().map(|p| p.0).collect();
        s.at = Instant::now();
        s
    }
}

impl TenantRuntime {
    /// Go on until `end`; whether everything is in place.
    pub(super) fn place_some(&self, g: &mut TenantInner, dim: Dimension, p: &mut Placing, end: Instant) -> bool {
        let s = &mut p.step;
        let late = |n: usize| n % 32 == 31 && Instant::now() >= end;
        while let Some(pos) = s.remove.get(p.at[0]) {
            if late(p.at[0]) {
                return false;
            }
            p.at[0] += 1;
            p.old.push((*pos, be_nbt(g, dim, *pos).map(Data::Tags)));
            g.block_entities.remove(&(dim, *pos));
            g.block_entity_extra.remove(&(dim, *pos));
            g.campfires.remove(&(dim, *pos));
            g.world_for_mut(dim).container_signals.remove(pos);
        }
        let few = s.changed <= FEW;
        let seen = g.players.values().any(|p| p.dimension == dim);
        let from = p.at[1];
        let w = g.world_for_mut(dim);
        let min_y = dim.min_y();
        let mut full = false;
        while let Some(e) = s.sections.get_mut(p.at[1]) {
            if late(p.at[1] - from) {
                full = true;
                break;
            }
            w.write_section(e, false);
            if few && s.lights[p.at[1]] {
                // `write_section` left the light alone.
                let (old, new) = (e.old.to_dense(), e.new.to_dense());
                let mut one = |i: usize| {
                    if atomic_world::lighting::differs(old[i], new[i]) {
                        w.unlit.insert(e.place(min_y, i));
                    }
                };
                match &e.bits {
                    None => (0..4096).for_each(&mut one),
                    Some(b) => each_bit(b, &mut one),
                }
            }
            p.at[1] += 1;
        }
        let done = &mut s.sections[from..p.at[1]];
        if seen && !done.is_empty() {
            show(g, dim, done, &s.lights[from..p.at[1]], few);
        }
        done.iter_mut().for_each(|e| std::mem::swap(&mut e.old, &mut e.new));
        if dim != Dimension::OVERWORLD {
            g.survival_dirty = true;
        }
        if full {
            return false;
        }
        while let Some((pos, data)) = s.place.get(p.at[2]) {
            if late(p.at[2]) {
                return false;
            }
            p.at[2] += 1;
            let st = g.world_for_mut(dim).get_block(*pos);
            if let Some(b) = default_block_entity(st) {
                g.block_entities.insert((dim, *pos), b);
                if let Some(extra) = default_block_entity_extra(st) {
                    g.block_entity_extra.insert((dim, *pos), extra);
                }
            }
            let parsed;
            let nbt = match data {
                Some(Data::Tags(c)) => Some(c),
                Some(Data::Text(t)) => {
                    parsed = parse_snbt_compound(t).ok();
                    parsed.as_ref()
                }
                None => None,
            };
            if let Some(c) = nbt {
                self.set_block_entity(g, dim, *pos, c);
                g.block_changed(dim, *pos);
            }
            g.survival_dirty = true;
        }
        self.place_biomes(g, dim, &mut s.biomes);
        self.place_entities(g, dim, s);
        true
    }

    fn place_biomes(&self, g: &mut TenantInner, dim: Dimension, biomes: &mut [BiomeEdit]) {
        if biomes.is_empty() {
            return;
        }
        let w = g.world_for_mut(dim);
        let mut chunks = FxHashSet::default();
        for b in biomes {
            match b.new.clone() {
                Some(new) => drop(w.painted.insert((b.chunk, b.section), new)),
                None => drop(w.painted.remove(&(b.chunk, b.section))),
            }
            std::mem::swap(&mut b.old, &mut b.new);
            chunks.insert(b.chunk);
        }
        if dim.world.is_first() {
            g.keep_painted();
        }
        g.survival_dirty = true;
        for p in g.players.values().filter(|p| p.dimension == dim) {
            let l: Vec<ChunkPos> = chunks.iter().filter(|c| crate::vanilla::block_sync::has_chunk(p, **c)).copied().collect();
            for l in l.chunks(64) {
                if let Some(w) = g.world_for(dim) {
                    let _ = p.tx.try_send(w.encode_biomes(l, self.compression()));
                }
            }
        }
    }

    fn place_entities(&self, g: &mut TenantInner, dim: Dimension, s: &mut Step) {
        if s.clear.is_none() && s.discard.is_empty() && s.spawn.is_empty() {
            return;
        }
        let mut gone = s.clear.take().map_or_else(Vec::new, |r| entities(g, dim, &r));
        if !s.discard.is_empty() {
            let ids: FxHashSet<Uuid> = s.discard.drain(..).collect();
            for v in g.entity_views().into_iter().filter(|v| ids.contains(&v.uuid) && v.kind != EntityKind::Player) {
                let mut c = g.entity_nbt(&v, false);
                c.put("id", Tag::String(format!("minecraft:{}", v.type_name)));
                gone.push((v, c));
            }
        }
        // There can be thousands of these, so all of them go at once. The others keep their order: TNT needs it.
        let ids: FxHashSet<i32> = gone.iter().map(|(v, _)| v.eid).collect();
        g.mobs.retain(|e| !ids.contains(&e.entity_id));
        g.primed_tnts.retain(|e| !ids.contains(&e.entity_id));
        g.dropped_items.retain(|e| !ids.contains(&e.entity_id));
        g.xp_orbs.retain(|e| !ids.contains(&e.entity_id));
        for (v, _) in &gone {
            if !matches!(v.kind, EntityKind::Mob | EntityKind::Tnt | EntityKind::Item | EntityKind::XpOrb) {
                self.discard_entity_locked(g, v);
            }
        }
        for e in std::mem::take(&mut s.spawn) {
            let Some(kind) = e.nbt.get("id").and_then(Tag::as_str).map(|k| k.trim_start_matches("minecraft:").to_string()) else { continue };
            let id = e.id.unwrap_or_else(Uuid::new_v4);
            if self.load_entity(g, &kind, id, dim, e.at, &e.nbt).is_some() {
                s.discard.push(id);
            }
        }
        s.spawn = gone.into_iter().map(|(v, nbt)| Entity { id: Some(v.uuid), at: [v.pos.0, v.pos.1, v.pos.2], nbt }).collect();
        g.survival_dirty = true;
    }
}

/// Tell players about new sections.
fn show(g: &mut TenantInner, dim: Dimension, done: &[SectionEdit], lights: &[bool], few: bool) {
    let mut count: FxHashMap<ChunkPos, usize> = FxHashMap::default();
    done.iter().for_each(|e| *count.entry(e.chunk).or_default() += e.count());
    let min_y = dim.min_y();
    let mut light = g.edits.light.remove(&dim).unwrap_or_default();
    for (e, l) in done.iter().zip(lights) {
        if *l && !few {
            light.want(e.chunk);
        }
        // Whoever comes later gets the chunk as it is by then.
        if !g.world_for_mut(dim).pinned.contains_key(&e.chunk) {
            continue;
        }
        if count[&e.chunk] > SINGLE {
            light.send_again(e.chunk);
            continue;
        }
        let mut one = |i: usize| g.block_changed(dim, e.place(min_y, i));
        match &e.bits {
            None => (0..4096).for_each(&mut one),
            Some(b) => each_bit(b, &mut one),
        }
    }
    g.edits.light.insert(dim, light);
}
