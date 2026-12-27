//! Parrots on the shoulders of players (`Player.setEntityOnShoulder`).

use super::nbt::{Compound, Tag};
use crate::mob::Rng;
use crate::tenant::{ConnectedPlayer, TenantInner, TenantRuntime};
use atomic_world::physics::Aabb;
use atomic_world::Dimension;

/// Who sits on the left and the right one, and since when.
#[derive(Debug, Clone, Default)]
pub struct Shoulders {
    pub on: [Option<Compound>; 2],
    since: i64,
}

impl Shoulders {
    pub fn save(&self) -> Vec<Option<String>> {
        self.on.iter().map(|c| c.as_ref().map(|c| super::nbt::to_snbt(&Tag::Compound(c.clone())))).collect()
    }

    pub fn load(l: &[Option<String>]) -> Option<Box<Self>> {
        let on = [0, 1].map(|i| l.get(i)?.as_ref().and_then(|s| super::nbt::parse_snbt_compound(s).ok()));
        on.iter().any(Option::is_some).then(|| Box::new(Shoulders { on, since: 0 }))
    }

    /// Something that changes with who sits there.
    pub fn key(&self, side: usize) -> i32 {
        let name = |c: &Compound| match c.get("UUID") {
            Some(Tag::IntArray(a)) => a.iter().fold(7i32, |h, v| h.wrapping_mul(31).wrapping_add(*v)) | 1,
            _ => 1,
        };
        self.on[side].as_ref().map_or(0, name)
    }
}

pub fn key(p: &ConnectedPlayer, side: usize) -> i32 {
    p.shoulders.as_ref().map_or(0, |s| s.key(side))
}

/// Whom parrots can sound like.
const IMITATED: [&str; 37] = [
    "blaze",
    "bogged",
    "breeze",
    "cave_spider",
    "creaking",
    "creeper",
    "drowned",
    "elder_guardian",
    "ender_dragon",
    "endermite",
    "evoker",
    "ghast",
    "guardian",
    "hoglin",
    "husk",
    "illusioner",
    "magma_cube",
    "phantom",
    "piglin",
    "piglin_brute",
    "pillager",
    "ravager",
    "shulker",
    "silverfish",
    "skeleton",
    "slime",
    "spider",
    "stray",
    "vex",
    "vindicator",
    "warden",
    "witch",
    "wither",
    "wither_skeleton",
    "zoglin",
    "zombie",
    "zombie_villager",
];

fn imitation(kind: &str) -> String {
    format!("entity.parrot.imitate.{}", if kind == "cave_spider" { "spider" } else { kind })
}

/// `Parrot.getAmbient`: now and then a monster nobody has seen.
pub fn ambient(peaceful: bool, r: &mut Rng) -> String {
    if !peaceful && r.int(1000) == 0 {
        imitation(IMITATED[r.int(IMITATED.len() as i32) as usize])
    } else {
        "entity.parrot.ambient".into()
    }
}

/// `Parrot.getPitch`
pub fn pitch(r: &mut Rng) -> f32 {
    (r.f32() - r.f32()) * 0.2 + 1.0
}

/// `Parrot.imitateNearbyMobs`: the sound of a monster around a box.
pub fn imitate(g: &TenantInner, dim: Dimension, b: &Aabb, r: &mut Rng) -> Option<String> {
    if r.int(2) != 0 {
        return None;
    }
    let b = b.inflate(20.0);
    let near = |m: &&crate::mob_ai::WorldMob| {
        m.dimension == dim
            && m.health > 0.0
            && IMITATED.contains(&m.def().name)
            && super::dispenser::mob_box(m).intersects(&b)
    };
    let l: Vec<_> = g.mobs.iter().filter(near).collect();
    let m = l.get(r.int(l.len().max(1) as i32) as usize)?;
    m.ext.as_ref().is_none_or(|e| !e.silent).then(|| imitation(m.def().name))
}

