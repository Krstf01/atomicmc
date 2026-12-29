//! What happens to the ground: grass, snow, trees, caves, and everything that is done column by column.

use crate::canvas::{Canvas, feature};
use crate::frozen::{Frozen, View};
use crate::kernel::Work;
use crate::mask::Mask;
use crate::noise::hash;
use crate::ops::MOST_LOOSE;
use crate::pattern::{Nbt, Pattern};
use crate::shape::{Marked, Shape, mark};
use crate::{Bounds, Result, SIDES, add};
use atomic_data::state_bits::{blocks_motion, fluid_kind};
use atomic_data::{block_def_for_state, default_state_by_name, state_props};
use atomic_world::ChunkPos;
use atomic_world::blocks::{self, AIR, DIRT, GRASS_BLOCK, STONE, WATER, is_air};
use rayon::prelude::*;

fn state(name: &str) -> u16 {
    default_state_by_name(name).unwrap_or(AIR)
}

/// Every column of a shape with its lowest and highest y, a canvas for each chunk, on all threads.
fn columns(
    w: &Frozen,
    shape: &Shape,
    mask: &Mask,
    seed: u64,
    f: impl Fn(&mut Canvas, i32, i32, i32, i32) + Sync,
) -> Work {
    let b = shape.bounds().meet(w.world());
    if b.is_empty() {
        return Work::default();
    }
    let (a, z) = b.chunks();
    let list: Vec<ChunkPos> = (a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect();
    w.prepare(&list);
    let one = |c: &ChunkPos| {
        let mut canvas = Canvas::new(w, mask, hash(seed, [c.x, 0, c.z]));
        for z in (c.z * 16).max(b.from[2])..=(c.z * 16 + 15).min(b.to[2]) {
            // The lowest and highest block of every column in this row.
            let mut ends = [(i32::MAX, i32::MIN); 16];
            if let Shape::Cuboid(b) = shape {
                (0..16)
                    .filter(|x| (b.from[0]..=b.to[0]).contains(&(c.x * 16 + x)))
                    .for_each(|x| ends[x as usize] = (b.from[1], b.to[1]));
            } else {
                for y in b.from[1]..=b.to[1] {
                    let mut bits = shape.row(c.x * 16, y, z, 16);
                    while bits != 0 {
                        let e = &mut ends[bits.trailing_zeros() as usize];
                        *e = (e.0.min(y), y);
                        bits &= bits - 1;
                    }
                }
            }
            for (x, (low, high)) in ends.into_iter().enumerate().filter(|(_, e)| e.0 <= e.1) {
                f(&mut canvas, c.x * 16 + x as i32, z, low.max(b.from[1]), high.min(b.to[1]));
            }
        }
        canvas.finish()
    };
    list.par_iter().map(one).reduce(Work::default, |a, b| Work {
        sections: [a.sections, b.sections].concat(),
        nbt: [a.nbt, b.nbt].concat(),
    })
}

/// Something one can stand on that is not a plant.
fn ground(st: u16) -> bool {
    blocks_motion(st) && !block_def_for_state(st).name.ends_with("_leaves")
}

fn top(c: &Canvas, x: i32, z: i32, low: i32, high: i32, fits: impl Fn(u16) -> bool) -> Option<i32> {
    let mut y = high;
    while y >= low {
        // Air is mostly passed 16 blocks at once.
        if y & 15 == 15 && c.uniform([x, y, z]).is_some_and(|st| !fits(st)) {
            y -= 16;
            continue;
        }
        if fits(c.get([x, y, z])) {
            return Some(y);
        }
        y -= 1;
    }
    None
}

pub fn overlay(w: &Frozen, shape: &Shape, mask: &Mask, p: &Pattern, seed: u64, above: bool) -> Work {
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        if let Some(y) = top(c, x, z, low, high, |s| !is_air(s)) {
            c.put([x, y + above as i32, z], p);
        }
    })
}

