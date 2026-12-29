//! What blocks become.

use crate::clip::Clipboard;
use crate::expr::Expression;
use crate::frozen::View;
use crate::mask::{Around, Mask};
use crate::noise::{Kind, Rng};
use crate::{add, sub};
use atomic_data::{block_state, state_props};
use std::sync::{Arc, LazyLock};

pub type Nbt = Arc<str>;

#[derive(Clone, Debug)]
pub enum Pattern {
    One(u16),
    /// A block with data.
    With(u16, Nbt),
    Random(Arc<Random>),
    /// What is there already.
    Existing,
    /// The clipboard, over and over, with its lowest corner here.
    Clipboard(Arc<Clipboard>, [i32; 3]),
    /// Another block with the same properties.
    Type(u16),
    /// The same block with other properties.
    Properties(Arc<[(String, String)]>),
    Masked(Mask, Box<Pattern>, Box<Pattern>),
    /// One after the other along these axes, `scale` blocks each.
    Row {
        of: Arc<[Pattern]>,
        axes: [bool; 3],
        scale: i32,
    },
    Noise {
        of: Arc<Random>,
        kind: Kind,
        scale: f64,
        seed: u64,
    },
    /// As if the block was elsewhere, up to that far in any direction if `random`. With a mask, only where it fits.
    Shifted {
        by: [i32; 3],
        random: bool,
        solid: bool,
        of: Box<Pattern>,
    },
    /// The same along some axes.
    Flat([bool; 3], Box<Pattern>),
    /// The number of a block.
    Formula(Arc<Expression>),
    /// The block with the nearest color after changing it.
    Tint([f32; 3], Tone),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Mix with the color by so much.
    Mix(f32),
    Lighter(f32),
    Gray(f32),
}

#[derive(Debug)]
pub struct Random {
    pub of: Vec<Pattern>,
    /// For each one: how much of its share it keeps (of 65,536), and who gets the rest.
    table: Vec<(u32, u16)>,
    /// Shares added up, from 0 to 1.
    sums: Vec<f64>,
    /// The states if there is nothing else in it.
    pub plain: Option<Vec<u16>>,
}

impl Random {
    pub fn new(of: Vec<(f64, Pattern)>) -> crate::Result<Self> {
        let sum: f64 = of.iter().map(|o| o.0).sum();
        if of.is_empty() || of.len() > 60_000 || !sum.is_finite() || sum <= 0.0 || of.iter().any(|o| o.0 < 0.0) {
            return Err("The shares of the pattern do not work out".into());
        }
        let n = of.len();
        let mut share: Vec<f64> = of.iter().map(|o| o.0 / sum * n as f64).collect();
        let mut table: Vec<(u32, u16)> = (0..n).map(|i| (65536, i as u16)).collect();
        let (mut small, mut large): (Vec<usize>, Vec<usize>) = (0..n).partition(|i| share[*i] < 1.0);
        while let (Some(s), Some(l)) = (small.pop(), large.last().copied()) {
            table[s] = ((share[s] * 65536.0) as u32, l as u16);
            share[l] -= 1.0 - share[s];
            if share[l] < 1.0 {
                large.pop();
                small.push(l);
            }
        }
        let mut before = 0.0;
        let sums = of
            .iter()
            .map(|o| {
                before += o.0 / sum;
                before
            })
            .collect();
        let of: Vec<Pattern> = of.into_iter().map(|o| o.1).collect();
        let plain = of.iter().map(|p| if let Pattern::One(s) = p { Some(*s) } else { None }).collect();
        Ok(Self { of, table, sums, plain })
    }

    #[inline]
    pub fn pick(&self, r: u32) -> usize {
        let i = ((r >> 16) as usize * self.table.len()) >> 16;
        let (keep, other) = self.table[i];
        if r & 0xFFFF < keep { i } else { other as usize }
    }

    /// Which one belongs to a number from 0 to 1.
    pub fn place(&self, v: f64) -> usize {
        self.sums.partition_point(|s| *s <= v).min(self.of.len() - 1)
    }

    fn part(&self, v: f64) -> &Pattern {
        &self.of[self.place(v)]
    }
}

