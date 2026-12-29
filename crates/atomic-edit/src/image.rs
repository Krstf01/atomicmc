//! Just enough of PNG for pictures of heights: 8 bits for each channel, not interlaced.

use std::io::Read;

pub struct Heights {
    pub side: [u32; 2],
    /// From 0 to 1, line by line.
    pub at: Vec<f32>,
}

impl Heights {
    /// Around the middle, `x` and `z` from -1 to 1.
    pub fn get(&self, x: f64, z: f64) -> f64 {
        let place = |v: f64, n: u32| ((v + 1.0) / 2.0 * f64::from(n)) as i64;
        let (x, z) = (place(x, self.side[0]), place(z, self.side[1]));
        if x < 0 || z < 0 || x >= self.side[0].into() || z >= self.side[1].into() {
            return 0.0;
        }
        self.at[(z * i64::from(self.side[0]) + x) as usize].into()
    }
}

pub fn png(bytes: &[u8]) -> Option<Heights> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let (mut side, mut channels, mut packed, mut palette) = ([0u32; 2], 0usize, Vec::new(), Vec::new());
    let mut kind = 0;
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().ok()?) as usize;
        let (name, data) = (&rest[4..8], rest.get(8..8 + len)?);
        match name {
            b"IHDR" => {
                side = [
                    u32::from_be_bytes(data.get(..4)?.try_into().ok()?),
                    u32::from_be_bytes(data.get(4..8)?.try_into().ok()?),
                ];
                kind = *data.get(9)?;
                channels = match kind {
                    0 | 3 => 1,
                    4 => 2,
                    2 => 3,
                    6 => 4,
                    _ => return None,
                };
                if data[8] != 8 || *data.get(12)? != 0 || side.iter().any(|s| *s == 0 || *s > 4096) {
                    return None;
                }
            }
            b"PLTE" => palette = data.to_vec(),
            b"IDAT" => packed.extend_from_slice(data),
            _ => {}
        }
        rest = rest.get(12 + len..)?;
    }
    let line = side[0] as usize * channels;
    let whole = (line + 1) * side[1] as usize;
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(packed.as_slice()).take(whole as u64).read_to_end(&mut raw).ok()?;
    if raw.len() != whole || line == 0 {
        return None;
    }
    let mut above = vec![0u8; line];
    let mut at = Vec::with_capacity(side[0] as usize * side[1] as usize);
    for l in raw.chunks_exact(line + 1) {
        let mut now = l[1..].to_vec();
        for i in 0..line {
            let a = if i >= channels { now[i - channels] } else { 0 };
            let (b, c) = (above[i], if i >= channels { above[i - channels] } else { 0 });
            let add = match l[0] {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => {
                    let p = i16::from(a) + i16::from(b) - i16::from(c);
                    let far = |v: u8| (p - i16::from(v)).abs();
                    if far(a) <= far(b) && far(a) <= far(c) {
                        a
                    } else if far(b) <= far(c) {
                        b
                    } else {
                        c
                    }
                }
                _ => return None,
            };
            now[i] = now[i].wrapping_add(add);
        }
        for p in now.chunks_exact(channels) {
            let gray = |c: &[u8]| c.iter().map(|v| f32::from(*v)).sum::<f32>() / c.len() as f32 / 255.0;
            at.push(match kind {
                3 => gray(palette.get(p[0] as usize * 3..p[0] as usize * 3 + 3)?),
                4 => gray(&p[..1]) * f32::from(p[1]) / 255.0,
                6 => gray(&p[..3]) * f32::from(p[3]) / 255.0,
                _ => gray(p),
            });
        }
        above = now;
    }
    Some(Heights { side, at })
}
