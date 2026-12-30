//! Pictures out of colored blocks for holograms, from PNG files.

use flate2::read::ZlibDecoder;
use std::io::Read;

/// Lines and columns a picture can have, which is as many as a page has lines.
pub const SIDE: usize = 64;
const PIXELS: usize = 4096 * 4096;
/// Bytes of a file from somewhere else.
const FILE: usize = 8 << 20;
/// As wide as a block, whose 8 pixels have one more behind them.
const NOTHING: &str = "&r &l &r";

struct Picture {
    width: usize,
    height: usize,
    /// Red, green, blue, opacity
    pixels: Vec<[u8; 4]>,
}

/// Text that looks like a picture, `width` blocks wide.
pub fn lines(png: &[u8], width: usize) -> Result<Vec<String>, String> {
    let p = decode(png)?;
    let width = width.clamp(1, SIDE);
    // Letters are 9 pixels wide with the space between them, and lines 10 high.
    let height = ((p.height * width * 9) as f64 / (p.width * 10) as f64).round().max(1.0) as usize;
    if height > SIDE {
        return Err(format!(
            "With {width} columns it would have {height} lines, and {SIDE} is the most. Make it less wide"
        ));
    }
    let part = |i: usize, of: usize, all: usize| (i * all / of, ((i + 1) * all).div_ceil(of).min(all));
    let mut out = Vec::with_capacity(height);
    for y in 0..height {
        let (y0, y1) = part(y, height, p.height);
        let mut line = String::new();
        let mut last = None;
        for x in 0..width {
            let (x0, x1) = part(x, width, p.width);
            let mut sum = [0u64; 4];
            for q in (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| p.pixels[y * p.width + x]) {
                let a = u64::from(q[3]);
                (0..3).for_each(|i| sum[i] += u64::from(q[i]) * a);
                sum[3] += a;
            }
            let count = ((y1 - y0) * (x1 - x0)) as u64;
            if sum[3] < count * 128 {
                line += NOTHING;
                last = None;
                continue;
            }
            let color = [0, 1, 2].map(|i| (sum[i] / sum[3]) as u8);
            if last != Some(color) {
                line += &format!("&#{:02x}{:02x}{:02x}", color[0], color[1], color[2]);
                last = Some(color);
            }
            line.push('█');
        }
        out.push(line);
    }
    Ok(out)
}

fn decode(bytes: &[u8]) -> Result<Picture, String> {
    let broken = || "The picture is broken".to_string();
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("Only PNG pictures can be read")?;
    let (mut head, mut palette, mut clear, mut packed) = (None, Vec::new(), Vec::new(), Vec::new());
    while let Some((size, more)) = rest.split_first_chunk::<4>() {
        let size = u32::from_be_bytes(*size) as usize;
        let (kind, more) = more.split_first_chunk::<4>().ok_or_else(broken)?;
        let (body, more) = more.split_at_checked(size).ok_or_else(broken)?;
        match kind {
            b"IHDR" => head = Some(<[u8; 13]>::try_from(body).map_err(|_| broken())?),
            b"PLTE" => palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            b"tRNS" => clear = body.to_vec(),
            b"IDAT" => packed.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        rest = more.get(4..).ok_or_else(broken)?;
    }
    let h = head.ok_or_else(broken)?;
    let size = |i: usize| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
    let (width, height, depth, color) = (size(0), size(4), usize::from(h[8]), h[9]);
    if width == 0 || height == 0 || width.checked_mul(height).is_none_or(|n| n > PIXELS) {
        return Err("The picture is too large. Up to 4096 x 4096 pixels can be read".into());
    }
    if h[12] != 0 {
        return Err("Interlaced pictures cannot be read. Save it again without that".into());
    }
    let channels = match (color, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8 | 16) => 3,
        (4, 8 | 16) => 2,
        (6, 8 | 16) => 4,
        _ => return Err(broken()),
    };
    let row = (width * channels * depth).div_ceil(8);
    let step = (channels * depth).div_ceil(8);
    let mut raw = Vec::new();
    let whole = (row + 1) * height;
    ZlibDecoder::new(packed.as_slice()).take(whole as u64).read_to_end(&mut raw).map_err(|_| broken())?;
    if raw.len() != whole {
        return Err(broken());
    }
    let mut pixels = Vec::with_capacity(width * height);
    let mut before = vec![0u8; row];
    for line in raw.chunks_exact_mut(row + 1) {
        let (filter, line) = line.split_first_mut().ok_or_else(broken)?;
        for i in 0..row {
            let left = if i >= step { line[i - step] } else { 0 };
            let up = before[i];
            let corner = if i >= step { before[i - step] } else { 0 };
            let guess = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => {
                    let [a, b, c] = [left, up, corner].map(i32::from);
                    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        up
                    } else {
                        corner
                    }
                }
                _ => return Err(broken()),
            };
            line[i] = line[i].wrapping_add(guess);
        }
        before.copy_from_slice(line);
        // Only the first byte of large numbers counts.
        let sample = |x: usize, c: usize| {
            let i = x * channels + c;
            match depth {
                8 => line[i],
                16 => line[i * 2],
                _ => line[i * depth / 8] >> (8 - depth - i * depth % 8) & ((1 << depth) - 1),
            }
        };
        for x in 0..width {
            let s = |c: usize| sample(x, c);
            pixels.push(match color {
                0 => {
                    let v = if depth < 8 { (u16::from(s(0)) * 255 / ((1 << depth) - 1)) as u8 } else { s(0) };
                    let seen = depth > 8 || clear.get(1).is_none_or(|c| *c != s(0));
                    [v, v, v, if seen { 255 } else { 0 }]
                }
                2 => {
                    let gone = depth == 8 && clear.len() == 6 && [clear[1], clear[3], clear[5]] == [s(0), s(1), s(2)];
                    [s(0), s(1), s(2), if gone { 0 } else { 255 }]
                }
                3 => {
                    let i = usize::from(s(0));
                    let [r, g, b] = *palette.get(i).ok_or_else(broken)?;
                    [r, g, b, clear.get(i).copied().unwrap_or(255)]
                }
                4 => [s(0), s(0), s(0), s(1)],
                _ => [s(0), s(1), s(2), s(3)],
            });
        }
    }
    Ok(Picture { width, height, pixels })
}

