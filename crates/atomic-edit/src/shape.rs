//! Which blocks belong to a region. Everything works on rows of blocks along x, so that whole sections are quick.

use crate::{Bounds, SIDES, add};
use atomic_plugin_api::Region;
use atomic_world::overlay::SectionBits;
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Blocks by section: `[x >> 4, y >> 4, z >> 4]`.
pub type Marked = FxHashMap<[i32; 3], Box<SectionBits>>;

#[derive(Clone, Debug)]
pub enum Shape {
    Cuboid(Bounds),
    Ellipsoid {
        center: [i32; 3],
        radius: [f64; 3],
    },
    Cylinder {
        center: [i32; 3],
        radius: [f64; 2],
        y: [i32; 2],
    },
    Polygon {
        corners: Vec<(i32, i32)>,
        y: [i32; 2],
    },
    /// Everything on the inner side of all planes `(normal, distance)`.
    Convex {
        planes: Vec<([f64; 3], f64)>,
        bounds: Bounds,
    },
    Pyramid {
        base: [i32; 3],
        size: i32,
    },
    /// Blocks of a shape with one next to them that is not in it: on any side, or only to the sides.
    Edge {
        of: Box<Shape>,
        walls: bool,
    },
    Marked {
        blocks: Arc<Marked>,
        bounds: Bounds,
    },
}

/// How much of a section is in a region.
pub enum Cover {
    None,
    Some(Box<SectionBits>),
    All,
}

fn span(from: f64, to: f64, x: i32, n: u32) -> u32 {
    let (a, b) = ((from.ceil() - f64::from(x)).max(0.0), (to.floor() - f64::from(x)).min(f64::from(n) - 1.0));
    if a > b {
        return 0;
    }
    let (a, b) = (a as u32, b as u32);
    ((1u64 << (b + 1)) - (1u64 << a)) as u32
}

impl Shape {
    pub fn cuboid(a: [i32; 3], b: [i32; 3]) -> Self {
        Self::Cuboid(Bounds::new(a, b))
    }

    pub fn sphere(center: [i32; 3], radius: f64) -> Self {
        Self::Ellipsoid { center, radius: [radius; 3] }
    }

    pub fn from_region(r: &Region, found: Option<&Shape>) -> crate::Result<Self> {
        let p = |b: &atomic_plugin_api::BlockPos| [b.x, b.y, b.z];
        let sane = |l: &[f64]| {
            if l.iter().all(|v| (0.0..1e6).contains(v)) { Ok(()) } else { Err("That radius does not work".to_string()) }
        };
        Ok(match r {
            Region::Cuboid { from, to } => Self::cuboid(p(from), p(to)),
            Region::Ellipsoid { center, radius } => {
                sane(radius)?;
                Self::Ellipsoid { center: p(center), radius: *radius }
            }
            Region::Cylinder { center, radius, min_y, max_y } => {
                sane(radius)?;
                Self::Cylinder { center: p(center), radius: *radius, y: [*min_y.min(max_y), *max_y.max(min_y)] }
            }
            Region::Polygon { corners, min_y, max_y } => {
                if corners.is_empty() || corners.len() > 4096 {
                    return Err("A polygon has 1 to 4096 corners".into());
                }
                Self::Polygon { corners: corners.clone(), y: [*min_y.min(max_y), *max_y.max(min_y)] }
            }
            Region::Convex { corners } => convex(&corners.iter().map(p).collect::<Vec<_>>())?,
            Region::Pyramid { base, size } => Self::Pyramid { base: p(base), size: (*size).clamp(0, 100_000) },
            Region::Shell { of } => Self::Edge { of: Box::new(Self::from_region(of, found)?), walls: false },
            Region::Blocks { blocks } => {
                let mut marked = Marked::default();
                blocks.iter().for_each(|b| {
                    mark(&mut marked, p(b));
                });
                Self::marked(marked).ok_or("There is nothing in that region")?
            }
            Region::Found => found.cloned().ok_or("Nothing was found yet")?,
        })
    }

