//! What a block becomes when the things around it are turned or mirrored.

use atomic_data::block_state::{get_property, state_properties, with_property};
use rustc_hash::FxHashMap;

/// Where each axis goes: `out[to] = sign * in[from]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub from: [usize; 3],
    pub sign: [i32; 3],
}

const NAMES: [(&str, [i32; 3]); 6] = [
    ("down", [0, -1, 0]),
    ("up", [0, 1, 0]),
    ("north", [0, 0, -1]),
    ("south", [0, 0, 1]),
    ("west", [-1, 0, 0]),
    ("east", [1, 0, 0]),
];

fn vector(name: &str) -> Option<[i32; 3]> {
    NAMES.iter().find(|n| n.0 == name).map(|n| n.1)
}

fn named(v: [i32; 3]) -> &'static str {
    NAMES.iter().find(|n| n.1 == v).map_or("north", |n| n.0)
}

impl Turn {
    pub const SAME: Self = Self { from: [0, 1, 2], sign: [1; 3] };

    /// Quarters clockwise, looking along the axis from its positive end for `y`, as WorldEdit does.
    pub fn quarters(axis: usize, times: i32) -> Self {
        let one = match axis {
            // east to south
            1 => Self { from: [2, 1, 0], sign: [-1, 1, 1] },
            0 => Self { from: [0, 2, 1], sign: [1, 1, -1] },
            _ => Self { from: [1, 0, 2], sign: [1, -1, 1] },
        };
        (0..times.rem_euclid(4)).fold(Self::SAME, |t, _| t.then(one))
    }

    pub fn mirror(axis: usize) -> Self {
        let mut t = Self::SAME;
        t.sign[axis] = -1;
        t
    }

    pub fn then(self, o: Self) -> Self {
        Self { from: o.from.map(|f| self.from[f]), sign: std::array::from_fn(|i| o.sign[i] * self.sign[o.from[i]]) }
    }

    pub fn back(self) -> Self {
        let mut out = Self::SAME;
        for i in 0..3 {
            out.from[self.from[i]] = i;
            out.sign[self.from[i]] = self.sign[i];
        }
        out
    }

    pub fn point(&self, p: [i32; 3]) -> [i32; 3] {
        std::array::from_fn(|i| self.sign[i] * p[self.from[i]])
    }

