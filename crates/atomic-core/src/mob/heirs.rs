//! What becomes of two animals that found each other (`getBreedOffspring`, `canMate`).

use super::beasts;
use super::Rng;
use crate::mob_ai::{MobExtra, WorldMob};
use crate::vanilla::attributes::{attr, get, get_mut, AttrHolder};
use crate::vanilla::nbt::Tag;

/// Which kinds a kind looks for company among.
pub fn suits(me: &str, other: &str) -> bool {
    match me {
        "horse" | "donkey" => matches!(other, "horse" | "donkey"),
        "mule" | "skeleton_horse" | "zombie_horse" => false,
        "llama" | "trader_llama" => matches!(other, "llama" | "trader_llama"),
        _ => me == other,
    }
}

/// `canParent`
pub fn may_parent(m: &WorldMob) -> bool {
    match m.def().name {
        "horse" | "donkey" | "llama" | "trader_llama" => {
            let whole = m.health >= super::attribute(m, attr::MAX_HEALTH) as f32;
            m.rider.is_none() && m.vehicle.is_none() && m.tame() && !m.is_baby && whole
        }
        "cat" => m.tame(),
        "wolf" => m.tame() && !m.sitting,
        _ => true,
    }
}

/// The kind of the child.
pub fn kind_of(a: &str, b: &str) -> &'static str {
    if a != b && matches!(a, "horse" | "donkey") {
        return "mule";
    }
    atomic_data::entity_id_by_name(a).and_then(atomic_data::entity_def).map_or("", |d| d.name)
}

/// `DyeColor.getMixedColor`: what the dyes give, or either of them.
fn mixed(a: u8, b: u8, r: &mut Rng) -> u8 {
    const WHITE: u8 = 0;
    const MIXED: [(u8, u8, u8); 9] = [
        (14, 4, 1),
        (11, WHITE, 3),
        (14, WHITE, 6),
        (13, WHITE, 5),
        (15, WHITE, 7),
        (7, WHITE, 8),
        (11, 13, 9),
        (11, 14, 10),
        (10, 6, 2),
    ];
    let found = MIXED.iter().find(|m| (m.0, m.1) == (a, b) || (m.1, m.0) == (a, b));
    found.map_or_else(|| if r.bool() { a } else { b }, |m| m.2)
}

/// `AbstractHorse.createOffspringAttribute`
fn between(a: f64, b: f64, lo: f64, hi: f64, r: &mut Rng) -> f64 {
    let (a, b) = (a.clamp(lo, hi), b.clamp(lo, hi));
    let spread = (a - b).abs() + 0.15 * (hi - lo) * 2.0;
    let v = (a + b) / 2.0 + spread * ((r.f64() + r.f64() + r.f64()) / 3.0 - 0.5);
    if v > hi {
        hi - (v - hi)
    } else if v < lo {
        lo + (lo - v)
    } else {
        v
    }
}

fn base(m: &WorldMob, a: u8) -> f64 {
    let own = m.ext.as_ref().and_then(|e| get(&e.attributes, a)).and_then(|o| o.base);
    own.unwrap_or_else(|| crate::vanilla::attributes::default_base(AttrHolder::Mob(m.entity_type_id), a))
}

fn gene(m: &WorldMob, r: &mut Rng) -> String {
    let k = if r.bool() { "MainGene" } else { "HiddenGene" };
    let n =
        m.keep.as_ref().and_then(|k| k.nbt.as_ref()).and_then(|n| n.get(k)).and_then(Tag::as_str).unwrap_or("normal");
    n.trim_start_matches("minecraft:").to_string()
}

/// `Panda.setAttributes`
pub fn panda_build(m: &mut WorldMob) {
    let v = super::pandas::variant(m);
    if v == "weak" {
        get_mut(&mut m.ext_mut().attributes, attr::MAX_HEALTH).base = Some(10.0);
    }
    if v == "lazy" {
        get_mut(&mut m.ext_mut().attributes, attr::MOVEMENT_SPEED).base = Some(0.07f32 as f64);
    }
}