/// Get a file from somewhere else. Takes as long as it takes, so nobody may wait for it.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let bad = |_| "The picture cannot be loaded from there".to_string();
        let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build().map_err(bad)?;
        let mut answer = client.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(bad)?;
        let mut out = Vec::new();
        while let Some(part) = answer.chunk().await.map_err(bad)? {
            if out.len() + part.len() > FILE {
                return Err("The picture has more than 8 MB".into());
            }
            out.extend_from_slice(&part);
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn png(width: u32, height: u32, depth: u8, color: u8, more: &[(&[u8; 4], &[u8])], raw: &[u8]) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], body: &[u8]| {
            out.extend((body.len() as u32).to_be_bytes());
            out.extend(kind);
            out.extend(body);
            out.extend([0; 4]);
        };
        let mut head = [width.to_be_bytes(), height.to_be_bytes()].concat();
        head.extend([depth, color, 0, 0, 0]);
        chunk(b"IHDR", &head);
        more.iter().for_each(|(k, b)| chunk(k, b));
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(raw).unwrap();
        chunk(b"IDAT", &z.finish().unwrap());
        chunk(b"IEND", &[]);
        out
    }

    #[test]
    fn a_picture_becomes_text() {
        // Two rows: red red, clear blue. The second one says what is different from the first.
        let raw = [1, 255, 0, 0, 255, 0, 0, 0, 0, 2, 0, 0, 0, 1, 1, 0, 255, 0];
        let l = lines(&png(2, 2, 8, 6, &[], &raw), 2).unwrap();
        assert_eq!(l, ["&#ff0000██", "&r &l &r&#0000ff█"]);
        // One column has the middle of all that can be seen.
        assert_eq!(lines(&png(2, 1, 8, 6, &[], &raw[..9]), 1).unwrap(), ["&#ff0000█"]);
    }

    #[test]
    fn a_palette_has_small_numbers() {
        let raw = [0, 0b0110_0000];
        let l = lines(&png(3, 1, 2, 3, &[(b"PLTE", &[0, 0, 0, 1, 2, 3, 4, 5, 6]), (b"tRNS", &[0])], &raw), 3).unwrap();
        assert_eq!(l, ["&#010203█&#040506█&r &l &r"]);
    }

    #[test]
    fn what_is_none_is_refused() {
        assert!(lines(b"GIF89a", 10).unwrap_err().contains("PNG"));
        let good = png(2, 1, 8, 2, &[], &[0, 1, 2, 3, 4, 5, 6]);
        assert!(lines(&good, 2).is_ok());
        assert!((0..good.len()).all(|n| lines(&good[..n], 2).is_err() || n > good.len() - 14));
        assert!(lines(&png(1, 100, 8, 0, &[], &[0; 200]), 5).unwrap_err().contains("less wide"));
        assert!(lines(&png(9999, 9999, 8, 0, &[], &[]), 5).unwrap_err().contains("too large"));
    }
}