pub fn naturalize(w: &Frozen, shape: &Shape, mask: &Mask, seed: u64) -> Work {
    let natural = Mask::states(|s| {
        matches!(
            block_def_for_state(s).name,
            "grass_block"
                | "dirt"
                | "stone"
                | "coarse_dirt"
                | "podzol"
                | "rooted_dirt"
                | "mycelium"
                | "dirt_path"
                | "andesite"
                | "diorite"
                | "granite"
        )
    });
    let Mask::States(natural) = natural else { return Work::default() };
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        let mut deep = 0;
        let solid = |st: u16| !is_air(st) && blocks_motion(st);
        let boxed = matches!(shape, Shape::Cuboid(_));
        let mut covered = solid(c.get([x, high + 1, z]));
        let mut above = high + 1;
        while above > low {
            above -= 1;
            let y = above;
            if y & 15 == 15 && c.uniform([x, y, z]).is_some_and(is_air) {
                (covered, deep) = (false, 0);
                above -= 15;
                continue;
            }
            let st = c.get([x, y, z]);
            let open = !std::mem::replace(&mut covered, solid(st));
            if !covered || !(boxed || shape.has([x, y, z])) {
                deep = 0;
                continue;
            }
            // Only what is open to the sky begins with grass.
            if deep == 0 && !open {
                deep = 1;
            }
            if natural.has(st) {
                c.set(
                    [x, y, z],
                    match deep {
                        0 => GRASS_BLOCK,
                        1..=3 => DIRT,
                        _ => STONE,
                    },
                );
            }
            deep += 1;
        }
    })
}

/// What is left when so many layers are kept around everything that can be reached from outside.
pub fn inside(w: &Frozen, shape: &Shape, thickness: u32) -> Result<Option<Shape>> {
    let b = shape.bounds().meet(w.world());
    if b.volume() > 64 << 20 {
        return Err("64 million blocks is the limit for this".into());
    }
    let mask = Mask::All;
    let c = Canvas::new(w, &mask, 0);
    let size = b.size().map(|v| v as usize);
    let index = |p: [i32; 3]| {
        ((p[1] - b.from[1]) as usize * size[2] + (p[2] - b.from[2]) as usize) * size[0] + (p[0] - b.from[0]) as usize
    };
    // 1 is out in the open, 2 is part of the shell.
    let mut known = vec![0u8; b.volume() as usize];
    let mut next = Vec::new();
    let open = |p: [i32; 3]| !blocks_motion(c.get(p));
    shape.each(|p| {
        if b.has(p) && SIDES.iter().any(|d| !shape.has(add(p, *d))) {
            next.push(p);
        }
    });
    let mut shell = Vec::new();
    while let Some(p) = next.pop() {
        let k = &mut known[index(p)];
        if *k != 0 {
            continue;
        }
        if open(p) {
            *k = 1;
            next.extend(SIDES.iter().map(|d| add(p, *d)).filter(|q| b.has(*q) && shape.has(*q)));
        } else {
            *k = 2;
            shell.push(p);
        }
    }
    for _ in 1..thickness.min(256) {
        let mut more = Vec::new();
        for p in &shell {
            for q in SIDES.iter().map(|d| add(*p, *d)).filter(|q| b.has(*q) && shape.has(*q)) {
                if known[index(q)] == 0 {
                    known[index(q)] = 2;
                    more.push(q);
                }
            }
        }
        shell = more;
    }
    let mut out = Marked::default();
    if thickness == 0 {
        known.iter_mut().filter(|k| **k == 2).for_each(|k| *k = 0);
    }
    shape.each(|p| {
        if b.has(p) && known[index(p)] == 0 {
            mark(&mut out, p);
        }
    });
    Ok(Shape::marked(out))
}

