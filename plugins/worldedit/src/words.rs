//! What people type after a command.

use atomic_sdk::prelude::*;
use atomic_sdk::{Registry, fail};
use std::cell::OnceCell;
use std::str::FromStr;

/// What can stand in one place, for suggestions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Word {
    Pattern,
    Mask,
    Number,
    Direction,
    Biome,
    Feature,
    Entity,
    Player,
    One(&'static [&'static str]),
    Any,
}

pub const DIRECTIONS: &[&str] =
    &["me", "north", "south", "east", "west", "up", "down", "back", "left", "right", "ne", "nw", "se", "sw"];
const PATTERNS: &[&str] = &[
    "hand",
    "pos1",
    "##",
    "#clipboard",
    "#copy",
    "#existing",
    "#offset[",
    "#spread[",
    "#solidspread[",
    "#linear[",
    "#mask[",
    "#simplex[",
    "#perlin[",
    "#voronoi[",
    "#rmf[",
    "#nox[",
    "#noy[",
    "#noz[",
    "#color[",
    "#averagecolor[",
    "#lighten[",
    "#darken[",
    "#saturate[",
    "#desaturate[",
];
const MASKS: &[&str] = &[
    "##",
    "#existing",
    "#air",
    "#solid",
    "#fullcube",
    "#liquid",
    "#hasentity",
    "#surface",
    "#wall",
    "#ground",
    "#nolight",
    "#region",
    "#offset[",
    "#adjacent[",
    "#random[",
    "#biome[",
    "#radius[",
    "#light[",
    "#simplex[",
    "#not[",
];

thread_local! {
    static NAMES: [OnceCell<Vec<String>>; 4] = const { [const { OnceCell::new() }; 4] };
}

/// Names that go on from `typed`, with `before` in front of each.
fn named(of: Registry, before: &str, typed: &str) -> Vec<String> {
    let place = match of {
        Registry::Block => 0,
        Registry::Biome => 1,
        Registry::Entity => 2,
        _ => 3,
    };
    NAMES.with(|n| {
        let all = n[place].get_or_init(|| server::names(of));
        let starts = all.iter().filter(|n| n.starts_with(typed));
        let has = all.iter().filter(|n| !n.starts_with(typed) && n.contains(typed));
        starts.chain(has).take(60).map(|n| format!("{before}{n}")).collect()
    })
}

impl Word {
    fn suggest(self, typed: &str) -> Vec<String> {
        let words = |all: &[&str]| all.iter().map(|w| w.to_string()).collect();
        // Only the last block of several is completed.
        let last = |ends: &[char]| typed.rfind(ends).map_or(0, |i| i + 1);
        let mixed = |ends: &[char], special: &[&str]| {
            let (before, typed) = typed.split_at(last(ends));
            let mut all: Vec<String> =
                special.iter().filter(|s| s.starts_with(typed)).map(|s| format!("{before}{s}")).collect();
            all.extend(named(Registry::Block, before, typed));
            all
        };
        match self {
            Self::Pattern => mixed(&[',', '%', '[', '('], PATTERNS),
            Self::Mask => mixed(&[',', '!', '<', '>', '~', '|', '['], MASKS),
            Self::Number => words(&["1", "5", "10"]),
            Self::Direction => words(DIRECTIONS),
            Self::Biome => named(Registry::Biome, "", typed),
            Self::Feature => named(Registry::Feature, "", typed),
            Self::Entity => named(Registry::Entity, "", typed),
            Self::Player => server::players().into_iter().map(|p| p.name).collect(),
            Self::One(all) => words(all),
            Self::Any => Vec::new(),
        }
    }
}

/// Suggestions for the word after `before`. `flags` are letters, those with something behind them end in `:`.
pub fn suggest(words: &[Word], flags: &str, before: &[&str], typed: &str) -> Vec<String> {
    let known = |c: char| flags.contains(c);
    let takes = |w: &&str| w.len() == 2 && w.starts_with('-') && flags.contains(&format!("{}:", &w[1..]));
    if before.last().is_some_and(takes) {
        return Word::Mask.suggest(typed);
    }
    if typed.starts_with('-') && !flags.is_empty() {
        return flags.chars().filter(|c| *c != ':').map(|c| format!("-{c}")).collect();
    }
    let mut place = 0;
    let mut skip = false;
    for w in before {
        let flag = w.len() > 1 && w.starts_with('-') && w[1..].chars().all(known);
        place += usize::from(!skip && !flag);
        skip = takes(w);
    }
    words.get(place).map_or_else(Vec::new, |w| w.suggest(typed))
}

/// The words of a line, apart from flags such as `-a` and `-m <mask>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Args {
    pub words: Vec<String>,
    flags: Vec<(char, String)>,
}