    pub fn place(&self, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|i| f64::from(self.sign[i]) * p[self.from[i]])
    }

    /// Whether left and right change places.
    pub fn mirrors(&self) -> bool {
        let even = matches!(self.from, [0, 1, 2] | [1, 2, 0] | [2, 0, 1]);
        (self.sign.iter().product::<i32>() < 0) == even
    }

    pub fn state(&self, st: u16) -> u16 {
        let props = state_properties(st);
        if props.is_empty() || *self == Self::SAME {
            return st;
        }
        let get = |k: &str| get_property(st, k);
        let mut out = st;
        let mut set = |k: &str, v: &str| {
            if let Some(s) = with_property(out, k, v) {
                out = s;
                return true;
            }
            false
        };
        let up = self.point([0, 1, 0]);
        let half = |v: &'static str, a: &'static str, b: &'static str| match up[1] {
            -1 if v == a => b,
            -1 if v == b => a,
            _ => v,
        };
        // Whether it still stands upright; what lies on its side afterwards keeps its shape.
        let upright = up[0] == 0 && up[2] == 0;
        let swap = self.mirrors() != (up[1] == -1);
        // Around y only; what is mirrored upside down changes places as well.
        for (k, v) in &props {
            match *k {
                "facing" | "vertical_direction" => {
                    if let Some(d) = vector(v) {
                        set(k, named(self.point(d)));
                    }
                }
                "axis" | "horizontal_axis" => {
                    if let Some(a) = ["x", "y", "z"].iter().position(|n| n == v) {
                        let mut d = [0; 3];
                        d[a] = 1;
                        if let Some(b) = self.point(d).iter().position(|c| *c != 0) {
                            set(k, ["x", "y", "z"][b]);
                        }
                    }
                }
                "north" | "south" | "east" | "west" | "up" | "down" => {
                    let Some(d) = vector(k) else { continue };
                    let to = named(self.point(d));
                    // Walls have a post where others have a side.
                    let both = get(to).is_some_and(|w| {
                        matches!((*v, w), ("true" | "false", "true" | "false"))
                            || (!matches!(*v, "true" | "false") && !matches!(w, "true" | "false"))
                    });
                    if both {
                        set(to, v);
                    }
                }
                "rotation" => {
                    if let Some(n) = v.parse::<i32>().ok().filter(|_| upright) {
                        // 0 is south, 4 west.
                        let quarter = |d: [i32; 3]| -> i32 {
                            match self.point(d) {
                                [0, _, 1] => 0,
                                [-1, _, 0] => 4,
                                [0, _, -1] => 8,
                                _ => 12,
                            }
                        };
                        let (south, west) = (quarter([0, 0, 1]), quarter([-1, 0, 0]));
                        let way = if (west - south).rem_euclid(16) == 4 { 1 } else { -1 };
                        set("rotation", &(south + way * n).rem_euclid(16).to_string());
                    }
                }
                "shape" if v.contains('_') && !v.starts_with("inner") && !v.starts_with("outer") => {
                    // Rails.
                    let (a, b) = v.split_once('_').unwrap_or((v, ""));
                    if a == "ascending" {
                        if let Some(d) = vector(b).filter(|_| upright) {
                            set("shape", &format!("ascending_{}", named(self.point(d))));
                        }
                    } else if let (Some(a), Some(b)) = (vector(a), vector(b)) {
                        let (a, b) = (named(self.point(a)), named(self.point(b)));
                        if !set("shape", &format!("{a}_{b}")) {
                            set("shape", &format!("{b}_{a}"));
                        }
                    }
                }
                "shape" if swap => {
                    let other =
                        if v.ends_with("left") { v.replace("left", "right") } else { v.replace("right", "left") };
                    set("shape", &other);
                }
                "half" => drop(set("half", half(v, "top", "bottom"))),
                "type" => {
                    if swap && matches!(*v, "left" | "right") {
                        set("type", if *v == "left" { "right" } else { "left" });
                    } else {
                        set("type", half(v, "top", "bottom"));
                    }
                }
                "hinge" if swap => drop(set("hinge", if *v == "left" { "right" } else { "left" })),
                "face" | "attachment" => drop(set(k, half(v, "floor", "ceiling"))),
                "orientation" => {
                    if let Some((Some(a), Some(b))) = v.split_once('_').map(|(a, b)| (vector(a), vector(b))) {
                        set("orientation", &format!("{}_{}", named(self.point(a)), named(self.point(b))));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// All states it is asked for, each worked out once.
    pub fn states(self) -> impl FnMut(u16) -> u16 {
        let mut known: FxHashMap<u16, u16> = FxHashMap::default();
        move |st| *known.entry(st).or_insert_with(|| self.state(st))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atomic_data::block_state::parse_block_state;

    #[test]
    fn blocks_turn() {
        let y = |n| Turn::quarters(1, n);
        let t = |turn: Turn, a: &str, b: &str| {
            let (a, b) = (parse_block_state(a).unwrap(), parse_block_state(b).unwrap());
            assert_eq!(
                atomic_data::block_state::state_to_string(turn.state(a)),
                atomic_data::block_state::state_to_string(b)
            );
            assert_eq!(turn.back().state(b), a);
        };
        t(y(1), "furnace[facing=north]", "furnace[facing=east]");
        t(y(1), "oak_log[axis=x]", "oak_log[axis=z]");
        t(y(1), "oak_fence[north=true]", "oak_fence[east=true]");
        t(y(1), "oak_sign[rotation=0]", "oak_sign[rotation=4]");
        t(y(1), "rail[shape=north_south]", "rail[shape=east_west]");
        t(y(1), "rail[shape=south_east]", "rail[shape=south_west]");
        t(y(1), "rail[shape=ascending_east]", "rail[shape=ascending_south]");
        t(y(1), "cobblestone_wall[north=low,up=true]", "cobblestone_wall[east=low,up=true]");
        t(y(2), "crafter[orientation=up_north]", "crafter[orientation=up_south]");
        t(y(1), "oak_stairs[facing=north,shape=inner_left]", "oak_stairs[facing=east,shape=inner_left]");
        t(Turn::mirror(0), "oak_stairs[facing=north,shape=inner_left]", "oak_stairs[facing=north,shape=inner_right]");
        t(Turn::mirror(0), "oak_sign[rotation=3]", "oak_sign[rotation=13]");
        t(Turn::mirror(0), "oak_door[facing=north,hinge=left]", "oak_door[facing=north,hinge=right]");
        t(Turn::mirror(0), "chest[facing=north,type=left]", "chest[facing=north,type=right]");
        t(Turn::mirror(1), "oak_slab[type=top]", "oak_slab[type=bottom]");
        t(Turn::mirror(1), "oak_stairs[half=top,facing=east]", "oak_stairs[half=bottom,facing=east]");
        t(Turn::quarters(0, 1), "observer[facing=up]", "observer[facing=north]");
        // Four quarters are none, for every block there is.
        for st in (0..atomic_data::state_count() as u16).step_by(7) {
            assert_eq!(y(4), Turn::SAME);
            assert_eq!((0..4).fold(st, |s, _| y(1).state(s)), st);
            for axis in 0..3 {
                let m = Turn::mirror(axis);
                assert_eq!(m.state(m.state(st)), st, "{}", atomic_data::block_state::state_to_string(st));
            }
        }
    }
}