pub fn smooth(w: &Frozen, shape: &Shape, mask: &Mask, times: u32, counts: &Mask) -> Work {
    let b = shape.bounds().meet(w.world());
    if b.is_empty() || b.size()[0] as u64 * b.size()[2] as u64 > 64 << 20 {
        return Work::default();
    }
    let size = [b.size()[0] as usize, b.size()[2] as usize];
    let (a, z) = b.chunks();
    w.prepare(&(a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect::<Vec<_>>());
    let all = Mask::All;
    // Only full blocks and the like make ground; grass on top moves with it.
    let height = |c: &Canvas, x: i32, z: i32| {
        let fits = |y: &i32| {
            let st = c.get([x, *y, z]);
            if counts.is_all() { ground(st) } else { counts.test(c, [x, *y, z]) }
        };
        (b.from[1]..=b.to[1]).rev().find(fits).unwrap_or(b.from[1])
    };
    let mut now: Vec<f32> = (0..size[1])
        .into_par_iter()
        .flat_map_iter(|z| {
            let c = Canvas::new(w, &all, 0);
            (0..size[0]).map(move |x| height(&c, b.from[0] + x as i32, b.from[2] + z as i32) as f32)
        })
        .collect();
    let old = now.clone();
    const WEIGHTS: [f32; 5] = [0.153, 0.248, 0.198, 0.248, 0.153];
    const SUM: f32 = 1.0;
    let weights = {
        let mut w = WEIGHTS;
        w[2] = SUM - 2.0 * (w[0] + w[1]);
        w
    };
    for _ in 0..times {
        let blur = |from: &[f32], dx: isize, dz: isize| -> Vec<f32> {
            (0..from.len())
                .into_par_iter()
                .with_min_len(4096)
                .map(|i| {
                    let (x, z) = ((i % size[0]) as isize, (i / size[0]) as isize);
                    (0..5)
                        .map(|k| {
                            let x = (x + dx * (k - 2)).clamp(0, size[0] as isize - 1) as usize;
                            let z = (z + dz * (k - 2)).clamp(0, size[1] as isize - 1) as usize;
                            from[z * size[0] + x] * weights[k as usize]
                        })
                        .sum()
                })
                .collect()
        };
        let half = blur(&now, 1, 0);
        now = blur(&half, 0, 1);
    }
    columns(w, shape, mask, 0, |c, x, z, _, _| {
        let i = (z - b.from[2]) as usize * size[0] + (x - b.from[0]) as usize;
        raise(c, x, z, b.from[1], old[i] as i32, now[i].round() as i32);
    })
}

/// Stretch or squeeze a column between `low` and its top `from`, so that this one gets to `to`.
pub fn raise(c: &mut Canvas, x: i32, z: i32, low: i32, from: i32, to: i32) {
    if from == to || from <= low {
        return;
    }
    let to = to.clamp(low, c.max_y());
    let above: Vec<u16> = (1..=2)
        .map(|d| c.get([x, from + d, z]))
        .take_while(|s| !is_air(*s) && !blocks_motion(*s) && fluid_kind(*s) == 0)
        .collect();
    let water = |st: u16| fluid_kind(st) != 0;
    let flooded = c.get([x, from + 1, z]);
    if to > from {
        let surface = c.get([x, from, z]);
        let k = f64::from(from - low) / f64::from(to - low);
        let new: Vec<u16> = (low..to).map(|y| c.get([x, low + (f64::from(y - low) * k) as i32, z])).collect();
        c.set([x, to, z], surface);
        for (y, st) in (low..to).zip(new) {
            // Layers near the top keep their thickness.
            let near = to - y;
            let st = if near <= 4 && from - near >= low { c.old([x, from - near, z]) } else { st };
            c.set([x, y, z], st);
        }
    } else {
        let n = from - to;
        for y in low.max(to - 4)..=to {
            let st = c.get([x, y + n, z]);
            c.set([x, y, z], st);
        }
        for y in to + 1..=from {
            c.set([x, y, z], if water(flooded) { flooded } else { AIR });
        }
    }
    for d in 0..above.len().max(if to > from { 0 } else { above.len() }) as i32 {
        let was = [x, from + 1 + d, z];
        if was[1] > to {
            c.set(was, AIR);
        }
    }
    for (d, st) in above.iter().enumerate() {
        c.set([x, to + 1 + d as i32, z], *st);
    }
}

pub fn fall(w: &Frozen, shape: &Shape, mask: &Mask, within: bool, leave: &Pattern, seed: u64) -> Work {
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        let mut to = low;
        if !within {
            while to > c.min_y() && is_air(c.get([x, to - 1, z])) {
                to -= 1;
            }
        }
        for y in low..=high {
            let p = [x, y, z];
            let st = c.get(p);
            if !shape.has(p) {
                if !is_air(st) {
                    to = y + 1;
                }
                continue;
            }
            if is_air(st) {
                continue;
            }
            if to < y {
                c.put(p, leave);
                c.set([x, to, z], st);
            }
            to += 1;
        }
    })
}