/// What a child gets from its parents. `wild` is the look of a rabbit from around here.
pub fn takes_after(baby: &mut WorldMob, a: &WorldMob, b: &WorldMob, wild: i32) {
    let mut r = Rng(baby.uuid.as_u128() as u64);
    r.next();
    let either = |r: &mut Rng, x: i32, y: i32| if r.bool() { x } else { y };
    let name = baby.def().name;
    match name {
        "goat" | "axolotl" => return beasts::takes_after(baby, a, b),
        "cow" | "chicken" | "pig" | "fox" => baby.variant = either(&mut r, a.variant, b.variant),
        "wolf" | "cat" => {
            baby.variant = either(&mut r, a.variant, b.variant);
            baby.color = if a.tame() { mixed(a.color, b.color, &mut r) } else { 14 };
            if name == "wolf" {
                let l = ["angry", "big", "classic", "cute", "grumpy", "puglin", "sad"];
                let v = l[r.int(l.len() as i32) as usize];
                super::raids::set_note(baby, "sound_variant", Tag::String(format!("minecraft:{v}")));
            }
        }
        "sheep" => {
            baby.color = mixed(a.color, b.color, &mut r);
            baby.extra = MobExtra::Sheep { sheared: false };
        }
        "rabbit" => baby.variant = if r.int(20) == 0 { wild } else { either(&mut r, b.variant, a.variant) },
        "mooshroom" => {
            baby.variant = if a.variant == b.variant && r.int(1024) == 0 {
                1 - a.variant
            } else {
                either(&mut r, a.variant, b.variant)
            };
        }
        "panda" => {
            let (x, y) = if r.bool() { (a, b) } else { (b, a) };
            let mut genes = [gene(x, &mut r), gene(y, &mut r)];
            for g in &mut genes {
                if r.int(32) == 0 {
                    *g = super::birth::any_gene(&mut r).into();
                }
            }
            for (k, g) in ["MainGene", "HiddenGene"].into_iter().zip(genes) {
                super::raids::set_note(baby, k, Tag::String(g));
            }
            panda_build(baby);
        }
        _ => {}
    }
    if matches!(name, "horse" | "donkey" | "mule" | "llama" | "trader_llama") {
        // MIN_HEALTH and so on: the least and the most a horse can be born with
        for (k, lo, hi) in [
            (attr::MAX_HEALTH, 15.0, 30.0),
            (attr::JUMP_STRENGTH, 0.4f32 as f64, 1.0),
            (attr::MOVEMENT_SPEED, 0.1125, 0.3375),
        ] {
            let v = between(base(a, k), base(b, k), lo, hi, &mut r);
            get_mut(&mut baby.ext_mut().attributes, k).base = Some(v);
        }
        baby.health = baby.health.min(super::attribute(baby, attr::MAX_HEALTH) as f32);
    }
    match name {
        "horse" => {
            let coat = match r.int(9) {
                0..4 => a.variant & 255,
                4..8 => b.variant & 255,
                _ => r.int(7),
            };
            let marks = match r.int(5) {
                0 | 1 => a.variant >> 8 & 255,
                2 | 3 => b.variant >> 8 & 255,
                _ => r.int(5),
            };
            baby.variant = coat | marks << 8;
        }
        "llama" | "trader_llama" => {
            let most = a.strength().max(b.strength()).max(1) as i32;
            let strength = r.int(most) + 1 + (r.f32() < 0.03) as i32;
            baby.keep_mut().strength = strength.clamp(1, 5) as u8;
            baby.variant = either(&mut r, a.variant, b.variant);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dyes_mix_or_one_of_them_wins() {
        let mut r = Rng(7);
        assert_eq!(mixed(14, 4, &mut r), 1);
        assert_eq!(mixed(4, 14, &mut r), 1);
        assert!((0..20).all(|_| matches!(mixed(12, 15, &mut r), 12 | 15)));
    }

    #[test]
    fn foals_stay_within_what_horses_can_be() {
        let mut r = Rng(3);
        assert!((0..500).all(|_| (15.0..=30.0).contains(&between(30.0, 15.0, 15.0, 30.0, &mut r))));
    }
}
