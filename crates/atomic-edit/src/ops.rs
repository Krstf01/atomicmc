//! Everything that can be done with blocks.

use crate::canvas::Canvas;
use crate::clip::{Clipboard, Grid, NOTHING, Terrain};
use crate::expr::Expression;
use crate::frozen::{Frozen, Reader, View};
use crate::image::Heights;
use crate::kernel::{self, Paste, Piece, Work, count, distribution, finish, sections, set, unique};
use crate::mask::{Around, Mask};
use crate::noise::hash;
use crate::parse::Parser;
use crate::pattern::{Nbt, Pattern};
use crate::shape::{Cover, Marked, Shape, mark};
use crate::{Bounds, Result, SIDES, add, land, sculpt, sub};
use atomic_data::state_props::has_block_entity;
use atomic_plugin_api::{Action, BlockPos, Coordinates};
use atomic_world::bulk::SectionEdit;
use atomic_world::overlay::each_bit;
use atomic_world::section::SectionBiomes;
use atomic_world::source::WorldSource;
use atomic_world::{ChunkPos, blocks};
use rayon::prelude::*;
use std::sync::Arc;

/// Blocks an edit may look through.
const MOST: u64 = 1 << 31;
/// Blocks that are looked at one by one.
pub const MOST_LOOSE: usize = 4 << 20;

pub struct Input<'a> {
    pub world: Frozen,
    pub action: &'a Action,
    pub region: Option<Arc<Shape>>,
    pub mask: Option<&'a str>,
    pub parser: Parser,
    /// Pictures of heights by their name.
    pub image: &'a (dyn Fn(&str) -> Result<Heights> + Sync),
    pub seed: u64,
}

/// Biomes of a section before and after; `None` for those of the generator.
#[derive(Clone)]
pub struct BiomeEdit {
    pub chunk: ChunkPos,
    pub section: u8,
    pub old: Option<SectionBiomes>,
    pub new: Option<SectionBiomes>,
}

#[derive(Default)]
pub struct Output {
    pub sections: Vec<SectionEdit>,
    /// Data of block entities.
    pub nbt: Vec<([i32; 3], Nbt)>,
    pub biomes: Vec<BiomeEdit>,
    /// Entities to be made, and how they were turned.
    pub entities: Vec<([f64; 3], Nbt)>,
    /// Entities in here go away.
    pub clear: Option<Arc<Shape>>,
    pub clipboard: Option<Clipboard>,
    pub found: Option<Shape>,
    pub changed: u64,
    pub blocks: Vec<(u16, u64)>,
    /// Of [`Action::Biomes`].
    pub names: Vec<String>,
    pub bounds: Option<Bounds>,
}

pub fn xyz(p: &BlockPos) -> [i32; 3] {
    [p.x, p.y, p.z]
}

/// Which part of the world an action looks at.
pub fn area(action: &Action, region: Option<&Shape>, clip: Option<&Clipboard>, reach: i32) -> Result<Bounds> {
    use Action as A;
    let whole = || region.map(Shape::bounds).ok_or_else(|| "This needs a region".to_string());
    let round = |p: &BlockPos, r: f64| -> Result<Bounds> {
        if !(0.0..=512.0).contains(&r) {
            return Err("The radius can be up to 512".into());
        }
        Ok(Bounds::around(xyz(p), r as i32 + 1))
    };
    let b = match action {
        A::Move { by, .. } => whole()?.join(whole()?.by(*by)),
        A::Stack { by, times, .. } => {
            if *times > 100_000 {
                return Err("That is too often".into());
            }
            whole()?.join(whole()?.by(by.map(|v| v.saturating_mul(*times as i32))))
        }
        A::Paste { at, also, .. } => {
            let c = clip.ok_or("There is nothing in the clipboard")?;
            let first = c.bounds().by(at.as_ref().map_or(c.origin, |p| add(xyz(p), c.offset)));
            also.iter().map(|p| c.bounds().by(add(xyz(p), c.offset))).fold(first, Bounds::join)
        }
        A::Line { points, radius, .. } => {
            let mut b = round(points.first().ok_or("A line needs points")?, *radius)?;
            for p in points {
                b = b.join(round(p, *radius)?);
            }
            // Curves go a little further out than their points.
            let size = b.size();
            b.grow(size.iter().max().copied().unwrap_or(0) / 4)
        }
        A::Fill { at, radius, depth, .. } => {
            let mut b = round(at, *radius)?;
            (b.from[1], b.to[1]) = (at.y.saturating_sub(*depth as i32), at.y);
            b
        }
        A::Drain { at, radius, .. }
        | A::FixFluid { at, radius, .. }
        | A::Flood { at, radius, .. }
        | A::Find { at, radius, .. } => round(at, *radius)?,
        A::Morph { at, radius, .. }
        | A::Blend { at, radius }
        | A::Layers { at, radius, .. }
        | A::Splatter { at, radius, .. } => round(at, *radius)?.grow(2),
        A::Scatter { at, radius, .. } | A::Shatter { at, radius, .. } | A::Surface { at, radius, .. } => {
            round(at, *radius)?.grow(2)
        }
        A::Rock { at, radius, .. } => round(at, radius.iter().copied().fold(0.0, f64::max) * 2.0)?,
        A::Height { at, radius, .. } | A::Stencil { at, radius, .. } => {
            let mut b = round(at, f64::from(*radius))?.grow(2);
            (b.from[1], b.to[1]) = (-2048, 2048);
            b
        }
        A::Plant { at, .. } | A::FloatingTree { at } => round(at, 48.0)?,
        A::Forest { .. } | A::Pumpkins { .. } | A::Caves { .. } => whole()?.grow(24),
        A::Smooth { .. } => whole()?.grow(2),
        _ => whole()?,
    };
    let b = b.grow(reach.min(64));
    if b.volume() > MOST && !matches!(action, A::Height { .. } | A::Stencil { .. }) {
        return Err(format!(
            "{} million blocks are too many at once. {} million is the limit",
            b.volume() >> 20,
            MOST >> 20
        ));
    }
    Ok(b)
}

fn scale(c: &Coordinates, b: Bounds) -> ([f64; 3], [f64; 3]) {
    let middle = std::array::from_fn(|i| (f64::from(b.from[i]) + f64::from(b.to[i])) / 2.0);
    match c {
        Coordinates::Unit => (
            middle,
            std::array::from_fn(|i| {
                (f64::from(b.to[i]) - middle[i]).max(1e-9).max(if b.to[i] == b.from[i] { 1.0 } else { 0.0 })
            }),
        ),
        Coordinates::World => ([0.0; 3], [1.0; 3]),
        Coordinates::From(p) => (xyz(p).map(f64::from), [1.0; 3]),
        Coordinates::Center => (middle, [1.0; 3]),
    }
}