pub fn flora(w: &Frozen, shape: &Shape, mask: &Mask, density: f64, seed: u64) -> Work {
    let of = |l: &[&str]| -> Vec<u16> { l.iter().map(|n| state(n)).filter(|s| *s != AIR).collect() };
    let flowers =
        of(&["dandelion", "poppy", "azure_bluet", "oxeye_daisy", "cornflower", "red_tulip", "white_tulip", "allium"]);
    let grass = of(&["short_grass", "short_grass", "short_grass", "fern"]);
    let sand = of(&["dead_bush", "dead_bush", "cactus"]);
    let nether = of(&["crimson_roots", "warped_roots", "nether_sprouts", "crimson_fungus", "warped_fungus"]);
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        let Some(y) = top(c, x, z, low, high, |s| !is_air(s)) else { return };
        if c.rng.unit() >= density || !c.air([x, y + 1, z]) {
            return;
        }
        let list = match block_def_for_state(c.get([x, y, z])).name {
            "grass_block" => {
                if c.rng.below(8) == 0 {
                    &flowers
                } else {
                    &grass
                }
            }
            "sand" | "red_sand" => &sand,
            "netherrack" | "crimson_nylium" | "warped_nylium" | "soul_soil" => &nether,
            _ => return,
        };
        let st = list[c.rng.below(list.len() as u32) as usize];
        if block_def_for_state(st).name == "cactus"
            && [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|d| !c.air([x + d[0], y + 1, z + d[1]]))
        {
            return;
        }
        c.set([x, y + 1, z], st);
    })
}

/// What people call trees, and the features they are.
const TREES: [(&str, &[&str]); 28] = [
    ("tree", &["oak"]),
    ("big", &["fancy_oak"]),
    ("bigtree", &["fancy_oak"]),
    ("redwood", &["spruce"]),
    ("sequoia", &["spruce"]),
    ("tallredwood", &["pine"]),
    ("megaredwood", &["mega_spruce"]),
    ("randomredwood", &["spruce", "pine", "mega_spruce", "mega_pine"]),
    ("tallbirch", &["super_birch_bees_0002"]),
    ("randbirch", &["birch", "super_birch_bees_0002"]),
    ("jungle", &["mega_jungle_tree"]),
    ("smalljungle", &["jungle_tree"]),
    ("randjungle", &["jungle_tree", "mega_jungle_tree"]),
    ("junglebush", &["jungle_bush"]),
    ("shortjungle", &["jungle_bush"]),
    ("swamp", &["swamp_oak"]),
    ("darkoak", &["dark_oak"]),
    ("redmushroom", &["huge_red_mushroom"]),
    ("brownmushroom", &["huge_brown_mushroom"]),
    ("randmushroom", &["huge_red_mushroom", "huge_brown_mushroom"]),
    ("chorus", &["chorus_plant"]),
    ("chorusplant", &["chorus_plant"]),
    ("tallmangrove", &["tall_mangrove"]),
    ("azalea", &["azalea_tree"]),
    ("warpedfungus", &["warped_fungus_planted"]),
    ("crimsonfungus", &["crimson_fungus_planted"]),
    ("paleoak", &["pale_oak"]),
    ("random", &["oak", "birch", "spruce", "fancy_oak", "jungle_tree", "acacia", "dark_oak", "cherry"]),
];

fn trees(kind: &str) -> Result<Vec<&'static str>> {
    let name = kind.trim_start_matches("minecraft:").to_ascii_lowercase();
    let known = atomic_world::worldgen::data::list("worldgen/configured_feature");
    let find = |n: &str| known.iter().find(|k| k.0 == n).map(|k| k.0);
    let l: Vec<&'static str> =
        match TREES.iter().find(|t| t.0 == name.replace('_', "")).filter(|_| find(&name).is_none()) {
            Some(t) => t.1.iter().filter_map(|n| find(n)).collect(),
            None => find(&name).into_iter().collect(),
        };
    if l.is_empty() { Err(format!("There is no tree {kind}")) } else { Ok(l) }
}