impl TenantRuntime {
    /// `ShoulderRidingEntity.setEntityOnShoulder`; whether there was room.
    pub(crate) fn onto_shoulder(&self, g: &mut TenantInner, bird: i32, eid: i32) -> bool {
        let now = g.meta.world_age;
        let wet = self.water_contact(g, eid).0;
        let Some(p) = g.players.get(&eid) else { return false };
        let sides = p.shoulders.as_ref().map_or([true; 2], |s| [s.on[0].is_none(), s.on[1].is_none()]);
        let Some(side) = sides.iter().position(|free| *free) else { return false };
        if p.riding_vehicle.is_some() || !p.on_ground || wet || p.moves.frozen > 0 {
            return false;
        }
        let Some(view) = g.entity_view(bird) else { return false };
        let mut c = g.entity_nbt(&view, false);
        c.put("id", Tag::String(format!("minecraft:{}", view.type_name)));
        let Some(p) = g.players.get_mut(&eid) else { return false };
        let s = p.shoulders.get_or_insert_with(Default::default);
        s.on[side] = Some(c);
        s.since = now;
        if let Some(i) = crate::mob::index_of(g, bird) {
            g.mobs.remove(i);
        }
        g.survival_dirty = true;
        true
    }

    /// `removeEntitiesOnShoulder`
    pub(crate) fn off_shoulders(&self, g: &mut TenantInner, eid: i32) {
        let now = g.meta.world_age;
        let Some(p) = g.players.get_mut(&eid) else { return };
        if p.shoulders.as_ref().is_none_or(|s| s.since + 20 >= now) {
            return;
        }
        let Some(s) = p.shoulders.take() else { return };
        let (dim, at, owner) = (p.dimension, [p.x, p.y + 0.7f32 as f64, p.z], p.uuid);
        for mut c in s.on.into_iter().flatten() {
            let kind = c.get("id").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:").to_string();
            let uuid = super::entity_state::uuid_from(c.get("UUID")).unwrap_or_else(uuid::Uuid::new_v4);
            c.remove("Pos");
            c.put("Owner", super::entity_nbt::uuid_tag(owner));
            self.load_entity(g, &kind, uuid, dim, at, &c);
        }
        g.survival_dirty = true;
    }

    /// `Player.aiStep`: they chatter, and leave when their player flies, falls, swims or sleeps.
    pub(crate) fn tick_shoulders(&self, g: &mut TenantInner) {
        let now = g.meta.world_age as u64;
        let ids: Vec<i32> = g.players.values().filter(|p| p.shoulders.is_some()).map(|p| p.entity_id).collect();
        for eid in ids {
            let Some(p) = g.players.get(&eid) else { continue };
            let (dim, at, b) = (p.dimension, (p.x, p.y, p.z), super::player_move::bb(p));
            let leaves = p.vitals.fall_distance > 0.5
                || p.moves.contact[0]
                || p.flying
                || p.sleep.bed.is_some()
                || p.moves.frozen > 0
                || p.gamemode == 3;
            let quiet = |c: &Compound| c.get("Silent").and_then(Tag::as_f64).is_some_and(|v| v != 0.0);
            let birds = p.shoulders.as_ref().map_or(0, |s| s.on.iter().flatten().filter(|c| !quiet(c)).count());
            let mut r = Rng(now.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (eid as u64) << 21);
            r.next();
            for _ in 0..birds {
                if r.int(200) == 0 {
                    let (sound, vol) = match imitate(g, dim, &b, &mut r) {
                        Some(s) => (s, 0.7),
                        None => (ambient(g.settings.difficulty == 0, &mut r), 1.0),
                    };
                    let pitch = pitch(&mut r);
                    g.play_sound(dim, at, &sound, 7, vol, pitch, None, self.compression());
                }
            }
            if leaves {
                self.off_shoulders(g, eid);
            }
        }
    }
}