    /// `None` if there is nothing.
    pub fn marked(blocks: Marked) -> Option<Self> {
        let mut bounds: Option<Bounds> = None;
        for (s, bits) in &blocks {
            atomic_world::overlay::each_bit(bits, |i| {
                let p = [s[0] * 16 + (i & 15) as i32, s[1] * 16 + (i >> 8) as i32, s[2] * 16 + (i >> 4 & 15) as i32];
                let one = Bounds { from: p, to: p };
                bounds = Some(bounds.map_or(one, |b| b.join(one)));
            });
        }
        Some(Self::Marked { blocks: Arc::new(blocks), bounds: bounds? })
    }

    pub fn edge(self, walls: bool) -> Self {
        Self::Edge { of: Box::new(self), walls }
    }

    pub fn bounds(&self) -> Bounds {
        match self {
            Self::Cuboid(b) | Self::Convex { bounds: b, .. } | Self::Marked { bounds: b, .. } => *b,
            Self::Ellipsoid { center, radius } => {
                let r: [i32; 3] = radius.map(|r| (r + 0.5) as i32);
                Bounds { from: std::array::from_fn(|i| center[i].saturating_sub(r[i])), to: add(*center, r) }
            }
            Self::Cylinder { center, radius, y } => {
                let r = radius.map(|r| (r + 0.5) as i32);
                Bounds {
                    from: [center[0].saturating_sub(r[0]), y[0], center[2].saturating_sub(r[1])],
                    to: [center[0].saturating_add(r[0]), y[1], center[2].saturating_add(r[1])],
                }
            }
            Self::Polygon { corners, y } => {
                let (xs, zs) = (corners.iter().map(|c| c.0), corners.iter().map(|c| c.1));
                Bounds {
                    from: [xs.clone().min().unwrap_or(0), y[0], zs.clone().min().unwrap_or(0)],
                    to: [xs.max().unwrap_or(0), y[1], zs.max().unwrap_or(0)],
                }
            }
            Self::Pyramid { base: [x, y, z], size: n } => {
                let r = (n - 1).max(0);
                Bounds {
                    from: [x.saturating_sub(r), *y, z.saturating_sub(r)],
                    to: [x.saturating_add(r), y + n - 1, z.saturating_add(r)],
                }
            }
            Self::Edge { of, .. } => of.bounds(),
        }
    }

