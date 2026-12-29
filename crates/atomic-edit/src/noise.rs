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

impl Kind {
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