pub fn forest(
    mut c: Canvas,
    shape: &Shape,
    kind: &str,
    density: f64,
    entities: &mut Vec<([f64; 3], Nbt)>,
) -> Result<Work> {
    let l = trees(kind)?;
    let b = shape.bounds().meet(c.world().world());
    let expected = b.size()[0] as f64 * b.size()[2] as f64 * density;
    if expected > 200_000.0 {
        return Err("That would be more than 200,000 trees".into());
    }
    for z in b.from[2]..=b.to[2] {
        for x in b.from[0]..=b.to[0] {
            if c.rng.unit() >= density {
                continue;
            }
            let Some(y) = (b.from[1]..=b.to[1]).rev().find(|y| shape.has([x, *y, z]) && !is_air(c.get([x, *y, z])))
            else {
                continue;
            };
            // Not on top of another tree.
            if !ground(c.get([x, y, z])) || block_def_for_state(c.get([x, y, z])).name.ends_with("_log") {
                continue;
            }
            let (pick, seed) = (c.rng.below(l.len() as u32), c.rng.next());
            feature(&mut c, l[pick as usize], [x, y + 1, z], seed);
        }
    }
    entities.append(&mut c.entities);
    Ok(c.finish())
}

pub fn plant(mut c: Canvas, p: [i32; 3], kind: &str, entities: &mut Vec<([f64; 3], Nbt)>) -> Result<Work> {
    let l = trees(kind)?;
    // Most only grow on some places, and sometimes they are just unlucky.
    let p = if c.air(p) { p } else { add(p, [0, 1, 0]) };
    for _ in 0..10 {
        let (pick, seed) = (c.rng.below(l.len() as u32), c.rng.next());
        if feature(&mut c, l[pick as usize], p, seed) {
            entities.append(&mut c.entities);
            return Ok(c.finish());
        }
    }
    Err("That does not grow here".into())
}

pub fn pumpkins(mut c: Canvas, shape: &Shape, density: f64) -> Work {
    let b = shape.bounds().meet(c.world().world());
    let (leaves, pumpkin) = (state("oak_leaves"), state("pumpkin"));
    let leaves = atomic_data::block_state::with_property(leaves, "persistent", "true").unwrap_or(leaves);
    for z in b.from[2]..=b.to[2] {
        for x in b.from[0]..=b.to[0] {
            if c.rng.unit() >= density {
                continue;
            }
            let Some(y) = (b.from[1]..=b.to[1]).rev().find(|y| shape.has([x, *y, z]) && ground(c.get([x, *y, z])))
            else {
                continue;
            };
            if !matches!(block_def_for_state(c.get([x, y, z])).name, "grass_block" | "dirt" | "podzol" | "coarse_dirt")
                || !c.air([x, y + 1, z])
            {
                continue;
            }
            c.set([x, y, z], state("oak_log"));
            for _ in 0..20 {
                let p = [x + c.rng.below(5) as i32 - 2, y + 1, z + c.rng.below(5) as i32 - 2];
                if c.air(p) && ground(c.get(add(p, [0, -1, 0]))) {
                    let st = if c.rng.below(6) == 0 { pumpkin } else { leaves };
                    c.set(p, st);
                }
            }
        }
    }
    c.finish()
}