fn formula(text: &str, i: &Input) -> Result<Arc<Expression>> {
    Ok(Arc::new(Expression::parse(text, &["x", "y", "z"])?.seeded(i.seed).timed(&i.parser.clock)))
}

fn hollowed(m: Mask, hollow: bool) -> Mask {
    if !hollow {
        return m;
    }
    m.clone().and(Mask::Near { of: Box::new(m.not()), sides: 0..6, min: 1, max: 6 })
}

fn biome_id(name: &str) -> Result<u8> {
    atomic_world::world_map::biome_by_name(name).ok_or_else(|| format!("There is no biome {name}"))
}

/// Set the biome of every 4x4x4 blocks `f` has one for, given the middle of them and what they have.
fn paint(w: &Frozen, b: Bounds, f: impl Fn(&Reader, [i32; 3], u8) -> Option<u8> + Sync) -> Vec<BiomeEdit> {
    let b = b.meet(w.world());
    if b.is_empty() {
        return Vec::new();
    }
    let ((a, z), min) = (b.chunks(), w.dim.min_y());
    let list: Vec<ChunkPos> = (a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect();
    let one = |c: &ChunkPos| {
        let r = Reader::new(w);
        let mut out = Vec::new();
        for s in (b.from[1] - min) >> 4..=(b.to[1] - min) >> 4 {
            let (old, painted) = w.biomes(*c, s as usize);
            let mut q: [u8; 64] = std::array::from_fn(|i| old.get(i & 3, i >> 4, i >> 2 & 3));
            for (i, q) in q.iter_mut().enumerate() {
                let p = [
                    c.x * 16 + (i & 3) as i32 * 4 + 2,
                    min + s * 16 + (i >> 4) as i32 * 4 + 2,
                    c.z * 16 + (i >> 2 & 3) as i32 * 4 + 2,
                ];
                if let Some(new) = f(&r, p, *q) {
                    *q = new;
                }
            }
            let new = SectionBiomes::from_quarts(&q);
            if new != old {
                out.push(BiomeEdit { chunk: *c, section: s as u8, old: painted.then_some(old), new: Some(new) });
            }
        }
        out
    };
    list.par_iter().flat_map_iter(one).collect()
}

/// Whether any of the 4x4x4 blocks around a middle are in a shape.
fn quart_in(s: &Shape, p: [i32; 3]) -> bool {
    (0..16).any(|i| s.row(p[0] - 2, p[1] - 2 + i / 4, p[2] - 2 + i % 4, 4) != 0)
}

/// Data of block entities that got where they belong.
fn keep(w: &Frozen, work: &Work, list: impl Iterator<Item = ([i32; 3], u16, Nbt)>) -> Vec<([i32; 3], Nbt)> {
    let mut list = list.peekable();
    if list.peek().is_none() {
        return Vec::new();
    }
    let after = w.after(&work.sections);
    let r = Reader::new(&after);
    list.filter(|(p, st, _)| has_block_entity(*st) && r.get(*p) == *st).map(|(p, _, n)| (p, n)).collect()
}

fn copy(w: &Frozen, shape: &Shape, origin: [i32; 3], only: &Mask, biomes: bool) -> Result<Clipboard> {
    let b = shape.bounds();
    let size = b.size();
    if size.iter().map(|v| ((*v as u64 + 15) >> 4) * 16).product::<u64>() > 1 << 30 {
        return Err("That is too much for the clipboard. A billion blocks is the limit".into());
    }
    let (a, z) = b.chunks();
    w.prepare(&(a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect::<Vec<_>>());
    let plain = matches!(shape, Shape::Cuboid(_)) && only.is_all();
    let sections = Clipboard::build(size, |low, dense| {
        let from = add(low, b.from);
        let full = Bounds { from: low, to: low.map(|v| v + 15) }
            .meet(Bounds { from: [0; 3], to: size.map(|v| v - 1) })
            .volume()
            == 4096;
        if let Some(s) = crate::clip::whole(w, from).filter(|_| plain && full) {
            return Some(s);
        }
        crate::clip::Decoder::default().gather(w, from, b, dense);
        if !plain {
            let r = Reader::new(w);
            for i in 0..4096usize {
                let p = add(from, [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32]);
                if dense[i] != *NOTHING && !(shape.has(p) && only.test(&r, p)) {
                    dense[i] = *NOTHING;
                }
            }
        }
        None
    });
    let mut c = Clipboard {
        size,
        offset: sub(b.from, origin),
        origin: b.from,
        sections,
        nbt: Default::default(),
        entities: w
            .entities
            .iter()
            .map(|(p, n)| (std::array::from_fn(|i| p[i] - f64::from(b.from[i])), n.clone()))
            .collect(),
        biomes: None,
        turn: crate::Turn::SAME,
    };
    c.nbt = w
        .nbt
        .iter()
        .map(|(p, n)| (sub(*p, b.from), n.clone()))
        .filter(|(p, _)| c.get(*p).is_some_and(has_block_entity))
        .collect();
    if biomes {
        let n = size.map(|v| (v + 3) >> 2);
        let r = Reader::new(w);
        let one = |i: i32| r.biome(add(b.from, [i % n[0] * 4, i / n[0] / n[2] * 4, i / n[0] % n[2] * 4]));
        c.biomes = Some((0..n[0] * n[1] * n[2]).map(one).collect());
    }
    Ok(c)
}

/// Points along a bent line through others.
fn curve(points: &[[i32; 3]]) -> Vec<[f64; 3]> {
    let p: Vec<[f64; 3]> = points.iter().map(|p| p.map(f64::from)).collect();
    let at = |i: isize| p[i.clamp(0, p.len() as isize - 1) as usize];
    let mut out = vec![p[0]];
    for i in 0..p.len() as isize - 1 {
        let [a, b, c, d] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        let len = (0..3).map(|k| (c[k] - b[k]).powi(2)).sum::<f64>().sqrt();
        let n = (len * 2.0).ceil().max(1.0) as i32;
        for s in 1..=n {
            let t = f64::from(s) / f64::from(n);
            out.push(std::array::from_fn(|k| {
                0.5 * (2.0 * b[k]
                    + (c[k] - a[k]) * t
                    + (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]) * t * t
                    + (3.0 * b[k] - a[k] - 3.0 * c[k] + d[k]) * t * t * t)
            }));
        }
    }
    out
}

/// Everything a ball touches on its way along a line.
fn tube(line: &[[f64; 3]], radius: f64) -> Marked {
    let mut out = Marked::default();
    let ball = Shape::sphere([0; 3], radius);
    let mut last = None;
    let mut dot = |p: [f64; 3]| {
        let p = p.map(|v| v.round() as i32);
        if last != Some(p) {
            last = Some(p);
            ball.each(|d| {
                mark(&mut out, add(p, d));
            });
        }
    };
    line.first().copied().map(&mut dot);
    for l in line.windows(2) {
        let n = (0..3).map(|i| (l[1][i] - l[0][i]).abs()).fold(0.0, f64::max).ceil() as i32;
        for s in 1..=n {
            let t = f64::from(s) / f64::from(n);
            dot(std::array::from_fn(|i| l[0][i] + (l[1][i] - l[0][i]) * t));
        }
    }
    out
}

/// Do it. Nothing in the world changes; the output says what would.
pub fn run(i: &Input) -> Result<Output> {
    let out = work_out(i);
    // Without this, whatever was done until then would be taken for the whole.
    if i.parser.clock.is_late() {
        return Err("The formula takes too long".into());
    }
    out
}

fn work_out(i: &Input) -> Result<Output> {
    use Action as A;
    let w = &i.world;
    let mask = i.mask.map(|m| i.parser.mask(m)).transpose()?.unwrap_or(Mask::All);
    let pattern = |t: &str| i.parser.pattern(t);
    let leave = |t: &Option<String>| t.as_deref().map_or(Ok(Pattern::One(blocks::AIR)), pattern);
    let pick = |t: &Option<String>| t.as_deref().map_or(Ok(Mask::All), |t| i.parser.mask(t));
    let region = || i.region.clone().ok_or_else(|| "This needs a region".to_string());
    let seed = i.seed;
    let canvas = || Canvas::new(w, &mask, seed);
    let mut out = Output { bounds: i.region.as_ref().map(|r| r.bounds()), ..Output::default() };
    let work = match i.action {
        A::Set { pattern: p } => set(w, &*region()?, &mask, &pattern(p)?, seed),
        A::Replace { from, to } => {
            let from =
                from.as_deref().map_or_else(|| Ok(Mask::states(|s| !blocks::is_air(s))), |t| i.parser.mask(t))?;
            set(w, &*region()?, &from.and(mask), &pattern(to)?, seed)
        }
        A::Walls { pattern: p } => set(w, &(*region()?).clone().edge(true), &mask, &pattern(p)?, seed),
        A::Faces { pattern: p } => set(w, &(*region()?).clone().edge(false), &mask, &pattern(p)?, seed),
        A::Center { pattern: p } => {
            let b = region()?.bounds();
            let from = std::array::from_fn(|i| (b.from[i] + b.to[i]).div_euclid(2));
            let to = std::array::from_fn(|i| (b.from[i] + b.to[i] + 1).div_euclid(2));
            set(w, &Shape::cuboid(from, to), &mask, &pattern(p)?, seed)
        }
        A::Overlay { pattern: p } => land::overlay(w, &*region()?, &mask, &pattern(p)?, seed, true),
        A::Lay { pattern: p } => land::overlay(w, &*region()?, &mask, &pattern(p)?, seed, false),
        A::Naturalize => land::naturalize(w, &*region()?, &mask, seed),
        A::Hollow { thickness, pattern: p } => {
            let shape = region()?;
            let inner = land::inside(w, &shape, *thickness)?;
            inner.map_or(Ok(Work::default()), |s| Ok::<_, String>(set(w, &s, &mask, &pattern(p)?, seed)))?
        }
        A::Line { points, pattern: p, radius, hollow, curve: bent } => {
            let points: Vec<[i32; 3]> = points.iter().map(xyz).collect();
            let line = if *bent { curve(&points) } else { points.iter().map(|p| p.map(f64::from)).collect() };
            let length: f64 = line.windows(2).map(|l| (0..3).map(|i| (l[1][i] - l[0][i]).abs()).sum::<f64>()).sum();
            if length * (radius + 1.0).powi(3) > 1e9 {
                return Err("That line is too long".into());
            }
            let shape = Shape::marked(tube(&line, *radius)).ok_or("A line needs points")?;
            set(w, &if *hollow { shape.edge(false) } else { shape }, &mask, &pattern(p)?, seed)
        }
        A::Smooth { iterations, ground } => land::smooth(w, &*region()?, &mask, (*iterations).min(100), &pick(ground)?),
        A::Move { by, leave: l, skip_air, entities, biomes, only } => {
            let shape = region()?;
            let only = pick(only)?;
            let gone = set(w, &shape, &mask.clone().and(only.clone()), &leave(l)?, seed);
            let after = w.after(&gone.sections);
            let work = moved(w, &after, &shape, &[*by], *skip_air, &only, &mask, &mut out.nbt)?;
            if *biomes {
                out.biomes =
                    paint(w, shape.bounds().by(*by), |r, p, _| shape.has(sub(p, *by)).then(|| r.biome(sub(p, *by))));
            }
            if *entities {
                out.entities = w
                    .entities
                    .iter()
                    .map(|(p, n)| (std::array::from_fn(|i| p[i] + f64::from(by[i])), n.clone()))
                    .collect();
                out.clear = Some(shape.clone());
            }
            out.bounds = Some(shape.bounds().by(*by));
            gone.then(work)
        }
        A::Stack { by, times, skip_air, entities, biomes, only } => {
            let shape = region()?;
            let all: Vec<[i32; 3]> = (1..=*times as i32).map(|n| by.map(|v| v * n)).collect();
            if *biomes {
                let b = shape.bounds();
                out.biomes = paint(w, b.join(b.by(by.map(|v| v * *times as i32))), |r, p, _| {
                    all.iter().rev().map(|d| sub(p, *d)).find(|q| shape.has(*q)).map(|q| r.biome(q))
                });
            }
            if *entities {
                out.entities = all
                    .iter()
                    .flat_map(|d| {
                        w.entities.iter().map(|(p, n)| (std::array::from_fn(|i| p[i] + f64::from(d[i])), n.clone()))
                    })
                    .collect();
            }
            out.bounds = out.bounds.map(|b| b.by(by.map(|v| v * *times as i32)));
            moved(w, w, &shape, &all, *skip_air, &pick(only)?, &mask, &mut out.nbt)?
        }
        A::Regenerate { seed: other, biomes } => {
            let shape = region()?;
            let source = match other {
                Some(_) if w.source.is_settled() => {
                    return Err("No terrain is generated here, because feature_world_generation is off".into());
                }
                Some(s) => WorldSource::get(w.dim, *s as u64, w.source.level),
                None => w.source.clone(),
            };
            let (a, z) = shape.bounds().chunks();
            let list: Vec<ChunkPos> = (a.x..=z.x).flat_map(|x| (a.z..=z.z).map(move |z| ChunkPos::new(x, z))).collect();
            crate::frozen::generate(&source, &list);
            let base = source.chunks(&list);
            let terrain = Terrain(source);
            let piece = Piece { grid: &terrain, bounds: shape.bounds().meet(w.world()), to: [0; 3] };
            let work =
                kernel::paste(w, &Paste { id: unique(), pieces: vec![piece], only: None, shape: Some(&shape) }, &mask);
            let own =
                base.iter().flat_map(|c| c.block_entities.iter()).filter(|b| shape.has([b.pos.x, b.pos.y, b.pos.z]));
            let state = |p: [i32; 3]| {
                terrain
                    .at(p.map(|v| v >> 4))
                    .map_or(0, |s| s.get((p[0] & 15) as usize, (p[1] & 15) as usize, (p[2] & 15) as usize))
            };
            out.nbt = keep(
                w,
                &work,
                own.map(|b| ([b.pos.x, b.pos.y, b.pos.z], state([b.pos.x, b.pos.y, b.pos.z]), b.nbt.as_str().into())),
            );
            if *biomes {
                let of = |p: [i32; 3]| {
                    let up = (p[1] - w.dim.min_y()) as usize;
                    terrain.0.chunk(ChunkPos::from_block(p[0], p[2])).sections[up >> 4].biomes.get(
                        (p[0] >> 2 & 3) as usize,
                        up >> 2 & 3,
                        (p[2] >> 2 & 3) as usize,
                    )
                };
                out.biomes = paint(w, shape.bounds(), |_, p, _| quart_in(&shape, p).then(|| of(p)));
            }
            work
        }
        A::Deform { formula: f, coordinates } => {
            let shape = region()?;
            let f = formula(f, i)?;
            let (zero, unit) = scale(coordinates, shape.bounds());
            sections(w, shape.bounds(), |r, c, s, low| {
                let bits = match shape.cover(low) {
                    Cover::None => return None,
                    Cover::All => kernel::FULL,
                    Cover::Some(b) => *b,
                };
                let old = r.section(c, s);
                let bits = mask.bits(r, low, &old, &bits);
                let before = old.to_dense();
                let mut after = before;
                each_bit(&bits, |i| {
                    let p = add(low, [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32]);
                    let mut q: [f64; 3] = std::array::from_fn(|k| (f64::from(p[k]) - zero[k]) / unit[k]);
                    if f.run(&mut q, &Around(r)).is_some() {
                        // Far away there is only air, and nobody has to generate it.
                        let from: [i32; 3] = std::array::from_fn(|k| (q[k] * unit[k] + zero[k]).round() as i32);
                        after[i] = if shape.bounds().grow(256).has(from) { r.get(from) } else { blocks::AIR };
                    }
                });
                finish(c, s, old, &before, &after)
            })
        }
        A::Generate { formula: f, pattern: p, coordinates, hollow } => {
            let shape = region()?;
            let (zero, unit) = scale(coordinates, shape.bounds());
            let m = hollowed(Mask::Where { formula: formula(f, i)?, zero, unit }, *hollow);
            set(w, &shape, &mask.clone().and(m), &pattern(p)?, seed)
        }
        A::GenerateBiome { formula: f, biome, coordinates, hollow } => {
            let shape = region()?;
            let (zero, unit) = scale(coordinates, shape.bounds());
            let m = hollowed(Mask::Where { formula: formula(f, i)?, zero, unit }, *hollow);
            let id = biome_id(biome)?;
            out.biomes = paint(w, shape.bounds(), |r, p, _| {
                (quart_in(&shape, p) && m.test(r, p) && mask.test(r, p)).then_some(id)
            });
            Work::default()
        }
        A::SetBiome { biome } => {
            let (shape, id) = (region()?, biome_id(biome)?);
            out.biomes = paint(w, shape.bounds(), |r, p, _| (quart_in(&shape, p) && mask.test(r, p)).then_some(id));
            Work::default()
        }
        A::Fall { within, leave: l } => land::fall(w, &*region()?, &mask, *within, &leave(l)?, seed),
        A::Flora { density } => land::flora(w, &*region()?, &mask, density / 100.0, seed),
        A::Forest { kind, density } => land::forest(canvas(), &*region()?, kind, density / 100.0, &mut out.entities)?,
        A::Plant { at, kind } => land::plant(canvas(), xyz(at), kind, &mut out.entities)?,
        A::Pumpkins { density } => land::pumpkins(canvas(), &*region()?, density / 100.0),
        A::Caves { size, chance } => land::caves(canvas(), &*region()?, *size, chance / 100.0),
        A::Ores { material } => land::ores(w, &*region()?, &mask.clone().and(i.parser.mask(material)?), seed),
        A::Ore { material, pattern: p, size, count, min_y, max_y } => {
            let vein = land::Vein {
                pattern: pattern(p)?,
                size: (*size).clamp(1, 512),
                count: (*count).min(10_000),
                y: [*min_y, *max_y],
            };
            land::veins(w, &*region()?, &mask.clone().and(i.parser.mask(material)?), &[vein], seed)
        }
        A::Snow { layers } => land::snow(w, &*region()?, &mask, *layers, seed),
        A::Thaw => land::thaw(w, &*region()?, &mask, seed),
        A::Green => land::green(w, &*region()?, &mask, seed),

        A::Fill { at, pattern: p, radius, depth, everywhere } => {
            land::fill(canvas(), xyz(at), &pattern(p)?, *radius, *depth as i32, *everywhere)?
        }
        A::Drain { at, radius, waterlogged } => land::drain(canvas(), xyz(at), *radius, *waterlogged)?,
        A::FixFluid { at, fluid, radius } => land::fix_fluid(canvas(), xyz(at), fluid, *radius)?,
        A::Flood { at, pattern: p, radius, mask: m } => {
            let mut c = canvas();
            let p = pattern(p)?;
            for q in alike(&c, xyz(at), *radius, m.as_deref().map(|m| i.parser.mask(m)).transpose()?)? {
                c.put(q, &p);
            }
            c.finish()
        }
        A::Find { at, radius, mask: m } => {
            let l = alike(&canvas(), xyz(at), *radius, m.as_deref().map(|m| i.parser.mask(m)).transpose()?)?;
            let mut marked = Marked::default();
            l.iter().for_each(|p| {
                mark(&mut marked, *p);
            });
            out.changed = l.len() as u64;
            out.found = Some(Shape::marked(marked).ok_or("There is nothing")?);
            out.bounds = out.found.as_ref().map(Shape::bounds);
            return Ok(out);
        }
        A::FloatingTree { at } => land::floating_tree(canvas(), xyz(at))?,

        A::Morph { at, radius, erode, erode_times, fill, fill_times } => {
            sculpt::morph(canvas(), xyz(at), *radius, [*erode, (*erode_times).min(20)], [*fill, (*fill_times).min(20)])
        }
        A::Blend { at, radius } => sculpt::blend(canvas(), xyz(at), *radius),
        A::Height { at, radius, height, image, turn, flatten, steep, smooth } => {
            let image = image.as_deref().map(i.image).transpose()?;
            sculpt::height(
                canvas(),
                &sculpt::Raise {
                    at: xyz(at),
                    radius: *radius as i32,
                    height: *height,
                    image: image.as_ref(),
                    turn: *turn,
                    flatten: *flatten,
                    steep: *steep,
                    smooth: *smooth,
                },
            )
        }
        A::Stencil { at, radius, pattern: p, image, turn } => {
            let image = image.as_deref().map(i.image).transpose()?;
            sculpt::stencil(
                canvas(),
                xyz(at),
                *radius as i32,
                &pattern(p)?,
                image.as_ref(),
                i.parser.clipboard.as_deref(),
                *turn,
            )
        }
        A::Layers { at, radius, patterns } => {
            let l = patterns.iter().map(|p| pattern(p)).collect::<Result<Vec<_>>>()?;
            sculpt::layers(canvas(), xyz(at), *radius, &l)
        }
        A::Splatter { at, radius, pattern: p, seeds, growth, solid } => {
            sculpt::splatter(canvas(), xyz(at), *radius, &pattern(p)?, *seeds, (*growth).min(64), *solid)
        }
        A::Scatter { at, radius, pattern: p, count, distance, on_top } => {
            sculpt::scatter(canvas(), xyz(at), *radius, &pattern(p)?, *count, *distance, *on_top)
        }
        A::Shatter { at, radius, pattern: p, count } => {
            sculpt::shatter(canvas(), xyz(at), *radius, &pattern(p)?, (*count).clamp(1, 1000))
        }
        A::Rock { at, radius, pattern: p, roughness, frequency } => {
            let at = xyz(at);
            let widest = radius.iter().copied().fold(1.0, f64::max);
            let shape = Shape::Ellipsoid { center: at, radius: radius.map(|r| r.max(0.5) * 1.75) };
            let bumps = Bumps {
                at,
                radius: radius.map(|r| r.max(0.5) + 0.5),
                rough: roughness / 100.0,
                wave: frequency / 100.0 * 4.0 / widest,
                seed,
            };
            let m = bumps.shape(&shape);
            m.map_or(Ok(Work::default()), |m| Ok::<_, String>(set(w, &m, &mask, &pattern(p)?, seed)))?
        }
        A::Surface { at, radius, pattern: p } => sculpt::surface(canvas(), xyz(at), *radius, &pattern(p)?)?,

        A::Count { mask: m } => {
            let mask = mask.and(i.parser.mask(m)?);
            out.changed = count(w, &*region()?, &mask);
            out.bounds = if mask.is_all() { out.bounds } else { fitting(w, &*region()?, &mask).map(|s| s.bounds()) };
            return Ok(out);
        }
        A::Biomes => {
            let shape = region()?;
            let seen = std::sync::Mutex::new([0u64; 256]);
            paint(w, shape.bounds(), |_, p, b| {
                if quart_in(&shape, p) {
                    seen.lock().unwrap_or_else(|e| e.into_inner())[usize::from(b)] += 1;
                }
                None
            });
            let seen = seen.into_inner().unwrap_or([0; 256]);
            let mut all: Vec<usize> = (0..256).filter(|b| seen[*b] > 0).collect();
            all.sort_by_key(|b| std::cmp::Reverse(seen[*b]));
            out.names =
                all.into_iter().map(|b| atomic_world::worldgen::biome::biome_name(b as u8).to_string()).collect();
            return Ok(out);
        }
        A::Distribution { states } => {
            let all = distribution(w, &*region()?, &mask);
            let mut by: rustc_hash::FxHashMap<u16, u64> = Default::default();
            for (st, n) in all {
                let key = if *states {
                    st
                } else {
                    atomic_data::default_state_by_name(atomic_data::block_def_for_state(st).name).unwrap_or(st)
                };
                *by.entry(key).or_default() += n;
            }
            out.blocks = by.into_iter().collect();
            out.blocks.sort_unstable_by_key(|(s, n)| (std::cmp::Reverse(*n), *s));
            out.changed = out.blocks.iter().map(|b| b.1).sum();
            return Ok(out);
        }
        A::Copy { origin, only, biomes, .. } => {
            let c = copy(w, &*region()?, xyz(origin), &mask.and(pick(only)?), *biomes)?;
            out.changed = region()?.bounds().volume();
            out.clipboard = Some(c);
            return Ok(out);
        }
        A::Cut { origin, leave: l, only, entities, biomes } => {
            let shape = region()?;
            let only = mask.clone().and(pick(only)?);
            out.clipboard = Some(copy(w, &shape, xyz(origin), &only, *biomes)?);
            if *entities {
                out.clear = Some(shape.clone());
            }
            set(w, &shape, &only, &leave(l)?, seed)
        }
        A::Paste { at, skip_air, entities, biomes, only, select, also } => {
            let c = i.parser.clipboard.as_deref().ok_or("There is nothing in the clipboard")?;
            let to = at.as_ref().map_or(c.origin, |p| add(xyz(p), c.offset));
            if also.len() > 10_000 {
                return Err("The clipboard can go to 10000 places at once".into());
            }
            let all: Vec<[i32; 3]> = std::iter::once(to).chain(also.iter().map(|p| add(xyz(p), c.offset))).collect();
            out.bounds = all.iter().map(|to| c.bounds().by(*to)).reduce(Bounds::join);
            if *select {
                return Ok(out);
            }
            let source = pick(only)?;
            let (Mask::All | Mask::None | Mask::States(_)) = source else {
                return Err("Only blocks can be picked from the clipboard".into());
            };
            let taken = |st: u16| {
                !(*skip_air && blocks::is_air(st))
                    && matches!(&source, Mask::All) | matches!(&source, Mask::States(s) if s.has(st))
            };
            let how = Paste {
                id: unique(),
                pieces: all.iter().map(|to| Piece { grid: c, bounds: c.bounds(), to: *to }).collect(),
                only: (*skip_air || !source.is_all()).then_some(&taken),
                shape: None,
            };
            let work = kernel::paste(w, &how, &mask);
            let data =
                all.iter().flat_map(|to| c.nbt.iter().filter_map(|(p, n)| Some((add(*p, *to), c.get(*p)?, n.clone()))));
            out.nbt = keep(w, &work, data);
            if *entities {
                let there = |to: &[i32; 3]| {
                    let to = *to;
                    c.entities.iter().map(move |(p, n)| (std::array::from_fn(|i| p[i] + f64::from(to[i])), n.clone()))
                };
                out.entities = all.iter().flat_map(there).collect();
            }
            if *biomes && c.biomes.is_some() {
                out.biomes = paint(w, c.bounds().by(to), |_, p, _| c.biome(sub(p, to)));
            }
            work
        }
        A::RemoveEntities { .. }
        | A::Rotate { .. }
        | A::Flip { .. }
        | A::ClearClipboard
        | A::Save { .. }
        | A::Load { .. }
        | A::DeleteFile { .. }
        | A::Files
        | A::Undo { .. }
        | A::Redo { .. }
        | A::ClearHistory => {
            return Err("This is no edit of blocks".into());
        }
    };
    out.changed = work.changed() + out.biomes.len() as u64 * 64;
    out.sections = work.sections;
    out.nbt.extend(work.nbt);
    Ok(out)
}

/// Copies of a region of `from` in `to`.
#[allow(clippy::too_many_arguments)]
fn moved(
    from: &Frozen,
    to: &Frozen,
    shape: &Shape,
    by: &[[i32; 3]],
    skip_air: bool,
    only: &Mask,
    mask: &Mask,
    nbt: &mut Vec<([i32; 3], Nbt)>,
) -> Result<Work> {
    let b = shape.bounds().meet(from.world());
    if b.is_empty() {
        return Ok(Work::default());
    }
    // Masks that need more than the block itself are looked at before anything moves.
    let (states, shape) = match only {
        Mask::All | Mask::States(_) => (Some(only), (!matches!(shape, Shape::Cuboid(_))).then(|| shape.clone())),
        _ => (None, Some(fitting(from, shape, only).ok_or("Nothing there fits")?)),
    };
    let taken = |st: u16| !(skip_air && blocks::is_air(st)) && !matches!(states, Some(Mask::States(s)) if !s.has(st));
    let pieces = by.iter().map(|d| Piece { grid: from, bounds: b, to: *d }).collect();
    let how = Paste {
        id: unique(),
        pieces,
        only: (skip_air || matches!(states, Some(Mask::States(_)))).then_some(&taken),
        shape: shape.as_ref(),
    };
    let work = kernel::paste(to, &how, mask);
    let r = Reader::new(from);
    let own: Vec<([i32; 3], u16, Nbt)> =
        from.nbt.iter().filter(|(p, _)| b.has(**p)).map(|(p, n)| (*p, r.get(*p), n.clone())).collect();
    nbt.extend(keep(to, &work, by.iter().flat_map(|d| own.iter().map(|(p, st, n)| (add(*p, *d), *st, n.clone())))));
    Ok(work)
}

/// The blocks of a shape that fit, as a shape.
fn fitting(w: &Frozen, shape: &Shape, mask: &Mask) -> Option<Shape> {
    let all = std::sync::Mutex::new(Marked::default());
    sections(w, shape.bounds(), |r, c, s, low| {
        let bits = match shape.cover(low) {
            Cover::None => return None,
            Cover::All => kernel::FULL,
            Cover::Some(b) => *b,
        };
        let bits = mask.bits(r, low, &r.section(c, s), &bits);
        if bits != [0; 64] {
            all.lock().unwrap_or_else(|e| e.into_inner()).insert(low.map(|v| v >> 4), Box::new(bits));
        }
        None
    });
    Shape::marked(all.into_inner().unwrap_or_default())
}

fn alike(c: &Canvas, at: [i32; 3], radius: f64, mask: Option<Mask>) -> Result<Vec<[i32; 3]>> {
    let first = c.get(at);
    c.connected(at, radius, MOST_LOOSE, &SIDES, |c, p| match &mask {
        Some(m) => m.test(c, p),
        None => atomic_data::state_to_block_id(c.get(p)) == atomic_data::state_to_block_id(first),
    })
}

struct Bumps {
    at: [i32; 3],
    radius: [f64; 3],
    rough: f64,
    wave: f64,
    seed: u64,
}

impl Bumps {
    fn shape(&self, around: &Shape) -> Option<Shape> {
        let mut out = Marked::default();
        around.each(|p| {
            let d: [f64; 3] = std::array::from_fn(|i| f64::from(p[i] - self.at[i]));
            let far = (0..3).map(|i| (d[i] / self.radius[i]).powi(2)).sum::<f64>().sqrt();
            let bump = crate::noise::perlin(hash(self.seed, [0; 3]), d.map(|v| v * self.wave + 0.5));
            if far <= 1.0 + bump * self.rough * 0.75 {
                mark(&mut out, p);
            }
        });
        Shape::marked(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atomic_world::DimensionKind;
    use atomic_world::overlay::TenantWorld;
    use atomic_world::source::LevelType;

    struct World {
        w: TenantWorld,
        clip: Option<Arc<Clipboard>>,
        found: Option<Shape>,
    }

    fn cuboid(from: [i32; 3], to: [i32; 3]) -> Option<Shape> {
        Some(Shape::cuboid(from, to))
    }

    fn pos([x, y, z]: [i32; 3]) -> BlockPos {
        BlockPos { x, y, z }
    }

    fn picture(_: &str) -> Result<Heights> {
        Err("There are no pictures".into())
    }

    impl World {
        fn new(seed: u64, level: LevelType) -> Self {
            Self {
                w: TenantWorld::with_source(WorldSource::get(DimensionKind::Overworld, seed, level)),
                clip: None,
                found: None,
            }
        }

        fn flat() -> Self {
            Self::new(3, LevelType::Flat)
        }

        fn at(&self, [x, y, z]: [i32; 3]) -> &'static str {
            atomic_data::block_def_for_state(self.w.get_block(atomic_protocol::types::BlockPos::new(x, y, z))).name
        }

        fn with(&mut self, action: Action, region: Option<Shape>, mask: Option<&str>) -> Result<Output> {
            let region = region.map(Arc::new);
            let area = area(&action, region.as_deref(), self.clip.as_deref(), 0)?;
            let input = Input {
                world: Frozen::of(&self.w, area),
                action: &action,
                mask,
                parser: Parser {
                    region: region.clone(),
                    clipboard: self.clip.clone(),
                    seed: 5,
                    numbered: None,
                    clock: Arc::default(),
                },
                region,
                image: &picture,
                seed: 5,
            };
            let mut out = run(&input)?;
            let mut seen = rustc_hash::FxHashSet::default();
            for e in &mut out.sections {
                assert!(seen.insert((e.chunk, e.section)), "{action:?} has a section twice");
                assert!(e.count() > 0);
                self.w.write_section(e, true);
            }
            if let Some(c) = out.clipboard.take() {
                self.clip = Some(Arc::new(c));
            }
            self.found = out.found.take().or(self.found.take());
            Ok(out)
        }

        fn run(&mut self, action: Action, region: Option<Shape>) -> Output {
            let text = format!("{action:?}");
            self.with(action, region, None).unwrap_or_else(|e| panic!("{text}: {e}"))
        }

        fn undo(&mut self, o: &Output) {
            for e in &o.sections {
                self.w.write_section(&mut e.clone().back(), true);
            }
        }

        fn all(&self, b: Bounds) -> Vec<u16> {
            let mut out = Vec::new();
            Shape::Cuboid(b)
                .each(|[x, y, z]| out.push(self.w.get_block(atomic_protocol::types::BlockPos::new(x, y, z))));
            out
        }
    }

    fn set(p: &str) -> Action {
        Action::Set { pattern: p.into() }
    }

    #[test]
    fn regions() {
        let mut w = World::flat();
        let region = cuboid([-20, -50, -3], [40, -10, 17]);
        let before = w.all(Bounds { from: [-24, -64, -8], to: [44, 0, 20] });
        let o = w.run(set("stone"), region.clone());
        assert_eq!(o.changed, 61 * 41 * 21);
        assert_eq!(w.at([-20, -50, -3]), "stone");
        assert_eq!(w.at([-21, -50, -3]), "air");
        let r = w.run(Action::Replace { from: Some("stone".into()), to: "dirt,gold_block".into() }, region.clone());
        assert_eq!(r.changed, 61 * 41 * 21);
        let d = w.run(Action::Distribution { states: false }, region.clone());
        assert_eq!(d.blocks.len(), 2);
        assert_eq!(d.changed, 61 * 41 * 21);
        let half = d.blocks[1].1 as f64 / d.changed as f64;
        assert!((0.48..0.52).contains(&half), "{half}");
        w.undo(&r);
        assert_eq!(w.run(Action::Count { mask: "stone".into() }, region.clone()).changed, 61 * 41 * 21);
        w.undo(&o);
        assert!(w.all(Bounds { from: [-24, -64, -8], to: [44, 0, 20] }) == before);

        let walls = w.run(Action::Walls { pattern: "stone".into() }, region.clone());
        assert_eq!(walls.changed, (61 * 21 - 59 * 19) * 41);
        w.undo(&walls);
        let faces = w.run(Action::Faces { pattern: "stone".into() }, region.clone());
        assert_eq!(faces.changed, 61 * 41 * 21 - 59 * 39 * 19);
        let inner = w.run(Action::Hollow { thickness: 1, pattern: "glass".into() }, region.clone());
        assert_eq!(inner.changed, 59 * 39 * 19);
        w.undo(&inner);
        w.undo(&faces);
        assert_eq!(w.run(Action::Center { pattern: "stone".into() }, cuboid([0, 0, 0], [3, 4, 5])).changed, 4);
        let masked = w.with(set("stone"), cuboid([0, -61, 0], [9, -60, 9]), Some("air >grass_block")).unwrap();
        assert_eq!(masked.changed, 100);
        assert_eq!(w.at([0, -61, 0]), "grass_block");
        assert!(w.with(set("stone"), cuboid([0, -64, 0], [90_000, 300, 90_000]), None).is_err());
    }

    #[test]
    fn copies() {
        let mut w = World::flat();
        // Something without any order in it.
        w.run(set("stone,dirt,air,oak_stairs[facing=north],oak_log[axis=x]"), cuboid([3, 10, 5], [37, 30, 29]));
        let b = Bounds { from: [3, 10, 5], to: [37, 30, 29] };
        let before = w.all(b);
        w.run(
            Action::Copy { origin: pos([0, 0, 0]), only: None, entities: false, biomes: true },
            Some(Shape::Cuboid(b)),
        );
        for to in [[100, 0, 0], [101, 7, -90], [-33, -9, 50]] {
            let o = w.run(
                Action::Paste {
                    at: Some(pos(to)),
                    skip_air: false,
                    entities: false,
                    biomes: false,
                    only: None,
                    select: false,
                    also: vec![],
                },
                None,
            );
            assert!(w.all(b.by(to)) == before, "{to:?}");
            assert_eq!(o.bounds, Some(b.by(to)));
            w.undo(&o);
            assert!(w.all(b.by(to)).iter().all(|s| *s == 0 || b.by(to).from[1] < -60));
        }
        // Around and back again.
        let c = w.clip.clone().unwrap();
        let t = crate::Turn::quarters(1, 1);
        let mut k = c.turned(t);
        for _ in 0..3 {
            k = k.turned(t);
        }
        let mut same = true;
        Shape::Cuboid(c.bounds()).each(|p| same &= c.get(p) == k.get(p));
        assert!(same && k.offset == c.offset);

        let o = w.run(
            Action::Move { by: [5, 3, -4], leave: None, skip_air: false, entities: false, biomes: false, only: None },
            Some(Shape::Cuboid(b)),
        );
        assert!(w.all(b.by([5, 3, -4])) == before);
        assert_eq!(w.at([3, 10, 29]), "air");
        w.undo(&o);
        assert!(w.all(b) == before);
        let o = w.run(
            Action::Stack { by: [35, 0, 0], times: 3, skip_air: false, entities: false, biomes: false, only: None },
            Some(Shape::Cuboid(b)),
        );
        for n in 0..=3 {
            assert!(w.all(b.by([35 * n, 0, 0])) == before);
        }
        w.undo(&o);
        // Copies that overlap go over each other.
        let o = w.run(
            Action::Stack { by: [1, 0, 0], times: 2, skip_air: false, entities: false, biomes: false, only: None },
            Some(Shape::Cuboid(b)),
        );
        assert!(w.all(b.by([2, 0, 0])) == before);
        w.undo(&o);
        w.run(
            Action::Cut { origin: pos([0; 3]), leave: None, only: None, entities: false, biomes: false },
            Some(Shape::sphere([20, 20, 15], 4.0)),
        );
        assert_eq!(w.at([20, 20, 15]), "air");
        assert_eq!(w.at([3, 10, 5]), atomic_data::block_def_for_state(before[0]).name);
    }

    #[test]
    fn a_formula_without_an_end_is_an_error() {
        let mut w = World::flat();
        let set = |pattern: &str| Action::Set { pattern: pattern.into() };
        let unit = Coordinates::Unit;
        let formula = "while(1){}".to_string();
        let begun = std::time::Instant::now();
        for action in [
            set("=while(1){}"),
            set("#expression[while(1){}]"),
            Action::Replace { from: Some("=while(1){}".into()), to: "stone".into() },
            Action::Deform { formula: formula.clone(), coordinates: unit.clone() },
            Action::Generate {
                formula: formula.clone(),
                pattern: "stone".into(),
                coordinates: unit.clone(),
                hollow: true,
            },
            Action::GenerateBiome { formula, biome: "plains".into(), coordinates: unit, hollow: false },
        ] {
            let e = w.with(action, cuboid([0, 100, 0], [40, 140, 40]), None).err().expect("no end");
            assert!(e.contains("too long"), "{e}");
        }
        assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
    }

    #[test]
    fn formulas() {
        let mut w = World::flat();
        let b = cuboid([-10, 0, -10], [10, 20, 10]);
        let o = w.run(
            Action::Generate {
                formula: "x^2+y^2+z^2 < 1".into(),
                pattern: "stone".into(),
                coordinates: Coordinates::Unit,
                hollow: false,
            },
            b.clone(),
        );
        assert!((o.changed as f64 - 4.0 / 3.0 * std::f64::consts::PI * 1000.0).abs() < 200.0, "{}", o.changed);
        let up = w.run(
            Action::Deform { formula: "y-=3".into(), coordinates: Coordinates::World },
            cuboid([-10, 0, -10], [10, 30, 10]),
        );
        assert!(up.changed > 0);
        assert_eq!(w.at([0, 22, 0]), "stone");
        assert_eq!(w.at([0, 2, 0]), "air");
        let b = w.run(Action::SetBiome { biome: "desert".into() }, cuboid([0, 0, 0], [15, 15, 15]));
        assert_eq!(b.biomes.len(), 1);
    }

    #[test]
    fn land() {
        // There is a hill at 0, 0.
        let mut w = World::new(9, LevelType::Normal);
        let b = cuboid([0, 40, 0], [47, 200, 47]);
        let ground = || Some(Shape::cuboid([0, 40, 0], [47, 200, 47]));
        let p = |s: &str| s.to_string();
        // Where the ground is in the middle.
        let y =
            (40..200).rev().find(|y| w.at([24, *y, 24]) != "air" && !w.at([24, *y, 24]).contains("leaves")).unwrap();
        let at = pos([24, y, 24]);
        let list = vec![
            Action::Overlay { pattern: p("stone") },
            Action::Lay { pattern: p("stone,dirt") },
            Action::Naturalize,
            Action::Smooth { iterations: 3, ground: None },
            Action::Fall { within: false, leave: None },
            Action::Flora { density: 50.0 },
            Action::Snow { layers: true },
            Action::Thaw,
            Action::Lay { pattern: p("dirt") },
            Action::Green,
            Action::Forest { kind: p("oak"), density: 3.0 },
            Action::Forest { kind: p("random"), density: 3.0 },
            Action::Pumpkins { density: 2.0 },
            Action::Caves { size: 10, chance: 100.0 },
            Action::Ore { material: p("stone"), pattern: p("gold_block"), size: 20, count: 10, min_y: 0, max_y: 100 },
            Action::Ores { material: p("stone") },
            Action::Regenerate { seed: Some(77), biomes: true },
            Action::Line {
                points: vec![pos([0, 100, 0]), pos([40, 110, 9]), pos([3, 90, 40])],
                pattern: p("stone"),
                radius: 2.0,
                hollow: true,
                curve: true,
            },
            Action::Morph { at, radius: 5.0, erode: 1, erode_times: 2, fill: 6, fill_times: 0 },
            Action::Morph { at, radius: 5.0, erode: 6, erode_times: 0, fill: 1, fill_times: 2 },
            Action::Blend { at, radius: 5.0 },
            Action::Height {
                at,
                radius: 6,
                height: 5.0,
                image: None,
                turn: 0,
                flatten: false,
                steep: false,
                smooth: false,
            },
            Action::Height {
                at,
                radius: 6,
                height: 0.0,
                image: None,
                turn: 0,
                flatten: true,
                steep: true,
                smooth: false,
            },
            Action::Stencil { at, radius: 5, pattern: p("gold_block"), image: None, turn: 0 },
            Action::Layers { at, radius: 5.0, patterns: vec![p("sand"), p("sandstone")] },
            Action::Splatter { at, radius: 6.0, pattern: p("stone,dirt"), seeds: 10, growth: 3, solid: false },
            Action::Scatter { at, radius: 6.0, pattern: p("gold_block"), count: 5, distance: 2, on_top: true },
            Action::Shatter { at, radius: 6.0, pattern: p("lava"), count: 6 },
            Action::Rock { at, radius: [4.0, 5.0, 6.0], pattern: p("andesite"), roughness: 50.0, frequency: 40.0 },
            Action::Surface { at: pos([24, y, 24]), radius: 5.0, pattern: p("#existing,emerald_block") },
        ];
        for a in list {
            let name = format!("{a:?}");
            let before = w.all(Bounds { from: [-8, 30, -8], to: [55, 210, 55] });
            let t = std::time::Instant::now();
            // The surface moved with the things before.
            let a = match a {
                Action::Surface { radius, pattern, .. } => {
                    let y = (0..250).rev().find(|y| w.at([24, *y, 24]) != "air").unwrap();
                    Action::Surface { at: pos([24, y, 24]), radius, pattern }
                }
                a => a,
            };
            let o = w.run(a, ground());
            println!("{:>9} {:>8.2?} {name}", o.changed, t.elapsed());
            assert!(o.changed > 0 || matches!(name.as_str(), "Green" | "Thaw" | "Naturalize"), "{name} did nothing");
            w.undo(&o);
            assert!(w.all(Bounds { from: [-8, 30, -8], to: [55, 210, 55] }) == before, "{name}");
            w.run(Action::Regenerate { seed: None, biomes: false }, b.clone());
        }
    }

    #[test]
    fn liquids() {
        let mut w = World::flat();
        // A basin with an edge.
        w.run(set("stone"), cuboid([0, -60, 0], [20, -50, 20]));
        w.run(set("air"), cuboid([1, -59, 1], [19, -50, 19]));
        let o = w.run(
            Action::Fill {
                at: pos([10, -51, 10]),
                pattern: "water".into(),
                radius: 30.0,
                depth: 100,
                everywhere: false,
            },
            None,
        );
        assert_eq!(o.changed, 19 * 19 * 9);
        w.run(set("water[level=3]"), cuboid([3, -55, 3], [5, -55, 5]));
        assert_eq!(
            w.run(Action::FixFluid { at: pos([10, -51, 10]), fluid: "water".into(), radius: 30.0 }, None).changed,
            9
        );
        assert_eq!(
            w.run(Action::Find { at: pos([10, -51, 10]), radius: 100.0, mask: None }, None).changed,
            19 * 19 * 9
        );
        let found = w.found.clone();
        assert_eq!(w.run(set("glass"), found).changed, 19 * 19 * 9);
        w.run(set("water"), cuboid([1, -59, 1], [19, -51, 19]));
        assert_eq!(
            w.run(Action::Drain { at: pos([10, -51, 10]), radius: 30.0, waterlogged: false }, None).changed,
            19 * 19 * 9
        );
        assert_eq!(
            w.run(Action::Flood { at: pos([0, -60, 0]), pattern: "dirt".into(), radius: 30.0, mask: None }, None)
                .changed,
            21 * 21 * 11 - 19 * 19 * 10
        );
        w.run(set("stone"), cuboid([30, 0, 30], [39, 9, 39]));
        assert_eq!(w.run(Action::Naturalize, cuboid([30, 0, 30], [39, 20, 39])).changed, 400);
        assert_eq!([9, 8, 6, 5].map(|y| w.at([33, y, 33])), ["grass_block", "dirt", "dirt", "stone"]);
        // A tree that hangs in the air.
        w.run(set("oak_log"), cuboid([50, 0, 50], [50, 4, 50]));
        w.run(set("oak_leaves"), cuboid([49, 5, 49], [51, 6, 51]));
        assert_eq!(w.run(Action::FloatingTree { at: pos([50, 0, 50]) }, None).changed, 23);
        assert!(w.run(Action::Plant { at: pos([60, -60, 60]), kind: "oak".into() }, None).changed > 20);
    }
}
