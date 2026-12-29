//! What brushes do.

use crate::canvas::Canvas;
use crate::clip::Clipboard;
use crate::frozen::View;
use crate::image::Heights;
use crate::kernel::Work;
use crate::ops::MOST_LOOSE;
use crate::pattern::Pattern;
use crate::shape::Shape;
use crate::{Result, SIDES, add, land};
use atomic_data::state_bits::{blocks_motion, fluid_kind};
use atomic_world::blocks::{AIR, is_air};
use rustc_hash::FxHashMap;

fn hard(st: u16) -> bool {
    blocks_motion(st) && fluid_kind(st) == 0
}

/// Take blocks with so many open sides away, then add some where so many sides are blocks.
pub fn morph(mut c: Canvas, at: [i32; 3], radius: f64, erode: [u32; 2], fill: [u32; 2]) -> Work {
    let ball = Shape::sphere(at, radius);
    for _ in 0..erode[1] {
        let mut changes = Vec::new();
        ball.each(|p| {
            if !hard(c.get(p)) {
                return;
            }
            let mut wet = AIR;
            let open = SIDES.iter().filter(|d| {
                let st = c.get(add(p, **d));
                if fluid_kind(st) != 0 && !hard(st) {
                    wet = st;
                }
                !hard(st)
            });
            if open.count() as u32 >= erode[0] {
                changes.push((p, wet));
            }
        });
        changes.into_iter().for_each(|(p, st)| {
            c.set(p, st);
        });
    }
    for _ in 0..fill[1] {
        let mut changes = Vec::new();
        ball.each(|p| {
            if hard(c.get(p)) {
                return;
            }
            let mut near: Vec<(u16, u32)> = Vec::new();
            for st in SIDES.iter().map(|d| c.get(add(p, *d))).filter(|s| hard(*s)) {
                match near.iter_mut().find(|n| n.0 == st) {
                    Some(n) => n.1 += 1,
                    None => near.push((st, 1)),
                }
            }
            if near.iter().map(|n| n.1).sum::<u32>() >= fill[0] {
                changes.extend(near.iter().max_by_key(|n| n.1).map(|n| (p, n.0)));
            }
        });
        changes.into_iter().for_each(|(p, st)| {
            c.set(p, st);
        });
    }
    c.finish()
}

pub fn blend(mut c: Canvas, at: [i32; 3], radius: f64) -> Work {
    let mut changes = Vec::new();
    let mut around = Vec::new();
    Shape::cuboid([-1; 3], [1; 3]).each(|d| around.push(d));
    let mut count: FxHashMap<u16, u32> = FxHashMap::default();
    Shape::sphere(at, radius).each(|p| {
        count.clear();
        around.iter().for_each(|d| *count.entry(c.get(add(p, *d))).or_default() += 1);
        let own = c.get(p);
        let most = count.values().copied().max().unwrap_or(0);
        let mut first = count.iter().filter(|n| *n.1 == most);
        // When two are as many, nothing changes.
        if let (Some((st, _)), None) = (first.next(), first.next()) {
            if *st != own {
                changes.push((p, *st));
            }
        }
    });
    changes.into_iter().for_each(|(p, st)| {
        c.set(p, st);
    });
    c.finish()
}

pub struct Raise<'a> {
    pub at: [i32; 3],
    pub radius: i32,
    pub height: f64,
    pub image: Option<&'a Heights>,
    pub turn: u32,
    pub flatten: bool,
    pub steep: bool,
    pub smooth: bool,
}

fn turned(x: f64, z: f64, turn: u32) -> (f64, f64) {
    match turn / 90 % 4 {
        0 => (x, z),
        1 => (z, -x),
        2 => (-x, -z),
        _ => (-z, x),
    }
}

fn surface_y(c: &Canvas, x: i32, z: i32, from: i32) -> Option<i32> {
    // The ground nearest to where somebody pointed: up if it is inside, down otherwise.
    if hard(c.get([x, from, z])) {
        (from..=c.max_y()).find(|y| !hard(c.get([x, *y + 1, z])))
    } else {
        (c.min_y()..from).rev().find(|y| hard(c.get([x, *y, z])))
    }
}