/// Worms that eat their way through stone.
pub fn caves(mut c: Canvas, shape: &Shape, size: u32, chance: f64) -> Work {
    let b = shape.bounds().meet(c.world().world());
    let (a, z) = b.chunks();
    let air = state("cave_air");
    for cx in a.x..=z.x {
        for cz in a.z..=z.z {
            if c.rng.unit() >= chance {
                continue;
            }
            for _ in 0..1 + c.rng.below(3) {
                let mut p = [
                    f64::from(cx * 16 + c.rng.below(16) as i32),
                    f64::from(b.from[1]) + c.rng.unit() * f64::from(b.size()[1]),
                    f64::from(cz * 16 + c.rng.below(16) as i32),
                ];
                let (mut turn, mut tilt) = (c.rng.unit() * std::f64::consts::TAU, (c.rng.unit() - 0.5) / 4.0);
                let wide = 1.0 + c.rng.unit() * 2.5;
                let len = 24 + c.rng.below(size.clamp(1, 256) * 8);
                for step in 0..len {
                    let r = wide * (0.4 + (f64::from(step) / f64::from(len) * std::f64::consts::PI).sin());
                    p = [p[0] + turn.cos() * tilt.cos(), p[1] + tilt.sin(), p[2] + turn.sin() * tilt.cos()];
                    turn += (c.rng.unit() - 0.5) * 0.5;
                    tilt = tilt * 0.9 + (c.rng.unit() - 0.5) * 0.3;
                    let ball = Shape::Ellipsoid { center: p.map(|v| v.round() as i32), radius: [r, r * 0.8, r] };
                    ball.each(|q| {
                        if !shape.has(q) {
                            return;
                        }
                        let st = c.get(q);
                        // Water stays where it is, and nothing may flow in.
                        if blocks_motion(st)
                            && st != blocks::BEDROCK
                            && !SIDES.iter().any(|d| fluid_kind(c.get(add(q, *d))) != 0)
                        {
                            c.set(q, air);
                        }
                    });
                }
            }
        }
    }
    c.finish()
}

pub struct Vein {
    pub pattern: Pattern,
    pub size: u32,
    pub count: u32,
    pub y: [i32; 2],
}

pub fn ores(w: &Frozen, shape: &Shape, mask: &Mask, seed: u64) -> Work {
    let deep = Mask::states(|s| block_def_for_state(s).name == "deepslate");
    let list = [
        ("dirt", 33, 7, 0, 160),
        ("gravel", 33, 14, -64, 320),
        ("granite", 64, 2, 0, 60),
        ("diorite", 64, 2, 0, 60),
        ("andesite", 64, 2, 0, 60),
        ("coal_ore", 17, 30, 0, 256),
        ("iron_ore", 9, 20, -64, 72),
        ("copper_ore", 10, 16, -16, 112),
        ("gold_ore", 9, 5, -64, 32),
        ("lapis_ore", 7, 3, -64, 64),
        ("redstone_ore", 8, 9, -64, 16),
        ("diamond_ore", 8, 5, -64, 16),
        ("emerald_ore", 3, 2, -16, 256),
    ];
    let veins: Vec<Vein> = list
        .into_iter()
        .map(|(name, size, count, low, high)| {
            let own = Pattern::One(state(name));
            let pattern = match default_state_by_name(&format!("deepslate_{name}")) {
                Some(d) => Pattern::Masked(deep.clone(), Box::new(Pattern::One(d)), Box::new(own)),
                None => own,
            };
            Vein { pattern, size, count, y: [low, high] }
        })
        .collect();
    self::veins(w, shape, mask, &veins, seed)
}