/// Colors on maps, which are close to what blocks look like.
#[rustfmt::skip]
const COLORS: [u32; 62] = [
    0x000000, 0x7FB238, 0xF7E9A3, 0xC7C7C7, 0xFF0000, 0xA0A0FF, 0xA7A7A7, 0x007C00, 0xFFFFFF, 0xA4A8B8, 0x976D4D, 0x707070,
    0x4040FF, 0x8F7748, 0xFFFCF5, 0xD87F33, 0xB24CD8, 0x6699D8, 0xE5E533, 0x7FCC19, 0xF27FA5, 0x4C4C4C, 0x999999, 0x4C7F99,
    0x7F3FB2, 0x334CB2, 0x664C33, 0x667F33, 0x993333, 0x191919, 0xFAEE4D, 0x5CDBD5, 0x4A80FF, 0x00D93A, 0x815631, 0x700200,
    0xD1B1A1, 0x9F5224, 0x95576C, 0x706C8A, 0xBA8524, 0x677535, 0xA04D4E, 0x392923, 0x876B62, 0x575C5C, 0x7A4958, 0x4C3E5C,
    0x4C3223, 0x4C522A, 0x8E3C2E, 0x251610, 0xBD3031, 0x943F61, 0x5C191D, 0x167E86, 0x3A8E8C, 0x562C3E, 0x14B485, 0x646464,
    0xD8AF93, 0x7FA796,
];

fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| (c >> s & 255) as f32)
}

pub fn color(st: u16) -> [f32; 3] {
    rgb(COLORS.get(state_props::map_color(st) as usize).copied().unwrap_or(0))
}

/// Full, plain blocks with their colors.
static PAINTS: LazyLock<Vec<(u16, [f32; 3])>> = LazyLock::new(|| {
    let nice = |n: &str| {
        ["_concrete", "_terracotta", "_wool", "_planks"].iter().any(|e| n.ends_with(e))
            || matches!(
                n,
                "stone"
                    | "dirt"
                    | "sand"
                    | "terracotta"
                    | "snow_block"
                    | "deepslate"
                    | "netherrack"
                    | "gold_block"
                    | "diamond_block"
                    | "emerald_block"
                    | "lapis_block"
                    | "warped_wart_block"
                    | "clay"
                    | "raw_iron_block"
                    | "verdant_froglight"
            )
    };
    let mut seen = Vec::new();
    (0..atomic_data::state_count() as u16)
        .filter(|s| {
            let id = atomic_data::state_to_block_id(*s);
            let new = seen.last() != Some(&id);
            seen.push(id);
            new && nice(atomic_data::block_def(id).name)
        })
        .map(|s| (s, color(s)))
        .collect()
});

pub fn nearest(c: [f32; 3]) -> u16 {
    let far = |a: &[f32; 3]| (0..3).map(|i| (a[i] - c[i]).powi(2)).sum::<f32>();
    PAINTS.iter().min_by(|a, b| far(&a.1).total_cmp(&far(&b.1))).map_or(1, |p| p.0)
}