pub fn height(mut c: Canvas, h: &Raise) -> Work {
    let r = h.radius.max(1);
    let side = (r * 2 + 1) as usize;
    let mut now: Vec<Option<(i32, f64)>> = Vec::with_capacity(side * side);
    for z in -r..=r {
        for x in -r..=r {
            let far = f64::from(x * x + z * z).sqrt() / (f64::from(r) + 0.5);
            let part = match h.image {
                Some(i) => {
                    let (x, z) =
                        turned(f64::from(x) / (f64::from(r) + 0.5), f64::from(z) / (f64::from(r) + 0.5), h.turn);
                    i.get(x, z)
                }
                None if far > 1.0 => 0.0,
                None if h.steep => 1.0,
                None => (far * std::f64::consts::PI).cos() / 2.0 + 0.5,
            };
            let y = if part > 0.0 || h.smooth { surface_y(&c, h.at[0] + x, h.at[2] + z, h.at[1]) } else { None };
            now.push(y.map(|y| {
                let to = if h.flatten { f64::from(h.at[1]) + h.height } else { f64::from(y) + h.height * part };
                (
                    y,
                    if h.flatten {
                        if part <= 0.0 {
                            f64::from(y)
                        } else {
                            f64::from(y) + (to - f64::from(y)) * if h.steep { 1.0 } else { part }
                        }
                    } else {
                        to
                    },
                )
            }));
        }
    }
    if h.smooth {
        let old = now.clone();
        for (i, n) in now.iter_mut().enumerate() {
            let Some(n) = n else { continue };
            let (x, z) = ((i % side) as i32, (i / side) as i32);
            let (mut sum, mut count) = (0.0, 0.0);
            for (dx, dz) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
                let (x, z) = (x + dx, z + dz);
                if (0..side as i32).contains(&x) && (0..side as i32).contains(&z) {
                    if let Some(o) = old[z as usize * side + x as usize] {
                        sum += o.1;
                        count += 1.0;
                    }
                }
            }
            n.1 = sum / count;
        }
    }
    for (i, n) in now.into_iter().enumerate() {
        let Some((from, to)) = n else { continue };
        let (x, z) = (h.at[0] - r + (i % side) as i32, h.at[2] - r + (i / side) as i32);
        let to = to.round() as i32;
        let low = (from.min(to) - 16).max(c.min_y());
        land::raise(&mut c, x, z, low, from, to);
    }
    c.finish()
}

pub fn stencil(
    mut c: Canvas,
    at: [i32; 3],
    r: i32,
    p: &Pattern,
    image: Option<&Heights>,
    clip: Option<&Clipboard>,
    turn: u32,
) -> Work {
    for z in -r..=r {
        for x in -r..=r {
            let place = |v: i32| f64::from(v) / (f64::from(r) + 0.5);
            let (u, v) = turned(place(x), place(z), turn);
            let share = match (image, clip) {
                (Some(i), _) => i.get(u, v),
                // Without a picture, the clipboard from above is one.
                (None, Some(k)) => {
                    let q = [
                        ((u + 1.0) / 2.0 * f64::from(k.size[0])) as i32,
                        ((v + 1.0) / 2.0 * f64::from(k.size[2])) as i32,
                    ];
                    f64::from(u8::from((0..k.size[1]).any(|y| k.get([q[0], y, q[1]]).is_some_and(|s| !is_air(s)))))
                }
                _ => f64::from(u8::from(x * x + z * z <= r * r)),
            };
            if c.rng.unit() < share {
                if let Some(y) = surface_y(&c, at[0] + x, at[2] + z, at[1]) {
                    c.put([at[0] + x, y, at[2] + z], p);
                }
            }
        }
    }
    c.finish()
}

pub fn layers(mut c: Canvas, at: [i32; 3], radius: f64, l: &[Pattern]) -> Work {
    let mut changes = Vec::new();
    Shape::sphere(at, radius).each(|p| {
        if !hard(c.get(p)) {
            return;
        }
        let deep = (1..=l.len() as i32).find(|d| !hard(c.get(add(p, [0, *d, 0]))));
        changes.extend(deep.map(|d| (p, d as usize - 1)));
    });
    changes.into_iter().for_each(|(p, i)| {
        c.put(p, &l[i]);
    });
    c.finish()
}

