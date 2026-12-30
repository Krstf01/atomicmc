//! Reads masks and patterns the way people know them from WorldEdit.

use crate::Result;
use crate::clip::Clipboard;
use crate::expr::{Clock, Expression};
use crate::mask::{Light, Mask};
use crate::noise::Kind;
use crate::pattern::{Pattern, Random, Tone};
use crate::shape::Shape;
use atomic_data::block_state::{get_property, with_property};
use atomic_data::generated::tags::BLOCK_TAG_NAMES;
use atomic_data::{block_has_tag, state_props, state_to_block_id};
use atomic_world::blocks;
use std::sync::Arc;

/// What masks and patterns can refer to.
#[derive(Clone, Default)]
pub struct Parser {
    pub region: Option<Arc<Shape>>,
    pub clipboard: Option<Arc<Clipboard>>,
    pub seed: u64,
    /// Blocks by the numbers of 1.12.
    pub numbered: Option<fn(u16, u8) -> u16>,
    /// For all formulas of the edit.
    pub clock: Arc<Clock>,
}

/// Whether a pattern and a mask make sense, as far as that can be told without a region.
pub fn check(pattern: Option<&str>, mask: Option<&str>, numbered: fn(u16, u8) -> u16) -> Result<()> {
    let some = Clipboard {
        size: [1; 3],
        offset: [0; 3],
        origin: [0; 3],
        sections: Clipboard::from_blocks([1; 3], &[0]),
        nbt: Default::default(),
        entities: Vec::new(),
        biomes: None,
        turn: crate::Turn::SAME,
    };
    let p = Parser {
        region: Some(Arc::new(Shape::cuboid([0; 3], [0; 3]))),
        clipboard: Some(Arc::new(some)),
        seed: 0,
        numbered: Some(numbered),
        clock: Arc::default(),
    };
    pattern.map(|t| p.pattern(t)).transpose()?;
    mask.map(|t| p.mask(t)).transpose()?;
    Ok(())
}