    /// Blocks from `x` on, as bits; `n` is at most 18.
    pub fn row(&self, x: i32, y: i32, z: i32, n: u32) -> u32 {
        match self {
            Self::Cuboid(b) => {
                if !(b.from[1]..=b.to[1]).contains(&y) || !(b.from[2]..=b.to[2]).contains(&z) {
                    return 0;
                }
                span(b.from[0].into(), b.to[0].into(), x, n)
            }
            Self::Ellipsoid { center, radius } => {
                let r = radius.map(|r| r + 0.5);
                let (dy, dz) = (f64::from(y - center[1]) / r[1], f64::from(z - center[2]) / r[2]);
                let left = 1.0 - dy * dy - dz * dz;
                if left < 0.0 {
                    return 0;
                }
                let w = left.sqrt() * r[0];
                span(f64::from(center[0]) - w, f64::from(center[0]) + w, x, n)
            }
            Self::Cylinder { center, radius, y: [low, high] } => {
                let r = radius.map(|r| r + 0.5);
                let dz = f64::from(z - center[2]) / r[1];
                let left = 1.0 - dz * dz;
                if y < *low || y > *high || left < 0.0 {
                    return 0;
                }
                let w = left.sqrt() * r[0];
                span(f64::from(center[0]) - w, f64::from(center[0]) + w, x, n)
            }
            Self::Polygon { corners, y: [low, high] } => {
                if y < *low || y > *high {
                    return 0;
                }
                (0..n).fold(0, |a, i| a | (in_polygon(corners, x + i as i32, z) as u32) << i)
            }
            Self::Convex { planes, bounds: b } => {
                if !(b.from[1]..=b.to[1]).contains(&y) || !(b.from[2]..=b.to[2]).contains(&z) {
                    return 0;
                }
                let (mut low, mut high) = (f64::from(b.from[0]), f64::from(b.to[0]));
                for (k, d) in planes {
                    // k·p <= d
                    let left = d - k[1] * f64::from(y) - k[2] * f64::from(z) + 1e-6;
                    if k[0].abs() < 1e-9 {
                        if left < 0.0 {
                            return 0;
                        }
                    } else if k[0] > 0.0 {
                        high = high.min(left / k[0]);
                    } else {
                        low = low.max(left / k[0]);
                    }
                }
                span(low, high, x, n)
            }
            Self::Pyramid { base, size } => {
                let up = y - base[1];
                let r = size - 1 - up;
                if up < 0 || r < 0 || (z - base[2]).abs() > r {
                    return 0;
                }
                span((base[0] - r).into(), (base[0] + r).into(), x, n)
            }
            Self::Edge { of, walls } => {
                let wide = of.row(x - 1, y, z, n + 2);
                let own = wide >> 1 & ((1 << n) - 1);
                if own == 0 {
                    return 0;
                }
                let mut inner = wide & wide >> 2 & of.row(x, y, z - 1, n) & of.row(x, y, z + 1, n);
                if !walls {
                    inner &= of.row(x, y - 1, z, n) & of.row(x, y + 1, z, n);
                }
                own & !inner
            }
            Self::Marked { blocks, .. } => {
                let mut out = 0;
                let mut i = 0;
                while i < n {
                    let at = x + i as i32;
                    let run = (16 - (at & 15) as u32).min(n - i);
                    if let Some(b) = blocks.get(&[at >> 4, y >> 4, z >> 4]) {
                        let k = ((y & 15) << 8 | (z & 15) << 4 | at & 15) as usize;
                        let bits = (b[k >> 6] >> (k & 63)) as u32 & ((1u32 << run) - 1);
                        out |= bits << i;
                    }
                    i += run;
                }
                out
            }
        }
    }

    pub fn has(&self, [x, y, z]: [i32; 3]) -> bool {
        self.row(x, y, z, 1) != 0
    }

    /// Whether a box is inside if its corners are.
    fn no_dents(&self) -> bool {
        matches!(
            self,
            Self::Cuboid(_)
                | Self::Ellipsoid { .. }
                | Self::Cylinder { .. }
                | Self::Convex { .. }
                | Self::Pyramid { .. }
        )
    }

    /// The section with its lowest corner here.
    pub fn cover(&self, [x, y, z]: [i32; 3]) -> Cover {
        let own = Bounds { from: [x, y, z], to: [x + 15, y + 15, z + 15] };
        if own.meet(self.bounds()).is_empty() {
            return Cover::None;
        }
        if self.no_dents()
            && [y, y + 15].iter().all(|y| [z, z + 15].iter().all(|z| self.row(x, *y, *z, 16) & 0x8001 == 0x8001))
        {
            return Cover::All;
        }
        let mut bits = Box::new([0u64; 64]);
        let (mut any, mut all) = (0u64, u64::MAX);
        if let Self::Polygon { y: [low, high], .. } = self {
            // The same on every height.
            let layer: [u64; 4] = std::array::from_fn(|k| {
                (0..4).fold(0, |a, i| a | u64::from(self.row(x, *low, z + (k * 4 + i) as i32, 16)) << (16 * i))
            });
            for (k, w) in bits.iter_mut().enumerate() {
                *w = if (*low..=*high).contains(&(y + (k >> 2) as i32)) { layer[k & 3] } else { 0 };
                any |= *w;
                all &= *w;
            }
        } else {
            for (k, w) in bits.iter_mut().enumerate() {
                let (y, z) = (y + (k >> 2) as i32, z + (k & 3) as i32 * 4);
                *w = (0..4).fold(0, |a, i| a | u64::from(self.row(x, y, z + i, 16)) << (16 * i));
                any |= *w;
                all &= *w;
            }
        }
        match (any, all) {
            (0, _) => Cover::None,
            (_, u64::MAX) => Cover::All,
            _ => Cover::Some(bits),
        }
    }

