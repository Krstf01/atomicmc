//! Which blocks an edit may change.

use crate::expr::Expression;
use crate::frozen::{Reader, View};
use crate::kernel::{Bits, FULL, each_row, state_bits};
use crate::noise::{Kind, Rng};
use crate::shape::{Cover, Shape};
use crate::{SIDES, add};
use atomic_data::state_props;
use atomic_world::ChunkPos;
use atomic_world::blocks;
use atomic_world::overlay::each_bit;
use atomic_world::section::ChunkSection;
use std::sync::Arc;

/// A set of block states.
#[derive(Clone, Debug, PartialEq)]
pub struct States(Arc<[u64]>);

impl States {
    pub fn of(f: impl Fn(u16) -> bool) -> Self {
        let n = atomic_data::state_count();
        let mut l = vec![0u64; n.div_ceil(64)];
        (0..n).filter(|s| f(*s as u16)).for_each(|s| l[s >> 6] |= 1 << (s & 63));
        Self(l.into())
    }

    #[inline]
    pub fn has(&self, st: u16) -> bool {
        self.0[st as usize >> 6] >> (st & 63) & 1 == 1
    }

    fn join(&self, o: &Self, f: impl Fn(u64, u64) -> u64) -> Self {
        Self(self.0.iter().zip(o.0.iter()).map(|(a, b)| f(*a, *b)).collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    Any,
    Sky,
    Block,
    Opacity,
    Emitted,
}

#[derive(Clone, Debug)]
pub enum Mask {
    All,
    None,
    States(States),
    Not(Box<Mask>),
    And(Vec<Mask>),
    Or(Vec<Mask>),
    Region(Arc<Shape>),
    /// The block this far away fits.
    At([i32; 3], Box<Mask>),
    /// Between so many of the blocks on these sides fit.
    Near {
        of: Box<Mask>,
        sides: std::ops::Range<usize>,
        min: u32,
        max: u32,
    },
    Chance(f64, u64),
    Noise {
        kind: Kind,
        scale: f64,
        min: f64,
        max: f64,
        seed: u64,
    },
    Formula(Arc<Expression>),
    /// The same with coordinates that begin elsewhere and are longer than a block.
    Where {
        formula: Arc<Expression>,
        zero: [f64; 3],
        unit: [f64; 3],
    },
    Biome(Vec<u8>),
    Light(Light, u8, u8),
    /// How steep the ground is, in degrees.
    Angle(f64, f64),
    /// On the same line or plane as a place: x, y, z that count.
    Same([bool; 3], [i32; 3]),
    /// Between these distances of a place.
    Distance {
        from: [i32; 3],
        min: f64,
        max: f64,
    },
}

impl Mask {
    pub fn states(f: impl Fn(u16) -> bool) -> Self {
        Self::States(States::of(f))
    }

    pub fn is_all(&self) -> bool {
        matches!(self, Self::All)
    }

    pub fn and(self, o: Self) -> Self {
        match (self, o) {
            (Self::All, o) | (o, Self::All) => o,
            (Self::None, _) | (_, Self::None) => Self::None,
            (Self::States(a), Self::States(b)) => Self::States(a.join(&b, |a, b| a & b)),
            (Self::And(mut a), o) => {
                a.push(o);
                Self::And(a)
            }
            (a, b) => Self::And(vec![a, b]),
        }
    }

    pub fn or(self, o: Self) -> Self {
        match (self, o) {
            (Self::None, o) | (o, Self::None) => o,
            (Self::All, _) | (_, Self::All) => Self::All,
            (Self::States(a), Self::States(b)) => Self::States(a.join(&b, |a, b| a | b)),
            (Self::Or(mut a), o) => {
                a.push(o);
                Self::Or(a)
            }
            (a, b) => Self::Or(vec![a, b]),
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        match self {
            Self::All => Self::None,
            Self::None => Self::All,
            Self::States(s) => Self::states(|st| !s.has(st)),
            Self::Not(m) => *m,
            m => Self::Not(Box::new(m)),
        }
    }

    /// How far around a block it looks.
    pub fn reach(&self) -> i32 {
        match self {
            Self::Not(m) => m.reach(),
            Self::And(l) | Self::Or(l) => l.iter().map(Self::reach).max().unwrap_or(0),
            Self::At(d, m) => d.iter().map(|v| v.abs()).max().unwrap_or(0) + m.reach(),
            Self::Near { of, .. } => 1 + of.reach(),
            Self::Angle(..) => 4,
            _ => 0,
        }
    }

    pub fn test(&self, v: &dyn View, p: [i32; 3]) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::States(s) => s.has(v.get(p)),
            Self::Not(m) => !m.test(v, p),
            Self::And(l) => l.iter().all(|m| m.test(v, p)),
            Self::Or(l) => l.iter().any(|m| m.test(v, p)),
            Self::Region(s) => s.has(p),
            Self::At(d, m) => m.test(v, add(p, *d)),
            Self::Near { of, sides, min, max } => {
                let n = SIDES[sides.clone()].iter().filter(|d| of.test(v, add(p, **d))).count() as u32;
                (*min..=*max).contains(&n)
            }
            Self::Chance(c, seed) => Rng::at(*seed, p).unit() < *c,
            Self::Noise { kind, scale, min, max, seed } => (*min..=*max).contains(&kind.at(*seed, p, *scale)),
            Self::Formula(e) => e.run(&mut p.map(f64::from), &Around(v)).is_some_and(|v| v > 0.0),
            Self::Where { formula, zero, unit } => {
                let mut q: [f64; 3] = std::array::from_fn(|i| (f64::from(p[i]) - zero[i]) / unit[i]);
                formula.run(&mut q, &Around(v)).is_some_and(|v| v > 0.0)
            }
            Self::Biome(l) => l.contains(&v.biome(p)),
            Self::Light(kind, min, max) => {
                let light = v.light(p);
                let n = match kind {
                    Light::Any => light.0.max(light.1),
                    Light::Sky => light.0,
                    Light::Block => light.1,
                    Light::Opacity => atomic_data::state_opacity(v.get(p)),
                    Light::Emitted => atomic_data::state_luminance(v.get(p)),
                };
                (*min..=*max).contains(&n)
            }
            Self::Angle(min, max) => {
                let ground = |x: i32, z: i32| {
                    let at = |y: i32| state_props::full_block(v.get([p[0] + x, p[1] + y, p[2] + z]));
                    if at(0) {
                        (1..=4).find(|y| !at(*y)).unwrap_or(4) - 1
                    } else {
                        -(1..=4).find(|y| at(-*y)).unwrap_or(4)
                    }
                };
                let slope = |a: i32, b: i32| f64::from(a - b).abs() / 2.0;
                let steep = slope(ground(1, 0), ground(-1, 0)).max(slope(ground(0, 1), ground(0, -1)));
                (*min..=*max).contains(&steep.atan().to_degrees())
            }
            Self::Same(axes, q) => (0..3).all(|i| !axes[i] || p[i] == q[i]),
            Self::Distance { from, min, max } => {
                let d = (0..3).map(|i| f64::from(p[i] - from[i]).powi(2)).sum::<f64>().sqrt();
                (*min..=*max).contains(&d)
            }
        }
    }

    /// The blocks of `among` that fit, in the section with its lowest corner at `low`.
    pub fn bits(&self, r: &Reader, low: [i32; 3], s: &ChunkSection, among: &Bits) -> Bits {
        match self {
            Self::All => *among,
            Self::None => [0; 64],
            Self::States(l) => and(&state_bits(s, |st| l.has(st)), among),
            Self::Not(m) => {
                let b = m.bits(r, low, s, among);
                std::array::from_fn(|i| among[i] & !b[i])
            }
            Self::And(l) => l.iter().fold(*among, |a, m| if a == [0; 64] { a } else { m.bits(r, low, s, &a) }),
            Self::Or(l) => {
                let mut out = [0; 64];
                for m in l {
                    let left = std::array::from_fn(|i| among[i] & !out[i]);
                    let b = m.bits(r, low, s, &left);
                    out.iter_mut().zip(b).for_each(|(a, b)| *a |= b);
                }
                out
            }
            Self::Region(shape) => match shape.cover(low) {
                Cover::None => [0; 64],
                Cover::All => *among,
                Cover::Some(b) => and(&b, among),
            },
            Self::At([0, d @ (-1 | 1), 0], m) if matches!(**m, Self::States(_)) => {
                let own = m.bits(r, low, s, &FULL);
                // One layer is four words.
                let mut out: Bits = std::array::from_fn(|i| *own.get((i as i32 + d * 4) as usize).unwrap_or(&0));
                let next = low[1] + d * 16;
                let edge = if *d < 0 { 0..4 } else { 60..64 };
                if (r.min_y()..=r.max_y()).contains(&next) {
                    let other = r.section(ChunkPos::from_block(low[0], low[2]), ((next - r.min_y()) >> 4) as usize);
                    let b = m.bits(r, low, &other, &FULL);
                    edge.for_each(|i| out[i] = b[(i as i32 + d * 4 - d * 64) as usize]);
                } else if matches!(&**m, Self::States(l) if l.has(blocks::AIR)) {
                    out[edge].fill(u64::MAX);
                }
                and(&out, among)
            }
            Self::Noise { kind, scale, min, max, seed } => {
                let mut out = [0; 64];
                each_row(among, low, |i, p, bits| {
                    let fits = kind.row(*seed, p, *scale).map(|v| (*min..=*max).contains(&v));
                    out[i >> 6] |= u64::from(bits & packed(fits)) << (i & 63);
                });
                out
            }
            Self::Formula(_) | Self::Where { .. } => {
                let (formula, zero, unit) = match self {
                    Self::Where { formula, zero, unit } => (formula, *zero, *unit),
                    Self::Formula(f) => (f, [0.0; 3], [1.0; 3]),
                    _ => return [0; 64],
                };
                let mut out = [0; 64];
                each_row(among, low, |i, p, bits| {
                    let to = |k: usize, v: i32| (f64::from(v) - zero[k]) / unit[k];
                    let x = std::array::from_fn(|i| to(0, p[0] + i as i32));
                    let fits = match formula.row(&mut [x, [to(1, p[1]); 16], [to(2, p[2]); 16]]) {
                        Some(row) => row.map(|v| v > 0.0),
                        None => std::array::from_fn(|k| bits >> k & 1 == 1 && self.test(r, add(p, [k as i32, 0, 0]))),
                    };
                    out[i >> 6] |= u64::from(bits & packed(fits)) << (i & 63);
                });
                out
            }
            _ => {
                let mut out = [0; 64];
                each_bit(among, |i| {
                    let p = add(low, [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32]);
                    out[i >> 6] |= u64::from(self.test(r, p)) << (i & 63);
                });
                out
            }
        }
    }
}

fn packed(row: [bool; 16]) -> u16 {
    row.iter().enumerate().fold(0, |a, (i, v)| a | u16::from(*v) << i)
}

pub fn and(a: &Bits, b: &Bits) -> Bits {
    std::array::from_fn(|i| a[i] & b[i])
}

/// Formulas that ask for blocks of the world.
pub struct Around<'a>(pub &'a dyn View);

impl crate::expr::Ask for Around<'_> {
    fn block(&self, p: [f64; 3]) -> f64 {
        f64::from(atomic_data::state_to_block_id(self.0.get(p.map(|v| v.floor() as i32))))
    }
}