/// Whether there may be a formula in a pattern or a mask, which can take long for every block. Properties of blocks
/// are none: in `oak_log[axis=x]` something stands before the sign.
pub fn may_calculate(text: &str) -> bool {
    let bare = |(i, _): (usize, &str)| !text[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    text.contains("expression") || text.match_indices('=').any(bare)
}

/// Split where a character is not in brackets or quotes.
fn split(text: &str, by: impl Fn(char) -> bool) -> Vec<&str> {
    let (mut deep, mut quoted, mut from) = (0i32, false, 0);
    let mut out = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '[' | '{' | '(' if !quoted => deep += 1,
            ']' | '}' | ')' if !quoted => deep -= 1,
            c if !quoted && deep == 0 && by(c) => {
                out.push(text[from..i].trim());
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(text[from..].trim());
    out
}

/// `name[a][b]` as `name` and `a`, `b`.
fn arguments(text: &str) -> Result<(&str, Vec<&str>)> {
    let Some(i) = text.find('[') else { return Ok((text, Vec::new())) };
    let (name, mut rest) = text.split_at(i);
    let mut out = Vec::new();
    while !rest.is_empty() {
        let mut deep = 0;
        let end = rest.char_indices().find(|(_, c)| {
            deep += (*c == '[') as i32 - (*c == ']') as i32;
            deep == 0
        });
        let (end, _) =
            end.filter(|_| rest.starts_with('[')).ok_or_else(|| format!("The brackets in {text} do not match"))?;
        out.push(rest[1..end].trim());
        rest = &rest[end + 1..];
    }
    Ok((name, out))
}

fn number(l: &[&str], i: usize, else_: f64) -> Result<f64> {
    match l.get(i) {
        None => Ok(else_),
        Some(t) => t.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{t} is no number")),
    }
}

fn whole(l: &[&str], i: usize, else_: i32) -> Result<i32> {
    Ok(number(l, i, else_.into())? as i32)
}

fn tag(name: &str) -> Result<u16> {
    let name = name.trim_start_matches("minecraft:");
    BLOCK_TAG_NAMES.iter().find(|t| t.0 == name).map(|t| t.1).ok_or_else(|| format!("There is no tag {name}"))
}

fn properties(text: &str) -> Result<Vec<(String, String)>> {
    let one = |p: &str| {
        p.split_once('=')
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .ok_or_else(|| format!("{p} is no property"))
    };
    split(text, |c| c == ',').into_iter().filter(|p| !p.is_empty()).map(one).collect()
}

/// Names people use for blocks that are called something else.
fn alias(name: &str) -> &str {
    match name {
        "grass" => "short_grass",
        "sign" => "oak_sign",
        "wood" | "planks" => "oak_planks",
        "log" => "oak_log",
        "leaves" => "oak_leaves",
        "slab" => "smooth_stone_slab",
        "brick" => "bricks",
        "stonebrick" => "stone_bricks",
        "wool" => "white_wool",
        "bed" => "red_bed",
        "0" => "air",
        "hand" => "air",
        n => n,
    }
}

impl Parser {
    fn block_name(&self, text: &str) -> Result<u16> {
        let name = text.trim().trim_start_matches("minecraft:").to_ascii_lowercase();
        if name.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            let (id, data) = name.split_once(':').unwrap_or((&name, "0"));
            if let (Some(f), Ok(id), Ok(data)) = (self.numbered, id.parse(), data.parse()) {
                let st = f(id, data);
                if st != blocks::AIR || id == 0 {
                    return Ok(st);
                }
            }
        }
        atomic_data::default_state_by_name(alias(&name)).ok_or_else(|| format!("There is no block {text}"))
    }

    /// A block with all of its properties; those that are not said are the usual ones.
    fn block(&self, text: &str) -> Result<u16> {
        let (name, rest) = text.split_once('[').unwrap_or((text, "]"));
        let mut st = self.block_name(name)?;
        for (k, v) in properties(rest.strip_suffix(']').ok_or("There is a ] missing")?)? {
            st = with_property(st, &k, &v).ok_or_else(|| format!("{name} has no {k}={v}"))?;
        }
        Ok(st)
    }

    // ---------------------------------------------------------------- masks

    /// Things after each other all have to fit; of those with commas between them, one does.
    pub fn mask(&self, text: &str) -> Result<Mask> {
        if text.len() > 8192 {
            return Err("That mask is too long".into());
        }
        self.mask_in(text, 0)
    }

    fn mask_in(&self, text: &str, deep: u32) -> Result<Mask> {
        if deep > 16 {
            return Err("That mask is nested too deep".into());
        }
        let mut all = Mask::All;
        for part in split(text, |c| c == ' ' || c == '&').into_iter().filter(|p| !p.is_empty()) {
            let mut some = Mask::None;
            let mut biome = false;
            for one in split(part, |c| c == ',') {
                // In `$plains,desert` both are biomes.
                biome = one.starts_with('$') || (biome && atomic_world::world_map::biome_by_name(one).is_some());
                if biome && !one.starts_with('$') {
                    some = some.or(self.one_mask(&format!("${one}"), deep)?);
                    continue;
                }
                some = some.or(self.one_mask(one, deep)?);
            }
            all = all.and(some);
        }
        Ok(all)
    }

    fn one_mask(&self, t: &str, deep: u32) -> Result<Mask> {
        let inner = |t: &str| self.mask_in(t, deep + 1);
        let boxed = |t: &str| inner(t).map(Box::new);
        let first = t.chars().next().ok_or("There is something missing in the mask")?;
        let rest = &t[first.len_utf8()..];
        match first {
            '!' => return Ok(inner(rest)?.not()),
            '>' => return Ok(Mask::At([0, -1, 0], boxed(rest)?)),
            '<' => return Ok(Mask::At([0, 1, 0], boxed(rest)?)),
            '%' => {
                return Ok(Mask::Chance(
                    rest.parse::<f64>().map_err(|_| format!("{rest} is no number"))? / 100.0,
                    self.seed ^ 0x51,
                ));
            }
            '=' => {
                return Ok(Mask::Formula(Arc::new(
                    Expression::parse(rest, &["x", "y", "z"])?.seeded(self.seed).timed(&self.clock),
                )));
            }
            '$' => {
                let one =
                    |n: &str| atomic_world::world_map::biome_by_name(n).ok_or_else(|| format!("There is no biome {n}"));
                return Ok(Mask::Biome(rest.split(',').map(one).collect::<Result<_>>()?));
            }
            '(' => return inner(rest.strip_suffix(')').ok_or("There is a ) missing")?),
            '^' => {
                let strict = rest.starts_with('=');
                let p = properties(
                    rest.trim_start_matches('=')
                        .strip_prefix('[')
                        .and_then(|r| r.strip_suffix(']'))
                        .ok_or("Properties go in brackets, as in ^[half=top]")?,
                )?;
                return Ok(Mask::states(|st| p.iter().all(|(k, v)| get_property(st, k).map_or(!strict, |w| w == v))));
            }
            '~' | '|' => {
                // The counts are the brackets with only a number in them at the end.
                let (mut of, mut counts) = (rest, Vec::new());
                while let Some((a, n)) = of
                    .strip_suffix(']')
                    .and_then(|r| r.rsplit_once('['))
                    .and_then(|(a, n)| Some((a, n.parse::<u32>().ok()?)))
                {
                    counts.insert(0, n);
                    of = a;
                }
                let sides = if first == '~' { 0..6 } else { 2..6 };
                return Ok(Mask::Near {
                    of: boxed(of)?,
                    sides,
                    min: counts.first().copied().unwrap_or(1),
                    max: counts.get(1).copied().unwrap_or(6),
                });
            }
            '/' | '\\' => {
                let (_, a) = arguments(rest)?;
                let clean = |s: &str| s.trim_end_matches('d').to_string();
                let a: Vec<String> = a.into_iter().map(clean).collect();
                let a: Vec<&str> = a.iter().map(String::as_str).collect();
                return Ok(Mask::Angle(number(&a, 0, 0.0)?, number(&a, 1, 90.0)?));
            }
            '#' if rest.starts_with('#') => {
                let id = tag(rest.trim_start_matches(['#', '*']))?;
                return Ok(Mask::states(|st| block_has_tag(id, state_to_block_id(st))));
            }
            '#' => return self.named_mask(rest, deep),
            '*' if rest.is_empty() => return Ok(Mask::All),
            _ => {}
        }
        if t.contains('*') {
            // Any name that looks like this.
            let parts: Vec<&str> = t.split('*').collect();
            let fits = |name: &str| {
                let mut rest = match name.strip_prefix(parts[0]) {
                    Some(r) => r,
                    None => return false,
                };
                let last = parts[parts.len() - 1];
                for p in &parts[1..parts.len() - 1] {
                    match rest.find(p) {
                        Some(i) => rest = &rest[i + p.len()..],
                        None => return false,
                    }
                }
                rest.ends_with(last)
            };
            return Ok(Mask::states(|st| fits(atomic_data::block_def_for_state(st).name)));
        }
        let (name, rest) = t.split_once('[').unwrap_or((t, "]"));
        if name.contains(':') && !name.starts_with("minecraft:") {
            // An old number with data is this very state.
            let st = self.block(t)?;
            return Ok(Mask::states(|s| s == st));
        }
        let id = state_to_block_id(self.block_name(name)?);
        let p = properties(rest.strip_suffix(']').ok_or("There is a ] missing")?)?;
        for (k, v) in &p {
            if with_property(self.block_name(name)?, k, v).is_none() {
                return Err(format!("{name} has no {k}={v}"));
            }
        }
        let air = id == state_to_block_id(blocks::AIR);
        Ok(Mask::states(|st| {
            if air {
                blocks::is_air(st)
            } else {
                state_to_block_id(st) == id && p.iter().all(|(k, v)| get_property(st, k) == Some(v))
            }
        }))
    }

    fn named_mask(&self, t: &str, deep: u32) -> Result<Mask> {
        let (name, a) = arguments(t)?;
        let inner = |i: usize| -> Result<Mask> { a.get(i).map_or(Ok(Mask::All), |t| self.mask_in(t, deep + 1)) };
        let light = |kind| -> Result<Mask> { Ok(Mask::Light(kind, whole(&a, 0, 1)? as u8, whole(&a, 1, 15)? as u8)) };
        let noise = |kind| -> Result<Mask> {
            Ok(Mask::Noise {
                kind,
                scale: number(&a, 0, 10.0)?.max(0.01),
                min: number(&a, 1, 0.0)? / 100.0,
                max: number(&a, 2, 50.0)? / 100.0,
                seed: self.seed ^ 0x77,
            })
        };
        let region = || self.region.clone().map(Mask::Region).ok_or_else(|| "There is no region".to_string());
        Ok(match name.to_ascii_lowercase().as_str() {
            "existing" => Mask::states(|st| !blocks::is_air(st)),
            "air" => Mask::states(blocks::is_air),
            "solid" => Mask::states(atomic_data::state_bits::blocks_motion),
            "fullcube" | "full" => Mask::states(state_props::full_block),
            "liquid" => Mask::states(|st| blocks::is_water(st) || blocks::is_lava(st)),
            "hasentity" | "tile" | "nbt" => Mask::states(state_props::has_block_entity),
            "region" | "sel" | "selection" | "dregion" | "dsel" | "dselection" => region()?,
            "true" | "everything" => Mask::All,
            "false" | "nothing" => Mask::None,
            "surface" => Mask::states(|st| !blocks::is_air(st)).and(Mask::Near {
                of: Box::new(Mask::states(|st| !atomic_data::state_bits::blocks_motion(st))),
                sides: 0..6,
                min: 1,
                max: 6,
            }),
            "wall" => Mask::states(|st| !blocks::is_air(st)).and(Mask::Near {
                of: Box::new(Mask::states(|st| !atomic_data::state_bits::blocks_motion(st))),
                sides: 2..6,
                min: 1,
                max: 6,
            }),
            "ground" => Mask::states(atomic_data::state_bits::blocks_motion)
                .and(Mask::At([0, 1, 0], Box::new(Mask::states(|st| !atomic_data::state_bits::blocks_motion(st))))),
            "light" | "brightness" => light(Light::Any)?,
            "skylight" => light(Light::Sky)?,
            "blocklight" => light(Light::Block)?,
            "nolight" => Mask::Light(Light::Any, 0, 0),
            "opacity" => light(Light::Opacity)?,
            "emittedlight" => light(Light::Emitted)?,
            "angle" => {
                let a: Vec<&str> = a.iter().map(|t| t.trim_end_matches('d')).collect();
                Mask::Angle(number(&a, 0, 0.0)?, number(&a, 1, 90.0)?)
            }
            "offset" => Mask::At([whole(&a, 0, 0)?, whole(&a, 1, 0)?, whole(&a, 2, 0)?], Box::new(inner(3)?)),
            "adjacent" => Mask::Near {
                of: Box::new(inner(0)?),
                sides: 0..6,
                min: whole(&a, 1, 1)? as u32,
                max: whole(&a, 2, 6)? as u32,
            },
            "simplex" => noise(Kind::Simplex)?,
            "perlin" => noise(Kind::Perlin)?,
            "voronoi" => noise(Kind::Voronoi)?,
            "ridgedmulti" | "rmf" => noise(Kind::Ridged)?,
            "not" | "negate" => inner(0)?.not(),
            "random" => Mask::Chance(number(&a, 0, 50.0)? / 100.0, self.seed ^ 0x51),
            "biome" => self.one_mask(&format!("${}", a.first().unwrap_or(&"")), deep)?,
            "y" | "yrange" => {
                let (low, high) = (whole(&a, 0, i32::MIN)?, whole(&a, 1, i32::MAX)?);
                Mask::Region(Arc::new(Shape::cuboid([i32::MIN, low, i32::MIN], [i32::MAX, high, i32::MAX])))
            }
            // `[x][y][z][min][max]`; the plugin fills in where somebody clicked.
            "radius" => Mask::Distance {
                from: [whole(&a, 0, 0)?, whole(&a, 1, 0)?, whole(&a, 2, 0)?],
                min: number(&a, 3, 0.0)?,
                max: number(&a, 4, 1e9)?,
            },
            axis @ ("xaxis" | "yaxis" | "zaxis" | "axis" | "plane") => {
                let on = match axis {
                    "xaxis" | "plane" => [true, false, false],
                    "yaxis" => [false, true, false],
                    "zaxis" => [false, false, true],
                    _ => [true, false, true],
                };
                Mask::Same(on, [whole(&a, 0, 0)?, whole(&a, 1, 0)?, whole(&a, 2, 0)?])
            }
            _ => return Err(format!("There is no mask #{name}")),
        })
    }

    // ---------------------------------------------------------------- patterns

    /// Things with commas between them are picked at random, `70%stone` more often than others.
    pub fn pattern(&self, text: &str) -> Result<Pattern> {
        if text.len() > 8192 {
            return Err("That pattern is too long".into());
        }
        self.pattern_in(text, 0)
    }

    fn shares(&self, text: &str, deep: u32) -> Result<Vec<(f64, Pattern)>> {
        let mut out = Vec::new();
        for part in split(text, |c| c == ',') {
            let digits = part.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(0);
            let (share, rest) = match part[digits..].strip_prefix('%') {
                Some(rest) if digits > 0 => {
                    (part[..digits].parse::<f64>().map_err(|_| format!("{} is no number", &part[..digits]))?, rest)
                }
                _ => (1.0, part),
            };
            out.push((share, self.one_pattern(rest.trim(), deep)?));
        }
        Ok(out)
    }

    fn pattern_in(&self, text: &str, deep: u32) -> Result<Pattern> {
        if deep > 16 {
            return Err("That pattern is nested too deep".into());
        }
        let mut l = self.shares(text.trim(), deep)?;
        if l.len() == 1 { Ok(l.remove(0).1) } else { Ok(Pattern::Random(Arc::new(Random::new(l)?))) }
    }

    fn any_of(states: Vec<u16>) -> Result<Pattern> {
        Ok(Pattern::Random(Arc::new(Random::new(states.into_iter().map(|s| (1.0, Pattern::One(s))).collect())?)))
    }

    fn one_pattern(&self, t: &str, deep: u32) -> Result<Pattern> {
        let first = t.chars().next().ok_or("There is something missing in the pattern")?;
        let rest = &t[first.len_utf8()..];
        match first {
            '#' if rest.starts_with('#') => {
                let every = rest.starts_with("#*");
                let id = tag(rest.trim_start_matches(['#', '*']))?;
                let all = (0..atomic_data::state_count() as u16).filter(|s| block_has_tag(id, state_to_block_id(*s)));
                return Self::any_of(
                    all.filter(|s| {
                        every
                            || atomic_data::default_state_by_name(atomic_data::block_def_for_state(*s).name) == Some(*s)
                    })
                    .collect(),
                );
            }
            '#' => return self.named_pattern(rest, deep),
            '*' => {
                let id = state_to_block_id(self.block_name(rest)?);
                return Self::any_of(
                    (0..atomic_data::state_count() as u16).filter(|s| state_to_block_id(*s) == id).collect(),
                );
            }
            '=' => {
                return Ok(Pattern::Formula(Arc::new(
                    Expression::parse(rest, &["x", "y", "z"])?.seeded(self.seed).timed(&self.clock),
                )));
            }
            '(' => return self.pattern_in(rest.strip_suffix(')').ok_or("There is a ) missing")?, deep + 1),
            '^' => {
                if let Some(p) = rest.strip_prefix('[') {
                    return Ok(Pattern::Properties(
                        properties(p.strip_suffix(']').ok_or("There is a ] missing")?)?.into(),
                    ));
                }
                return Ok(Pattern::Type(self.block(rest)?));
            }
            _ => {}
        }
        if let Some(i) = split_nbt(t) {
            let st = self.block(&t[..i])?;
            return Ok(Pattern::With(st, t[i..].into()));
        }
        if let Some((block, lines)) = t.split_once('|') {
            let st = self.block(block)?;
            let name = atomic_data::block_def_for_state(st).name;
            let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
            if name.ends_with("_sign") {
                let mut l: Vec<String> = lines.split('|').map(|s| quote(&s.replace('_', " "))).collect();
                l.resize(4, "\"\"".into());
                return Ok(Pattern::With(st, format!("{{front_text:{{messages:[{}]}}}}", l.join(",")).into()));
            }
            if name.ends_with("_head") || name.ends_with("_skull") {
                return Ok(Pattern::With(st, format!("{{profile:{{name:{}}}}}", quote(lines)).into()));
            }
            if name == "spawner" {
                return Ok(Pattern::With(
                    st,
                    format!(
                        "{{SpawnData:{{entity:{{id:{}}}}}}}",
                        quote(&format!("minecraft:{}", lines.trim_start_matches("minecraft:")))
                    )
                    .into(),
                ));
            }
            return Err(format!("{name} has nothing to write on"));
        }
        Ok(Pattern::One(self.block(t)?))
    }

    fn named_pattern(&self, t: &str, deep: u32) -> Result<Pattern> {
        let (name, a) = arguments(t)?;
        let inner = |i: usize| -> Result<Pattern> {
            self.pattern_in(a.get(i).ok_or_else(|| format!("#{name} needs more in brackets"))?, deep + 1)
        };
        let boxed = |i: usize| inner(i).map(Box::new);
        let noise = |kind| -> Result<Pattern> {
            let l = self.shares(a.get(1).ok_or("Noise needs a scale and a pattern")?, deep + 1)?;
            Ok(Pattern::Noise {
                of: Arc::new(Random::new(l)?),
                kind,
                scale: number(&a, 0, 10.0)?.max(0.01),
                seed: self.seed,
            })
        };
        let row = |axes| -> Result<Pattern> {
            let l = a.first().ok_or("#linear needs blocks in brackets")?;
            let of: Vec<Pattern> = self.shares(l, deep + 1)?.into_iter().map(|p| p.1).collect();
            Ok(Pattern::Row { of: of.into(), axes, scale: whole(&a, 1, 1)?.max(1) })
        };
        let by = || -> Result<[i32; 3]> {
            Ok([whole(&a, 0, 0)?.clamp(-64, 64), whole(&a, 1, 0)?.clamp(-64, 64), whole(&a, 2, 0)?.clamp(-64, 64)])
        };
        let share = |i, d: f64| number(&a, i, d).map(|v| (v / 100.0) as f32);
        Ok(match name.to_ascii_lowercase().as_str() {
            "clipboard" | "copy" | "fullcopy" => {
                let c = self.clipboard.clone().ok_or("There is nothing in the clipboard")?;
                let at = match a.first().map(|t| t.trim_start_matches('@')) {
                    Some(t) if !t.is_empty() => {
                        let l: Vec<&str> = t.split(',').collect();
                        [whole(&l, 0, 0)?, whole(&l, 1, 0)?, whole(&l, 2, 0)?]
                    }
                    _ => [0; 3],
                };
                Pattern::Clipboard(c, at)
            }
            "existing" => Pattern::Existing,
            "simplex" => noise(Kind::Simplex)?,
            "perlin" => noise(Kind::Perlin)?,
            "voronoi" => noise(Kind::Voronoi)?,
            "ridgedmulti" | "rmf" => noise(Kind::Ridged)?,
            "linear" | "l" | "linear3d" | "l3d" => row([true; 3])?,
            "linear2d" | "l2d" => row([true, false, true])?,
            "linearx" => row([true, false, false])?,
            "lineary" => row([false, true, false])?,
            "linearz" => row([false, false, true])?,
            "offset" => Pattern::Shifted { by: by()?, random: false, solid: false, of: boxed(3)? },
            "spread" | "randomoffset" => Pattern::Shifted { by: by()?, random: true, solid: false, of: boxed(3)? },
            "solidspread" => Pattern::Shifted { by: by()?, random: true, solid: true, of: boxed(3)? },
            "surfacespread" => {
                Pattern::Shifted { by: [whole(&a, 0, 1)?.clamp(0, 64); 3], random: true, solid: true, of: boxed(1)? }
            }
            "mask" => Pattern::Masked(
                self.mask_in(a.first().ok_or("#mask needs a mask")?, deep + 1)?,
                boxed(1)?,
                if a.len() > 2 { boxed(2)? } else { Box::new(Pattern::Existing) },
            ),
            "nox" | "!x" => Pattern::Flat([true, false, false], boxed(0)?),
            "noy" | "!y" => Pattern::Flat([false, true, false], boxed(0)?),
            "noz" | "!z" => Pattern::Flat([false, false, true], boxed(0)?),
            "=" | "expression" => self.one_pattern(&format!("={}", a.first().unwrap_or(&"0")), deep)?,
            "color" => Pattern::One(crate::pattern::nearest([
                number(&a, 0, 0.0)? as f32,
                number(&a, 1, 0.0)? as f32,
                number(&a, 2, 0.0)? as f32,
            ])),
            "averagecolor" => Pattern::Tint(
                [number(&a, 0, 0.0)? as f32, number(&a, 1, 0.0)? as f32, number(&a, 2, 0.0)? as f32],
                Tone::Mix(0.5),
            ),
            "lighten" => Pattern::Tint([0.0; 3], Tone::Lighter(share(0, 20.0)?)),
            "darken" => Pattern::Tint([0.0; 3], Tone::Lighter(-share(0, 20.0)?)),
            "desaturate" => Pattern::Tint([0.0; 3], Tone::Gray(share(0, 50.0)?)),
            "saturate" => Pattern::Tint([0.0; 3], Tone::Gray(-share(0, 50.0)?)),
            _ => return Err(format!("There is no pattern #{name}")),
        })
    }
}

/// Where the data of a block begins, as in `chest[facing=north]{Items:[]}`.
fn split_nbt(t: &str) -> Option<usize> {
    let after =
        t.find('[').and_then(|i| if t.find('{').is_some_and(|j| j < i) { None } else { t.find(']') }).unwrap_or(0);
    (t.ends_with('}')).then(|| t[after..].find('{').map(|i| i + after))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::noise::Rng;

    #[test]
    fn finds_formulas() {
        for t in ["=x", " =x", "\n=x", "50%=x,stone", "stone,=x", "#mask[=x][stone][dirt]", "#expression[x]", "!=x"] {
            assert!(may_calculate(t), "{t:?}");
        }
        for t in ["stone", "oak_log[axis=x]", "^[waterlogged=true]", "50%stone,##logs"] {
            assert!(!may_calculate(t), "{t:?}");
        }
    }

    #[test]
    fn masks_and_patterns() {
        let old = |_: u16, _: u8| 1;
        let ok = |p: &str| check(Some(p), None, old).unwrap_or_else(|e| panic!("{p}: {e}"));
        let fits = |m: &str| check(None, Some(m), old).unwrap_or_else(|e| panic!("{m}: {e}"));
        [
            "stone",
            "minecraft:oak_log[axis=x]",
            "50%stone,50%dirt",
            "1:2",
            "*oak_stairs",
            "##logs",
            "##*slabs",
            "#clipboard",
            "#copy[@1,2,3]",
            "^birch_stairs",
            "^[waterlogged=true]",
            "#simplex[5][10%stone,dirt]",
            "#l[stone,dirt,#existing]",
            "#offset[1][0][-1][#clipboard]",
            "#mask[>air][stone][dirt]",
            "chest[facing=north]{Items:[{Slot:0b,id:\"minecraft:stone\",count:1}]}",
            "oak_sign|Hello_there|you",
            "=x%2",
            "#lighten[30]",
            "#!y[5%stone,dirt]",
            "(stone,dirt)",
        ]
        .iter()
        .for_each(|t| ok(t));
        [
            "stone",
            "stone,dirt",
            "oak_stairs[half=top]",
            "!air",
            ">grass_block",
            "<#solid",
            "##logs !oak_log",
            "%50",
            "=y>60",
            "$plains,desert",
            "^[waterlogged=true]",
            "~water",
            "~stone[2][4]",
            "|air",
            "/[30][60]",
            "/[30d][60d]",
            "#simplex[10][0][50]",
            "#region",
            "#offset[0][5][0][air]",
            "*_wool",
            "#light[0][7]",
            "#surface",
            "35:14",
            "#not[air]",
        ]
        .iter()
        .for_each(|t| fits(t));
        for bad in ["", "stoone", "50%", "stone,", "#nope", "oak_log[axis=q]", "oak_log[axis=x", "##nope"] {
            assert!(check(Some(bad), None, old).is_err(), "{bad}");
            assert!(bad.is_empty() || check(None, Some(bad), old).is_err() || bad == "50%", "{bad}");
        }
        let p = Parser::default();
        let Pattern::Random(r) = p.pattern("75%stone,25%dirt").unwrap() else { panic!() };
        let mut rng = Rng::new(5);
        let n = (0..100_000).filter(|_| r.pick(rng.next() as u32) == 0).count();
        assert!((74_000..76_000).contains(&n), "{n}");
        let Mask::States(s) = p.mask("oak_stairs[half=top],##logs !birch_log").unwrap() else { panic!() };
        let st = |t: &str| p.block(t).unwrap();
        assert!(
            s.has(st("oak_stairs[half=top,facing=west]"))
                && !s.has(st("oak_stairs[half=bottom]"))
                && s.has(st("oak_log"))
                && !s.has(st("birch_log"))
        );
    }
}