impl Pattern {
    pub fn get(&self, v: &dyn View, p: [i32; 3], old: u16, rng: &mut Rng) -> u16 {
        match self {
            Self::One(s) | Self::With(s, _) => *s,
            Self::Random(r) => r.of[r.pick((rng.next() >> 32) as u32)].get(v, p, old, rng),
            Self::Existing => old,
            Self::Clipboard(c, at) => c.get(repeated(c, sub(p, *at))).unwrap_or(old),
            Self::Type(b) => block_state::state_properties(old)
                .into_iter()
                .fold(*b, |s, (k, v)| block_state::with_property(s, k, v).unwrap_or(s)),
            Self::Properties(l) => l.iter().fold(old, |s, (k, v)| block_state::with_property(s, k, v).unwrap_or(s)),
            Self::Masked(m, a, b) => if m.test(v, p) { a } else { b }.get(v, p, old, rng),
            Self::Row { of, axes, scale } => {
                let sum: i32 = (0..3).filter(|i| axes[*i]).map(|i| p[i].div_euclid(*scale)).sum();
                of[sum.rem_euclid(of.len() as i32) as usize].get(v, p, old, rng)
            }
            Self::Noise { of, kind, scale, seed } => of.part(kind.at(*seed, p, *scale)).get(v, p, old, rng),
            Self::Shifted { by, random, solid, of } => {
                let d = if *random { by.map(|n| rng.below(n.unsigned_abs() * 2 + 1) as i32 - n.abs()) } else { *by };
                let q = add(p, d);
                let there = v.get(q);
                if *solid && !state_props::full_block(there) {
                    return of.get(v, p, old, rng);
                }
                of.get(v, q, there, rng)
            }
            Self::Flat(axes, of) => {
                let q = std::array::from_fn(|i| if axes[i] { 0 } else { p[i] });
                of.get(v, q, old, &mut Rng::at(0x5EED, q))
            }
            Self::Formula(e) => {
                let n = e.run(&mut p.map(f64::from), &Around(v)).unwrap_or(-1.0);
                if n >= 0.0 && n < f64::from(u16::MAX) && (n as usize) < atomic_data::state_count() {
                    n as u16
                } else {
                    old
                }
            }
            Self::Tint(with, tone) => {
                let c = color(old);
                let gray = c.iter().sum::<f32>() / 3.0;
                nearest(std::array::from_fn(|i| match tone {
                    Tone::Mix(t) => c[i] + (with[i] - c[i]) * t,
                    Tone::Lighter(t) => {
                        if *t > 0.0 {
                            c[i] + (255.0 - c[i]) * t
                        } else {
                            c[i] * (1.0 + t)
                        }
                    }
                    Tone::Gray(t) => (c[i] + (gray - c[i]) * t).clamp(0.0, 255.0),
                }))
            }
        }
    }

    /// Whether blocks can come with data.
    pub fn has_nbt(&self) -> bool {
        match self {
            Self::With(..) => true,
            Self::Clipboard(c, _) => !c.nbt.is_empty(),
            Self::Random(r) | Self::Noise { of: r, .. } => r.of.iter().any(Self::has_nbt),
            Self::Masked(_, a, b) => a.has_nbt() || b.has_nbt(),
            Self::Row { of, .. } => of.iter().any(Self::has_nbt),
            Self::Shifted { of, .. } | Self::Flat(_, of) => of.has_nbt(),
            _ => false,
        }
    }

    /// The data of the block that was chosen for a place.
    pub fn nbt(&self, p: [i32; 3], st: u16) -> Option<Nbt> {
        match self {
            Self::With(s, n) => (*s == st).then(|| n.clone()),
            Self::Clipboard(c, at) => c.nbt.get(&repeated(c, sub(p, *at))).cloned(),
            Self::Random(r) | Self::Noise { of: r, .. } => r.of.iter().find_map(|o| o.nbt(p, st)),
            Self::Masked(_, a, b) => a.nbt(p, st).or_else(|| b.nbt(p, st)),
            Self::Row { of, .. } => of.iter().find_map(|o| o.nbt(p, st)),
            Self::Shifted { of, .. } | Self::Flat(_, of) => of.nbt(p, st),
            _ => None,
        }
    }

    /// Whether every block becomes the same whatever is there.
    pub fn one(&self) -> Option<u16> {
        match self {
            Self::One(s) | Self::With(s, _) => Some(*s),
            _ => None,
        }
    }

    pub fn reach(&self) -> i32 {
        match self {
            Self::Shifted { by, of, .. } => by.iter().map(|v| v.abs()).max().unwrap_or(0) + of.reach(),
            Self::Random(r) | Self::Noise { of: r, .. } => r.of.iter().map(Self::reach).max().unwrap_or(0),
            Self::Masked(m, a, b) => m.reach().max(a.reach()).max(b.reach()),
            Self::Row { of, .. } => of.iter().map(Self::reach).max().unwrap_or(0),
            Self::Flat(_, of) => of.reach(),
            _ => 0,
        }
    }
}

fn repeated(c: &Clipboard, p: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|i| p[i].rem_euclid(c.size[i]))
}
