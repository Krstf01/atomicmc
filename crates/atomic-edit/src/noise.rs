//! Noise and random numbers that are the same wherever they are asked from.

#[inline]
pub fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Fast enough to be asked for every block.
#[derive(Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn at(seed: u64, p: [i32; 3]) -> Self {
        Self(hash(seed, p))
    }

    #[inline]
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next() >> 32) * u64::from(n) >> 32) as u32
    }

    /// From 0 up to 1.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[inline]
pub fn hash(seed: u64, [x, y, z]: [i32; 3]) -> u64 {
    mix(seed
        ^ (x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Simplex,
    Perlin,
    Voronoi,
    Ridged,
}

fn corner(seed: u64, c: [i32; 3], d: [f64; 3]) -> f64 {
    let g = hash(seed, c) % 12;
    let (a, b) = match g >> 2 {
        0 => (d[0], d[1]),
        1 => (d[0], d[2]),
        _ => (d[1], d[2]),
    };
    (if g & 1 == 0 { a } else { -a }) + (if g & 2 == 0 { b } else { -b })
}

/// Gradient noise from -1 to 1.
pub fn perlin(seed: u64, p: [f64; 3]) -> f64 {
    let c = p.map(|v| v.floor());
    let d: [f64; 3] = std::array::from_fn(|i| p[i] - c[i]);
    let f = d.map(|t| t * t * t * (t * (t * 6.0 - 15.0) + 10.0));
    let c = c.map(|v| v as i32);
    let at = |i: i32, j: i32, k: i32| {
        corner(
            seed,
            [c[0].wrapping_add(i), c[1].wrapping_add(j), c[2].wrapping_add(k)],
            [d[0] - f64::from(i), d[1] - f64::from(j), d[2] - f64::from(k)],
        )
    };
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x = |j, k| mix(at(0, j, k), at(1, j, k), f[0]);
    let y = |k| mix(x(0, k), x(1, k), f[1]);
    mix(y(0), y(1), f[2]).clamp(-1.0, 1.0)
}

/// A number for the nearest of some random points, from -1 to 1.
pub fn voronoi(seed: u64, p: [f64; 3]) -> f64 {
    let c = p.map(|v| v.floor() as i32);
    let mut best = (f64::MAX, 0);
    for i in 0..27 {
        let q = [c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1];
        let h = hash(seed, q);
        let d: f64 =
            (0..3).map(|a| f64::from(q[a]) + (h >> (a * 16) & 0xFFFF) as f64 / 65536.0 - p[a]).map(|d| d * d).sum();
        if d < best.0 {
            best = (d, h);
        }
    }
    (best.1 >> 32) as f64 / f64::from(u32::MAX) * 2.0 - 1.0
}

pub fn octaves(
    seed: u64,
    p: [f64; 3],
    frequency: f64,
    count: u32,
    persistence: f64,
    f: impl Fn(u64, [f64; 3]) -> f64,
) -> f64 {
    let (mut sum, mut most, mut size, mut wave) = (0.0, 0.0, 1.0, frequency);
    for i in 0..count.clamp(1, 16) {
        sum += f(seed.wrapping_add(u64::from(i)), p.map(|v| v * wave)) * size;
        most += size;
        size *= persistence;
        wave *= 2.0;
    }
    sum / most
}

/// [`perlin`] at sixteen places along x. The corners around them are only looked at once.
fn perlin_row(seed: u64, x: &[f64; 16], y: f64, z: f64) -> [f64; 16] {
    let smooth = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let ([cy, cz], mut cell) = ([y, z].map(|v| v.floor()), f64::NAN);
    let (dy, dz) = (y - cy, z - cz);
    let (fy, fz) = (smooth(dy), smooth(dz));
    // On both sides along x: how high it is there, and how steep.
    let mut sides = [[0.0; 2]; 2];
    std::array::from_fn(|i| {
        let c = x[i].floor();
        if c != cell {
            cell = c;
            for (n, side) in sides.iter_mut().enumerate() {
                *side = [0.0; 2];
                for (j, k) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let at =
                        [(c as i32).wrapping_add(n as i32), (cy as i32).wrapping_add(j), (cz as i32).wrapping_add(k)];
                    let part = (if j == 0 { 1.0 - fy } else { fy }) * (if k == 0 { 1.0 - fz } else { fz });
                    let d = [0.0, dy - f64::from(j), dz - f64::from(k)];
                    let flat = corner(seed, at, d);
                    side[0] += flat * part;
                    side[1] += (corner(seed, at, [1.0, d[1], d[2]]) - flat) * part;
                }
            }
        }
        let d = x[i] - c;
        let (a, b) = (sides[0][0] + sides[0][1] * d, sides[1][0] + sides[1][1] * (d - 1.0));
        (a + (b - a) * smooth(d)).clamp(-1.0, 1.0)
    })
}

/// [`voronoi`] at sixteen places along x.
fn voronoi_row(seed: u64, x: &[f64; 16], y: f64, z: f64) -> [f64; 16] {
    let (cy, cz, mut cell) = (y.floor() as i32, z.floor() as i32, f64::NAN);
    // Where each point is along x, how far it is on the other axes, and its number.
    let mut points = [(0.0, 0.0, 0u64); 27];
    std::array::from_fn(|i| {
        let c = x[i].floor();
        if c != cell {
            cell = c;
            for (i, p) in (0..27).zip(points.iter_mut()) {
                let q = [c as i32 + i % 3 - 1, cy + i / 3 % 3 - 1, cz + i / 9 - 1];
                let h = hash(seed, q);
                let at: [f64; 3] = std::array::from_fn(|a| f64::from(q[a]) + (h >> (a * 16) & 0xFFFF) as f64 / 65536.0);
                *p = (at[0], (at[1] - y).powi(2) + (at[2] - z).powi(2), h);
            }
        }
        let mut best = (f64::MAX, 0);
        for (px, rest, h) in &points {
            let d = (px - x[i]).powi(2) + rest;
            best = if d < best.0 { (d, *h) } else { best };
        }
        (best.1 >> 32) as f64 / f64::from(u32::MAX) * 2.0 - 1.0
    })
}

impl Kind {
    /// The same as [`at`](Self::at) for this block and the fifteen behind it along x, but much faster.
    pub fn row(self, seed: u64, p: [i32; 3], scale: f64) -> [f64; 16] {
        let to = |v: i32| (f64::from(v) + 0.37) / scale;
        let x: [f64; 16] = std::array::from_fn(|i| to(p[0] + i as i32));
        let (y, z) = (to(p[1]), to(p[2]));
        let octaves = |change: fn(f64) -> f64| {
            let (mut sum, mut size, mut wave) = ([0.0; 16], 1.0, 1.0);
            for i in 0..4 {
                let row = perlin_row(seed.wrapping_add(i), &x.map(|v| v * wave), y * wave, z * wave);
                sum.iter_mut().zip(row).for_each(|(s, v)| *s += change(v) * size);
                (size, wave) = (size * 0.5, wave * 2.0);
            }
            sum.map(|v| v / 1.875)
        };
        let row = match self {
            Self::Voronoi => voronoi_row(seed, &x, y, z).map(|v| v * 0.5 + 0.5),
            Self::Perlin => octaves(|v| v).map(|v| v * 0.8 + 0.5),
            Self::Simplex => perlin_row(seed, &x, y, z).map(|v| v * 0.7 + 0.5),
            Self::Ridged => octaves(|v| v.abs() * 2.0).map(|v| 1.0 - v),
        };
        row.map(|v| v.clamp(0.0, 0.999_999))
    }

    /// From 0 up to 1.
    pub fn at(self, seed: u64, p: [i32; 3], scale: f64) -> f64 {
        // Whole numbers are always 0.
        let p = p.map(|v| (f64::from(v) + 0.37) / scale);
        let v = match self {
            Self::Voronoi => voronoi(seed, p) * 0.5 + 0.5,
            Self::Perlin => octaves(seed, p, 1.0, 4, 0.5, perlin) * 0.8 + 0.5,
            Self::Simplex => perlin(seed, p) * 0.7 + 0.5,
            Self::Ridged => 1.0 - octaves(seed, p, 1.0, 4, 0.5, |s, p| perlin(s, p).abs() * 2.0),
        };
        v.clamp(0.0, 0.999_999)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_the_same_as_single_blocks() {
        for kind in [Kind::Simplex, Kind::Perlin, Kind::Voronoi, Kind::Ridged] {
            for (p, scale) in [([-37, 5, 90], 3.0), ([1000, -64, -7], 10.0), ([0, 0, 0], 0.7), ([3, 9, -900], 200.0)] {
                for (i, v) in kind.row(9, p, scale).into_iter().enumerate() {
                    let one = kind.at(9, [p[0] + i as i32, p[1], p[2]], scale);
                    assert!((one - v).abs() < 1e-9, "{kind:?} {p:?}: {one} {v}");
                }
            }
        }
    }
}