    /// Call `f` with every block, layer by layer.
    pub fn each(&self, mut f: impl FnMut([i32; 3])) {
        let b = self.bounds();
        for y in b.from[1]..=b.to[1] {
            for z in b.from[2]..=b.to[2] {
                let mut x = b.from[0];
                while x <= b.to[0] {
                    let n = (b.to[0] - x + 1).min(16) as u32;
                    let mut bits = self.row(x, y, z, n);
                    while bits != 0 {
                        f([x + bits.trailing_zeros() as i32, y, z]);
                        bits &= bits - 1;
                    }
                    x += n as i32;
                }
            }
        }
    }
}

pub fn mark(l: &mut Marked, [x, y, z]: [i32; 3]) -> bool {
    let b = l.entry([x >> 4, y >> 4, z >> 4]).or_insert_with(|| Box::new([0; 64]));
    let i = ((y & 15) << 8 | (z & 15) << 4 | x & 15) as usize;
    let new = b[i >> 6] >> (i & 63) & 1 == 0;
    b[i >> 6] |= 1 << (i & 63);
    new
}

/// Whether a column is in a polygon or on its border.
fn in_polygon(corners: &[(i32, i32)], x: i32, z: i32) -> bool {
    let (x, z) = (i64::from(x), i64::from(z));
    let mut inside = false;
    let mut last = corners[corners.len() - 1];
    for c in corners {
        let ((ax, az), (bx, bz)) = ((i64::from(last.0), i64::from(last.1)), (i64::from(c.0), i64::from(c.1)));
        let cross = (bx - ax) * (z - az) - (bz - az) * (x - ax);
        if cross == 0 && (ax.min(bx)..=ax.max(bx)).contains(&x) && (az.min(bz)..=az.max(bz)).contains(&z) {
            return true;
        }
        if (az > z) != (bz > z) && (cross > 0) == (bz > az) {
            inside = !inside;
        }
        last = *c;
    }
    inside
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Hull of some points: every plane through three of them with all others on one side. Thin ones get planes around.
fn convex(corners: &[[i32; 3]]) -> crate::Result<Shape> {
    let mut l = corners.to_vec();
    l.sort_unstable();
    l.dedup();
    if l.is_empty() || l.len() > 200 {
        return Err("A convex region has 1 to 200 corners".into());
    }
    let bounds = l.iter().fold(Bounds { from: l[0], to: l[0] }, |b, p| b.join(Bounds { from: *p, to: *p }));
    // Thin shapes need some thickness, or no block would be exactly on them.
    let v: Vec<[f64; 3]> = l.iter().map(|p| p.map(f64::from)).collect();
    let mut solid = v.clone();
    let mut planes = hull(&solid);
    if planes.is_none() {
        solid = v.iter().flat_map(|p| SIDES.map(|s| std::array::from_fn(|i| p[i] + 0.5 * f64::from(s[i])))).collect();
        planes = hull(&solid);
    }
    Ok(Shape::Convex { planes: planes.ok_or("That region is flat")?, bounds })
}

fn hull(v: &[[f64; 3]]) -> Option<Vec<([f64; 3], f64)>> {
    let mut planes: Vec<([f64; 3], f64)> = Vec::new();
    let diff = |a: [f64; 3], b: [f64; 3]| std::array::from_fn::<f64, 3, _>(|i| a[i] - b[i]);
    for i in 0..v.len() {
        for j in i + 1..v.len() {
            for k in j + 1..v.len() {
                let n = cross(diff(v[j], v[i]), diff(v[k], v[i]));
                let len = dot(n, n).sqrt();
                if len < 1e-9 {
                    continue;
                }
                let n = n.map(|c| c / len);
                let d = dot(n, v[i]);
                let (mut low, mut high) = (false, false);
                for p in v {
                    let e = dot(n, *p) - d;
                    low |= e < -1e-7;
                    high |= e > 1e-7;
                    if low && high {
                        break;
                    }
                }
                let plane = match (low, high) {
                    (true, true) => continue,
                    // Everything in one plane.
                    (false, false) => return None,
                    (true, false) => (n, d),
                    (false, true) => (n.map(|c| -c), -d),
                };
                if !planes.iter().any(|(m, e)| dot(*m, plane.0) > 1.0 - 1e-9 && (e - plane.1).abs() < 1e-6) {
                    planes.push(plane);
                }
            }
        }
    }
    (!planes.is_empty()).then_some(planes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(s: &Shape) -> usize {
        let b = s.bounds();
        let mut n = 0;
        let sections = b.from.map(|v| v >> 4);
        let mut seen = 0;
        for x in sections[0]..=b.to[0] >> 4 {
            for y in sections[1]..=b.to[1] >> 4 {
                for z in sections[2]..=b.to[2] >> 4 {
                    let low = [x * 16, y * 16, z * 16];
                    let cover = s.cover(low);
                    for i in 0..4096usize {
                        let p = add(low, [(i & 15) as i32, (i >> 8) as i32, (i >> 4 & 15) as i32]);
                        let has = match &cover {
                            Cover::None => false,
                            Cover::All => true,
                            Cover::Some(b) => b[i >> 6] >> (i & 63) & 1 == 1,
                        };
                        assert_eq!(has, s.has(p), "{s:?} {p:?}");
                        assert!(!has || b.has(p));
                        n += has as usize;
                    }
                }
            }
        }
        s.each(|_| seen += 1);
        assert_eq!(seen, n);
        n
    }

    #[test]
    fn shapes_agree_with_themselves() {
        assert_eq!(same(&Shape::cuboid([-20, 3, 5], [19, 40, 70])), 40 * 38 * 66);
        let ball = Shape::sphere([3, 70, -9], 20.0);
        let n = same(&ball);
        let mut slow = 0;
        for x in -21i32..=21 {
            for y in -21i32..=21 {
                for z in -21i32..=21 {
                    slow += (f64::from(x * x + y * y + z * z).sqrt() <= 20.5) as usize;
                }
            }
        }
        assert_eq!(n, slow);
        let shell = ball.edge(false);
        assert!(same(&shell) < n / 4);
        assert_eq!(same(&Shape::Pyramid { base: [0, 0, 0], size: 5 }), 81 + 49 + 25 + 9 + 1);
        assert_eq!(same(&Shape::Cylinder { center: [0, 0, 0], radius: [0.0, 0.0], y: [3, 9] }), 7);
        assert_eq!(same(&Shape::Polygon { corners: vec![(0, 0), (30, 0), (30, 30), (0, 30)], y: [0, 1] }), 31 * 31 * 2);
        assert_eq!(same(&Shape::cuboid([0, 0, 0], [9, 9, 9]).edge(true)), 360);
        let cube: Vec<[i32; 3]> = (0..8).map(|i| [(i & 1) * 20, (i >> 1 & 1) * 20, (i >> 2) * 20]).collect();
        assert_eq!(same(&convex(&cube).unwrap()), 21 * 21 * 21);
        assert_eq!(same(&convex(&[[0, 0, 0], [10, 0, 0]]).unwrap()), 11);
        assert_eq!(same(&convex(&[[0, 5, 0], [10, 5, 0], [0, 5, 10], [10, 5, 10]]).unwrap()), 121);
        let mut m = Marked::default();
        [[1, 2, 3], [-1, -2, -3], [17, 2, 3]].iter().for_each(|p| {
            mark(&mut m, *p);
        });
        assert_eq!(same(&Shape::marked(m).unwrap()), 3);
    }
}
