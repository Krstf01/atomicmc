//! Happy ghasts, who carry players about and wait for whoever stands on them, and ghastlings,
//! which have a mind of their own until they are grown (`HappyGhast`).

use super::goals::{half, Pred, Tempt, PEACEFUL};
use super::special::Special;
use super::{wrap_degrees, yaw_to, Cx, Ent};
use crate::mob_ai::WorldMob;
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::attributes::attr;
use atomic_protocol::types::BlockPos;
use atomic_world::Dimension;

#[derive(Debug, Clone, Copy, Default)]
pub struct Happy {
    /// How it was when its mind was made up
    pub baby: bool,
    /// `serverStillTimeout`
    pub still: i32,
    /// `leashHolderTime`
    pub holds: u8,
}

pub fn state(m: &WorldMob) -> Option<Happy> {
    match m.ai.as_ref().map(|a| a.special) {
        Some(Special::Happy(h)) => Some(h),
        _ => None,
    }
}

pub fn state_mut(m: &mut WorldMob) -> Option<&mut Happy> {
    match m.ai.as_mut().map(|a| &mut a.special) {
        Some(Special::Happy(h)) => Some(h),
        _ => None,
    }
}

fn grown(m: &WorldMob) -> bool {
    m.def().name == "happy_ghast" && !m.is_baby
}

/// Grown ones do not think.
pub fn thinks(m: &WorldMob) -> bool {
    !grown(m)
}

/// `isOnStillTimeout`
pub fn waits(m: &WorldMob) -> bool {
    state(m).is_some_and(|h| h.still > 0)
}

fn harnessed(m: &WorldMob) -> bool {
    !m.worn(6).is_empty()
}

/// Whom it would follow: the snowball in a hand, or a harness as long as it wears none.
fn food(m: &WorldMob) -> Tempt {
    Tempt::Tag(if harnessed(m) || m.is_baby { "happy_ghast_food" } else { "happy_ghast_tempt_items" })
}

/// `TemptGoal.ForNonPathfinders.canUse`
pub fn tempted(c: &mut Cx, calm: &mut i32) -> i32 {
    if *calm > 0 {
        *calm -= 1;
        return 0;
    }
    let (item, range, p) = (food(c.m()), c.attr(attr::TEMPT_RANGE), c.pos());
    let l: Vec<Ent> = c.players().filter(|e| c.holds(e, item)).collect();
    c.nearest_of(l, PEACEFUL.range(range).blind(), p, Pred::Any).map_or(0, |e| e.id)
}

pub fn follows(c: &mut Cx, player: i32) {
    let Some(e) = c.ent(player) else { return };
    let p = c.pos();
    c.mm().yaw = yaw_to(e.x - p[0], e.z - p[2]);
    if c.dist2_to(&e) < 49.0 {
        c.aim().mv.wait();
        return;
    }
    let k = c.rng().f64();
    let to = [e.x, e.eye_y(), e.z];
    c.aim().mv.to([0, 1, 2].map(|i| p[i] + (to[i] - p[i]) * k), 1.0);
}

pub fn rest() -> i32 {
    half(100)
}

/// `customServerAiStep`: it stays around where it was left (`checkRestriction`).
pub fn step(c: &mut Cx) {
    let id = c.id;
    if c.g.holder_of(id).is_some() || !c.g.riding.passengers(id).is_empty() {
        return;
    }
    let r = if !c.m().is_baby && !harnessed(c.m()) { 64 } else { 32 };
    let b = c.block();
    let near = |h: BlockPos| {
        let d = [h.x - b.x, h.y - b.y, h.z - b.z].map(|v| v as i64 * v as i64);
        d.iter().sum::<i64>() < (r as i64 + 16).pow(2)
    };
    if !c.m().home().is_some_and(|(h, had)| had == r && near(h)) {
        c.mm().home = Some((b, r));
    }
}

/// `scanPlayerAboveGhast`
fn stood_on(g: &TenantInner, m: &WorldMob) -> bool {
    let (w, h, _) = super::dims(m);
    let (lo, hi) = (m.y + h - 1.0e-5f32 as f64, m.y + h * 1.5);
    let half = w / 2.0 + 1.0;
    g.players.values().any(|p| {
        if p.dimension != m.dimension || p.gamemode == 3 || p.riding_vehicle.is_some() {
            return false;
        }
        (p.x - m.x).abs() < half && (p.z - m.z).abs() < half && p.y >= lo && p.y < hi
    })
}

/// `setServerStillTimeout`; whoever sees it is told where exactly it stops.
fn stays_still(c: &mut Cx, ticks: i32) {
    let was = std::mem::replace(&mut state_mut(c.mm()).map_or(0, |h| std::mem::replace(&mut h.still, ticks)), 0);
    if was <= 0 && ticks > 0 {
        c.aim().sent.rode = true;
    }
}

/// The end of `tick`, and `continuousHeal`
pub fn tick(c: &mut Cx) {
    let Some(h) = state(c.m()) else { return };
    let t = c.ai().tick_count;
    if h.holds > 0 {
        if let Some(h) = state_mut(c.mm()) {
            h.holds -= 1;
        }
    }
    if h.still > 0 && t > 60 {
        stays_still(c, h.still - 1);
    }
    if !c.m().is_baby && stood_on(c.g, c.m()) {
        stays_still(c, 10);
    }
    if waits(c.m()) {
        // stopInPlace; it settles square with the world
        c.aim().mv.wait();
        c.set_vel([0.0; 3]);
        let yaw = c.m().yaw;
        let off = wrap_degrees(yaw - (yaw / 90.0).round() * 90.0);
        c.mm().yaw = yaw - off;
    }
    let max = super::attribute(c.m(), attr::MAX_HEALTH) as f32;
    if c.m().health < max {
        let b = c.block();
        let damp = c.dim == Dimension::Overworld && (c.g.raining && c.sky(b) || cloudy(c));
        if t % if damp { 20 } else { 600 } == 0 {
            c.mm().health = (c.m().health + 1.0).min(max);
        }
    }
}

/// `isInClouds`: clouds are four blocks thick and hang at 192.
fn cloudy(c: &Cx) -> bool {
    let y = c.m().y;
    y + c.dims().1 >= 192.0 && y <= 196.0
}

impl TenantRuntime {
    /// `addPassenger`, `removePassenger`: goggles down, goggles up.
    pub(crate) fn ghast_ridden(&self, g: &mut TenantInner, id: i32, on: bool) {
        let Some(i) = super::index_of(g, id).filter(|i| g.mobs[*i].def().name == "happy_ghast") else { return };
        let (dim, at) = (g.mobs[i].dimension, (g.mobs[i].x, g.mobs[i].y, g.mobs[i].z));
        let n = g.riding.passengers(id).len();
        let stood = stood_on(g, &g.mobs[i]);
        if let Some(h) = state_mut(&mut g.mobs[i]) {
            h.still = match (on, stood) {
                (false, _) => 10,
                (true, false) => 0,
                (true, true) => h.still.min(10),
            };
        }
        if n == on as usize {
            if !on {
                g.mobs[i].home = None;
            }
            let s =
                if on { "entity.happy_ghast.harness_goggles_down" } else { "entity.happy_ghast.harness_goggles_up" };
            g.play_sound(dim, at, s, 6, 1.0, 1.0, None, self.compression());
        }
    }
}