/// Spaces within quotes and brackets do not count.
fn split(line: &str) -> Vec<String> {
    let (mut out, mut word, mut deep, mut quoted) = (Vec::new(), String::new(), 0i32, false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            '[' | '{' | '(' if !quoted => deep += 1,
            ']' | '}' | ')' if !quoted => deep -= 1,
            _ => {}
        }
        if c.is_whitespace() && !quoted && deep <= 0 {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
        } else {
            word.push(c);
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    for w in &mut out {
        if let Some(inner) = w.strip_prefix('"').and_then(|w| w.strip_suffix('"')) {
            *w = inner.to_string();
        }
    }
    out
}

impl Args {
    pub fn read(line: &str, flags: &str) -> Result<Self> {
        let mut out = Self::default();
        let mut words = split(line).into_iter();
        while let Some(w) = words.next() {
            let letters =
                w.strip_prefix('-').filter(|l| !l.is_empty() && l.chars().all(|c| c != ':' && flags.contains(c)));
            let Some(letters) = letters else {
                out.words.push(w);
                continue;
            };
            for c in letters.chars() {
                let value = if flags.contains(&format!("{c}:")) {
                    match words.next() {
                        Some(v) => v,
                        None => return fail(format!("There is something missing after -{c}")),
                    }
                } else {
                    String::new()
                };
                out.flags.push((c, value));
            }
        }
        Ok(out)
    }

    pub fn has(&self, flag: char) -> bool {
        self.flags.iter().any(|f| f.0 == flag)
    }

    pub fn value(&self, flag: char) -> Option<String> {
        self.flags.iter().find(|f| f.0 == flag).map(|f| f.1.clone())
    }

    pub fn get(&self, i: usize) -> Option<&str> {
        self.words.get(i).map(String::as_str)
    }

    pub fn need(&self, i: usize, what: &str) -> Result<&str> {
        self.get(i).map_or_else(|| fail(format!("There is the {what} missing")), Ok)
    }

    /// Everything from a word on.
    pub fn rest(&self, i: usize) -> String {
        self.words.get(i..).unwrap_or_default().join(" ")
    }

    pub fn number<T: FromStr>(&self, i: usize, default: T) -> Result<T> {
        self.get(i).map_or(Ok(default), number)
    }

    /// Take the first word out if it is a number.
    pub fn leading<T: FromStr>(&mut self, default: T) -> T {
        match self.words.first().map(|w| w.parse()) {
            Some(Ok(n)) => {
                self.words.remove(0);
                n
            }
            _ => default,
        }
    }
}

pub fn number<T: FromStr>(text: &str) -> Result<T> {
    text.parse().or_else(|_| fail(format!("{text} is no number that fits here")))
}

/// `5` or `5,3,5`.
pub fn radii<const N: usize>(text: &str) -> Result<[f64; N]> {
    let all: Vec<f64> = text.split(',').map(number).collect::<Result<_>>()?;
    let out = match all.len() {
        1 => [all[0]; N],
        n if n == N => std::array::from_fn(|i| all[i]),
        // Around and up.
        2 if N == 3 => std::array::from_fn(|i| all[i % 2]),
        _ => return fail(format!("{text} is no radius")),
    };
    if out.iter().all(|r| r.is_finite() && *r >= 0.0) { Ok(out) } else { fail(format!("{text} is no radius")) }
}

/// One step in a direction, for somebody who looks that way.
pub fn direction(text: &str, yaw: f32, pitch: f32, diagonal: bool) -> Result<[i32; 3]> {
    // From south over west, north and east.
    const AROUND: [[i32; 3]; 8] =
        [[0, 0, 1], [-1, 0, 1], [-1, 0, 0], [-1, 0, -1], [0, 0, -1], [1, 0, -1], [1, 0, 0], [1, 0, 1]];
    let eighth = (yaw.rem_euclid(360.0) / 45.0).round() as usize % 8;
    let quarter = (yaw.rem_euclid(360.0) / 90.0).round() as usize % 4 * 2;
    let ahead = if diagonal { eighth } else { quarter };
    Ok(match text.to_lowercase().as_str() {
        "me" | "m" | "forward" | "f" if pitch > 67.5 => [0, -1, 0],
        "me" | "m" | "forward" | "f" if pitch < -67.5 => [0, 1, 0],
        "me" | "m" | "forward" | "f" => AROUND[ahead],
        "back" | "b" => AROUND[(ahead + 4) % 8],
        "left" | "l" => AROUND[(ahead + 6) % 8],
        "right" | "r" => AROUND[(ahead + 2) % 8],
        "north" | "n" => [0, 0, -1],
        "south" | "s" => [0, 0, 1],
        "east" | "e" => [1, 0, 0],
        "west" | "w" => [-1, 0, 0],
        "up" | "u" => [0, 1, 0],
        "down" | "d" => [0, -1, 0],
        "ne" | "northeast" => [1, 0, -1],
        "nw" | "northwest" => [-1, 0, -1],
        "se" | "southeast" => [1, 0, 1],
        "sw" | "southwest" => [-1, 0, 1],
        other => {
            let steps: Vec<i32> = other.split(',').filter_map(|v| v.parse().ok()).collect();
            match steps[..] {
                [x, y, z] if other.split(',').count() == 3 => [x, y, z],
                _ => return fail(format!("{text} is no direction")),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_may_stand_anywhere() {
        let a = Args::read("-am \"stone dirt\" chest{Items: [{id: \"a b\"}]} -5 north", "aem:").unwrap();
        assert_eq!(a.words, ["chest{Items: [{id: \"a b\"}]}", "-5", "north"]);
        assert!(a.has('a') && !a.has('e') && a.value('m').as_deref() == Some("stone dirt"));
        assert!(Args::read("x -m", "m:").is_err());
    }

    #[test]
    fn directions_follow_the_eyes() {
        let d = |t, yaw, pitch| direction(t, yaw, pitch, false).unwrap();
        assert_eq!(d("me", 0.0, 0.0), [0, 0, 1]);
        assert_eq!(d("me", -90.0, 10.0), [1, 0, 0]);
        assert_eq!(d("me", 10.0, 80.0), [0, -1, 0]);
        assert_eq!(d("left", 0.0, 80.0), [1, 0, 0]);
        assert_eq!(d("back", 180.0, 0.0), [0, 0, 1]);
        assert_eq!(d("1,-2,3", 0.0, 0.0), [1, -2, 3]);
        assert_eq!(direction("me", 45.0, 0.0, true).unwrap(), [-1, 0, 1]);
        assert!(direction("there", 0.0, 0.0, false).is_err());
    }
}