/// Veins stay in their chunk, so that all of them can be made at once.
pub fn veins(w: &Frozen, shape: &Shape, mask: &Mask, list: &[Vein], seed: u64) -> Work {
    let b = shape.bounds().meet(w.world());
    if b.is_empty() {
        return Work::default();
    }
    let (a, z) = b.chunks();
    let chunks: Vec<ChunkPos> = (a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect();
    w.prepare(&chunks);
    let one = |at: &ChunkPos| {
        let mut c = Canvas::new(w, mask, hash(seed, [at.x, 7, at.z]));
        for v in list {
            let (low, high) = (v.y[0].max(b.from[1]), v.y[1].min(b.to[1]));
            for _ in 0..if low <= high { v.count } else { 0 } {
                let r = (f64::from(v.size) * 0.75 / std::f64::consts::PI).cbrt();
                let edge = (r.ceil() as i32 + 1).min(7);
                let mut place = |low: i32, high: i32| low + c.rng.below((high - low + 1).max(1) as u32) as i32;
                let p = [
                    place(at.x * 16 + edge, at.x * 16 + 15 - edge),
                    place(low, high),
                    place(at.z * 16 + edge, at.z * 16 + 15 - edge),
                ];
                let mut left = v.size;
                let mut q = p;
                // A few small balls next to each other.
                while left > 0 {
                    let n = left.min(8);
                    left -= n;
                    let ball = Shape::sphere(q, if n >= 7 { 1.0 } else { 0.0 });
                    ball.each(|q| {
                        if shape.has(q) && ChunkPos::from_block(q[0], q[2]) == *at {
                            c.put(q, &v.pattern);
                        }
                    });
                    q = std::array::from_fn(|i| (q[i] + c.rng.below(3) as i32 - 1).clamp(p[i] - edge, p[i] + edge));
                }
            }
        }
        c.finish()
    };
    chunks
        .par_iter()
        .map(one)
        .reduce(Work::default, |a, b| Work { sections: [a.sections, b.sections].concat(), nbt: Vec::new() })
}

pub fn snow(w: &Frozen, shape: &Shape, mask: &Mask, layers: bool, seed: u64) -> Work {
    use atomic_data::block_state::{get_property, with_property};
    let (snow, ice) = (state("snow"), state("ice"));
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        let Some(y) = top(c, x, z, low, high, |s| !is_air(s)) else { return };
        let (p, up) = ([x, y, z], [x, y + 1, z]);
        let st = c.get(p);
        if st == WATER {
            c.set(p, ice);
        } else if block_def_for_state(st).name == "snow" {
            let n = get_property(st, "layers").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
            if layers {
                c.set(
                    p,
                    if n >= 7 {
                        state("snow_block")
                    } else {
                        with_property(st, "layers", &(n + 1).to_string()).unwrap_or(st)
                    },
                );
            }
        } else if (state_props::full_block(st) || block_def_for_state(st).name.ends_with("_leaves"))
            && !matches!(block_def_for_state(st).name, "ice" | "packed_ice" | "barrier")
            && c.air(up)
        {
            c.set(up, snow);
            if let Some(white) = with_property(st, "snowy", "true") {
                c.set(p, white);
            }
        }
    })
}

pub fn thaw(w: &Frozen, shape: &Shape, mask: &Mask, seed: u64) -> Work {
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        let Some(y) = top(c, x, z, low, high, |s| !is_air(s)) else { return };
        match block_def_for_state(c.get([x, y, z])).name {
            "ice" | "frosted_ice" => {
                c.set([x, y, z], WATER);
            }
            "snow" => {
                c.set([x, y, z], AIR);
                let below = c.get([x, y - 1, z]);
                if let Some(green) = atomic_data::block_state::with_property(below, "snowy", "false") {
                    c.set([x, y - 1, z], green);
                }
            }
            _ => {}
        }
    })
}

pub fn green(w: &Frozen, shape: &Shape, mask: &Mask, seed: u64) -> Work {
    columns(w, shape, mask, seed, |c, x, z, low, high| {
        if let Some(y) = top(c, x, z, low, high, |s| !is_air(s) && blocks_motion(s)) {
            if matches!(block_def_for_state(c.get([x, y, z])).name, "dirt" | "coarse_dirt")
                && fluid_kind(c.get([x, y + 1, z])) == 0
            {
                c.set([x, y, z], GRASS_BLOCK);
            }
        }
    })
}

pub fn fill(mut c: Canvas, at: [i32; 3], p: &Pattern, radius: f64, depth: i32, everywhere: bool) -> Result<Work> {
    let empty = |c: &Canvas, p: [i32; 3]| !blocks_motion(c.get(p));
    let low = at[1].saturating_sub((depth - 1).max(0));
    let round =
        |q: [i32; 3]| f64::from(q[0] - at[0]).powi(2) + f64::from(q[2] - at[2]).powi(2) <= (radius + 0.5).powi(2);
    if everywhere {
        let l =
            c.connected(at, 1e6, MOST_LOOSE, &SIDES, |c, q| q[1] <= at[1] && q[1] >= low && round(q) && empty(c, q))?;
        l.into_iter().for_each(|q| {
            c.put(q, p);
        });
        return Ok(c.finish());
    }
    let sides = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
    for q in c.connected(at, 1e6, MOST_LOOSE, &sides, |c, q| round(q) && empty(c, q))? {
        let mut y = at[1];
        while y >= low && empty(&c, [q[0], y, q[2]]) {
            c.put([q[0], y, q[2]], p);
            y -= 1;
        }
    }
    Ok(c.finish())
}

