//! Pigs and striders, steered with something on a stick (`ItemBasedSteering`), and what striders
//! think of the ground they stand on.

use super::goals::Goal;
use super::special::Special;
use super::{Cx, Rng};
use crate::mob_ai::WorldMob;
use crate::vanilla::attributes::{attr, get, get_mut, Modifier, Op};
use atomic_data::state_bits;
use atomic_protocol::types::BlockPos;
use atomic_world::overlay::TenantWorld;
use atomic_world::physics::Aabb;
use atomic_world::vredstone::tagged;

#[derive(Debug, Clone, Copy, Default)]
pub struct Steered {
    boosting: bool,
    time: i32,
    /// `boostTimeTotal`
    pub total: i32,
    /// `isSuffocating`: away from lava, striders shiver.
    pub cold: bool,
}

pub fn state(m: &WorldMob) -> Option<Steered> {
    match m.ai.as_ref().map(|a| a.special) {
        Some(Special::Steered(s)) => Some(s),
        _ => None,
    }
}

fn state_mut(m: &mut WorldMob) -> Option<&mut Steered> {
    match m.ai.as_mut().map(|a| &mut a.special) {
        Some(Special::Steered(s)) => Some(s),
        _ => None,
    }
}

/// Runs faster for a while, unless it already does.
pub fn boost(m: &mut WorldMob, r: &mut Rng) -> bool {
    match state_mut(m) {
        Some(s) if !s.boosting => {
            (s.boosting, s.time, s.total) = (true, 0, r.int(841) + 140);
            true
        }
        _ => false,
    }
}

/// `Strider.tick` before everything else, and `tickBoost` of whoever is steered.
pub fn begin(c: &mut Cx, no_ai: bool) {
    let id = c.id;
    let driven = c.m().rider.is_some() && c.g.driver(id).is_some();
    if let Some(s) = state_mut(c.mm()).filter(|s| driven && s.boosting) {
        s.time += 1;
        s.boosting = s.time <= s.total + 1;
    }
    if c.name() != "strider" {
        return;
    }
    let runs = |c: &Cx, f: fn(&Goal) -> bool| c.ai().goals.iter().any(|s| s.running && f(&s.goal));
    if runs(c, |g| matches!(g, Goal::Tempt { .. })) && c.rng().int(140) == 0 {
        c.say("entity.strider.happy");
    } else if runs(c, |g| matches!(g, Goal::Panic { .. })) && c.rng().int(60) == 0 {
        c.say("entity.strider.retreat");
    }
    if no_ai {
        return;
    }
    let p = c.pos();
    let on = BlockPos::new(p[0].floor() as i32, (p[1] - 0.2f32 as f64).floor() as i32, p[2].floor() as i32);
    let warm = tagged(c.state(c.block()), "strider_warm_blocks")
        || tagged(c.state(on), "strider_warm_blocks")
        || c.ai().lava_h > 0.0;
    let under =
        c.m().vehicle.and_then(|v| super::index_of(c.g, v)).and_then(|i| state(&c.g.mobs[i])).is_some_and(|s| s.cold);
    let cold = !warm || under;
    if state(c.m()).is_none_or(|s| s.cold == cold) {
        return;
    }
    let m = c.mm();
    if let Some(s) = state_mut(m) {
        s.cold = cold;
    }
    const ID: &str = "minecraft:suffocating";
    let has = m
        .ext
        .as_ref()
        .and_then(|e| get(&e.attributes, attr::MOVEMENT_SPEED))
        .is_some_and(|a| a.modifiers.iter().any(|x| x.id == ID));
    if cold != has {
        let l = &mut get_mut(&mut m.ext_mut().attributes, attr::MOVEMENT_SPEED).modifiers;
        l.retain(|x| x.id != ID);
        if cold {
            l.push(Modifier { id: ID.into(), amount: -0.34f32 as f64, op: Op::AddMultipliedBase });
        }
    }
}

/// How far down a strider gets: the surface of a lake of lava carries it (`LiquidBlock.SHAPE_STABLE`).
pub fn floats(w: &TenantWorld, b: &Aabb, down: f64) -> f64 {
    let mut left = down;
    let lava = |p: BlockPos| state_bits::fluid_kind(w.get_block(p)) == 2;
    let y = (b.min[1] + 1.0e-7).floor() as i32;
    for y in [y, y - 1] {
        let top = y as f64 + 0.5;
        if b.min[1] < top - 1.0e-7 || b.min[1] + left >= top {
            continue;
        }
        let cells = (b.min[0].floor() as i32..=(b.max[0] - 1.0e-7).floor() as i32)
            .flat_map(|x| (b.min[2].floor() as i32..=(b.max[2] - 1.0e-7).floor() as i32).map(move |z| (x, z)));
        let carried = cells.into_iter().any(|(x, z)| {
            let p = BlockPos::new(x, y, z);
            lava(p) && state_bits::fluid_amount(w.get_block(p)) == 8 && !lava(BlockPos::new(x, y + 1, z))
        });
        if carried {
            left = top - b.min[1];
        }
    }
    left.min(0.0)
}

/// `floatStrider`
pub fn after(c: &mut Cx) {
    if !c.ai().in_lava {
        return;
    }
    let b = c.block();
    let above = state_bits::fluid_kind(c.state(BlockPos::new(b.x, b.y + 1, b.z))) == 2;
    if c.m().y > b.y as f64 + 0.5 - 1.0e-5f32 as f64 && !above {
        c.aim().on_ground = true;
    } else {
        let v = c.vel();
        c.set_vel([v[0] * 0.5, v[1] * 0.5 + 0.05, v[2] * 0.5]);
    }
}