/// Every block of the surface in a ball.
fn skin(c: &Canvas, at: [i32; 3], radius: f64) -> Vec<[i32; 3]> {
    let mut out = Vec::new();
    Shape::sphere(at, radius).each(|p| {
        if hard(c.get(p)) && c.exposed(p) {
            out.push(p);
        }
    });
    out
}

pub fn splatter(mut c: Canvas, at: [i32; 3], radius: f64, p: &Pattern, seeds: u32, growth: u32, solid: bool) -> Work {
    let all = skin(&c, at, radius);
    if all.is_empty() {
        return c.finish();
    }
    // `seeds` percent of the surface, at least one.
    let count = ((all.len() as f64 * f64::from(seeds.min(100)) / 100.0) as usize).max(1);
    let mut on: rustc_hash::FxHashSet<[i32; 3]> =
        (0..count).map(|_| all[c.rng.below(all.len() as u32) as usize]).collect();
    // One block for each spot, or a new one every time.
    for _ in 0..growth {
        let new: Vec<[i32; 3]> =
            all.iter().filter(|q| !on.contains(*q)).filter(|q| on_side(&on, **q) > c.rng.below(6)).copied().collect();
        on.extend(new);
    }
    let one = solid.then(|| {
        let mut rng = c.rng.clone();
        p.get(&c, at, c.get(at), &mut rng)
    });
    let mut list: Vec<[i32; 3]> = on.into_iter().collect();
    list.sort_unstable();
    for q in list {
        match one {
            Some(st) => {
                c.set(q, st);
            }
            None => {
                c.put(q, p);
            }
        }
    }
    c.finish()
}

fn on_side(on: &rustc_hash::FxHashSet<[i32; 3]>, q: [i32; 3]) -> u32 {
    let mut n = 0;
    Shape::cuboid([-1; 3], [1; 3]).each(|d| n += on.contains(&add(q, d)) as u32);
    n
}

pub fn scatter(mut c: Canvas, at: [i32; 3], radius: f64, p: &Pattern, count: u32, distance: u32, on_top: bool) -> Work {
    let all = skin(&c, at, radius);
    let mut placed: Vec<[i32; 3]> = Vec::new();
    for _ in 0..if all.is_empty() { 0 } else { count.min(10_000) * 4 } {
        if placed.len() >= count as usize {
            break;
        }
        let q = all[c.rng.below(all.len() as u32) as usize];
        let near = |o: &[i32; 3]| (0..3).map(|i| (o[i] - q[i]).pow(2)).sum::<i32>() < (distance * distance) as i32;
        if placed.iter().any(near) {
            continue;
        }
        placed.push(q);
        let to = if on_top { add(q, [0, 1, 0]) } else { q };
        if !on_top || c.air(to) {
            c.put(to, p);
        }
    }
    c.finish()
}

/// Lines on the surface between the areas that are nearest to random points.
pub fn shatter(mut c: Canvas, at: [i32; 3], radius: f64, p: &Pattern, count: u32) -> Work {
    let all = skin(&c, at, radius);
    if all.is_empty() {
        return c.finish();
    }
    let points: Vec<[i32; 3]> = (0..count).map(|_| all[c.rng.below(all.len() as u32) as usize]).collect();
    let owner = |q: [i32; 3]| {
        let far = |o: &[i32; 3]| (0..3).map(|i| (o[i] - q[i]).pow(2)).sum::<i32>();
        (0..points.len()).min_by_key(|i| (far(&points[*i]), *i))
    };
    for q in all {
        let own = owner(q);
        if [[1, 0, 0], [0, 1, 0], [0, 0, 1]].iter().any(|d| owner(add(q, *d)) != own) {
            c.put(q, p);
        }
    }
    c.finish()
}

/// Blocks of the surface that hang together, around corners too.
pub fn surface(mut c: Canvas, at: [i32; 3], radius: f64, p: &Pattern) -> Result<Work> {
    let mut around = Vec::new();
    Shape::cuboid([-1; 3], [1; 3]).each(|d| around.push(d));
    for q in c.connected(at, radius, MOST_LOOSE, &around, |c, q| !is_air(c.get(q)) && c.exposed(q))? {
        c.put(q, p);
    }
    Ok(c.finish())
}