fn wet(st: u16) -> bool {
    fluid_kind(st) != 0
}

/// Whether a block is nothing but a liquid, or a plant that lives in it.
fn only_wet(st: u16) -> bool {
    blocks::is_water(st)
        || blocks::is_lava(st)
        || matches!(
            block_def_for_state(st).name,
            "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass"
        )
}

/// The liquid at a place or right next to it.
fn begin(c: &Canvas, at: [i32; 3], fits: impl Fn(u16) -> bool) -> Result<[i32; 3]> {
    let near = Bounds::around(at, 1);
    let mut all = Vec::new();
    Shape::Cuboid(near).each(|p| all.push(p));
    all.sort_by_key(|p| (0..3).map(|i| (p[i] - at[i]).abs()).sum::<i32>());
    all.into_iter().find(|p| fits(c.get(*p))).ok_or_else(|| "There is no liquid here".into())
}

pub fn drain(mut c: Canvas, at: [i32; 3], radius: f64, waterlogged: bool) -> Result<Work> {
    let at = begin(&c, at, wet)?;
    for p in
        c.connected(
            at,
            radius,
            MOST_LOOSE,
            &SIDES,
            |c, p| if waterlogged { wet(c.get(p)) } else { only_wet(c.get(p)) },
        )?
    {
        let st = c.get(p);
        c.set(p, if only_wet(st) { AIR } else { atomic_data::set_waterlogged(st, false) });
    }
    Ok(c.finish())
}

pub fn fix_fluid(mut c: Canvas, at: [i32; 3], fluid: &str, radius: f64) -> Result<Work> {
    let (still, fits): (u16, fn(u16) -> bool) = match fluid.trim_start_matches("minecraft:") {
        "water" => (WATER, blocks::is_water),
        "lava" => (blocks::LAVA, blocks::is_lava),
        other => return Err(format!("{other} is no liquid")),
    };
    let at = begin(&c, at, fits)?;
    // To the sides and down, never up.
    let sides = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, -1, 0]];
    for p in c.connected(at, radius, MOST_LOOSE, &sides, |c, p| {
        fits(c.get(p))
            || (is_air(c.get(p)) && p[1] <= at[1] && p != at && SIDES.iter().any(|d| fits(c.get(add(p, *d)))))
    })? {
        c.set(p, still);
    }
    Ok(c.finish())
}

pub fn floating_tree(mut c: Canvas, at: [i32; 3]) -> Result<Work> {
    let part = |st: u16| {
        let n = block_def_for_state(st).name;
        n.ends_with("_log")
            || n.ends_with("_wood")
            || n.ends_with("_leaves")
            || n.ends_with("_stem")
            || n.ends_with("mushroom_block")
            || matches!(n, "vine" | "bee_nest" | "cocoa" | "snow" | "mangrove_roots" | "shroomlight")
    };
    let all = Bounds::around([0; 3], 1);
    let mut around = Vec::new();
    Shape::Cuboid(all).each(|p| around.push(p));
    around.retain(|p| *p != [0; 3]);
    if !part(c.get(at)) {
        return Err("That is no tree".into());
    }
    let l = c.connected(at, 48.0, 100_000, &around, |c, p| part(c.get(p)))?;
    let held = l.iter().any(|p| {
        SIDES.iter().any(|d| {
            let st = c.get(add(*p, *d));
            blocks_motion(st) && !part(st)
        })
    });
    if held {
        return Err("That tree does not float".into());
    }
    l.into_iter().for_each(|p| {
        c.set(p, AIR);
    });
    Ok(c.finish())
}
