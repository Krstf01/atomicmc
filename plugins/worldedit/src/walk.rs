//! Getting around.

use crate::select::{add, height};
use crate::state::Cx;
use atomic_sdk::fail;
use atomic_sdk::prelude::*;

/// Whether one can stand within a block, as far as its name tells.
fn open(block: &Block) -> bool {
    const PARTS: [&str; 24] = [
        "air",
        "water",
        "sapling",
        "torch",
        "button",
        "sign",
        "banner",
        "pressure_plate",
        "carpet",
        "_rail",
        "flower",
        "tulip",
        "mushroom",
        "fern",
        "roots",
        "coral_fan",
        "vine",
        "wheat",
        "carrots",
        "potatoes",
        "beetroots",
        "_grass",
        "bush",
        "petals",
    ];
    const NAMES: [&str; 25] = [
        "rail",
        "redstone_wire",
        "lever",
        "tripwire",
        "tripwire_hook",
        "dandelion",
        "poppy",
        "blue_orchid",
        "allium",
        "azure_bluet",
        "oxeye_daisy",
        "cornflower",
        "lily_of_the_valley",
        "wither_rose",
        "lilac",
        "peony",
        "snow",
        "seagrass",
        "tall_seagrass",
        "kelp",
        "kelp_plant",
        "sugar_cane",
        "nether_wart",
        "leaf_litter",
        "structure_void",
    ];
    let name = block.name().trim_start_matches("minecraft:");
    let full = name.contains("_block")
        || matches!(name, "dead_bush_block" | "flowering_azalea_leaves" | "muddy_mangrove_roots" | "mangrove_roots");
    !full && (NAMES.contains(&name) || PARTS.iter().any(|p| name.contains(p)))
}

/// Blocks around a place.
pub struct Seen(atomic_sdk::api::Area);

impl Seen {
    pub fn around(space: Space, at: BlockPos, r: i32, up: i32) -> Result<Self> {
        let (low, high) = height(space.dimension);
        let from = BlockPos::new(at.x - r, (at.y - up).clamp(low, high), at.z - r);
        let to = BlockPos::new(at.x + r, (at.y + up).clamp(low, high), at.z + r);
        Ok(Self(space.read(Area::new(from, to))?))
    }

    fn column(space: Space, at: BlockPos) -> Result<Self> {
        let (low, high) = height(space.dimension);
        Ok(Self(space.read(Area::new(BlockPos::new(at.x, low, at.z), BlockPos::new(at.x, high, at.z)))?))
    }

    /// Whether it is open there. Above and below the world, it is.
    fn open(&self, at: BlockPos) -> bool {
        self.0.get(at).is_none_or(open)
    }

    /// The highest block at or below `y` that one can stand on.
    pub fn ground(&self, x: i32, y: i32, z: i32) -> Option<BlockPos> {
        let ok = |y: i32| {
            let p = BlockPos::new(x, y, z);
            self.0.get(p).is_some() && !self.open(p) && self.open(add(p, [0, 1, 0]))
        };
        (self.0.from.y..=y.min(self.0.to.y)).rev().find(|y| ok(*y)).map(|y| BlockPos::new(x, y, z))
    }

    /// Whether somebody fits with the feet there, on something.
    fn stands(&self, feet: BlockPos) -> bool {
        self.open(feet)
            && self.open(add(feet, [0, 1, 0]))
            && self.0.get(add(feet, [0, -1, 0])).is_some_and(|b| !open(b))
    }
}

fn go(cx: &Cx, feet: BlockPos) -> Result<()> {
    let now = cx.info()?.position;
    cx.player.teleport(Position { x: f64::from(feet.x) + 0.5, y: f64::from(feet.y), z: f64::from(feet.z) + 0.5, ..now })
}

/// To the next free place at or above `at`.
fn go_up(cx: &Cx, at: BlockPos) -> Result<()> {
    let space = cx.space()?;
    let seen = Seen::column(space, at)?;
    let fits = |y: &i32| seen.open(BlockPos::new(at.x, *y, at.z)) && seen.open(BlockPos::new(at.x, y + 1, at.z));
    let y = (at.y..=height(space.dimension).1 + 1).find(fits).unwrap_or(at.y);
    go(cx, BlockPos::new(at.x, y, at.z))
}

pub fn unstuck(cx: &Cx) -> Result<()> {
    go_up(cx, cx.info()?.position.block())
}

pub fn levels(cx: &Cx, times: u32, up: bool) -> Result<()> {
    let at = cx.info()?.position.block();
    let seen = Seen::column(cx.space()?, at)?;
    let at_y = |y: i32| BlockPos::new(at.x, y, at.z);
    let mut found = None;
    let all: Vec<i32> = if up { (at.y + 1..=seen.0.to.y + 1).collect() } else { (seen.0.from.y..at.y).rev().collect() };
    let mut left = times;
    for y in all {
        if left > 0 && seen.stands(at_y(y)) {
            found = Some(y);
            left -= 1;
        }
    }
    match found {
        Some(y) => go(cx, at_y(y)),
        None => fail(if up { "There is nothing above you" } else { "There is nothing below you" }),
    }
}

/// Glass below the feet, to have something to stand on.
fn glass(cx: &Cx, at: BlockPos) -> Result<()> {
    let below = add(at, [0, -1, 0]);
    let place = atomic_sdk::edit::Region::cuboid(below, below);
    let set = atomic_sdk::edit::Action::set("glass");
    let (cx2, feet) = (cx.clone(), at);
    // The player only goes there once there is something to stand on.
    cx.edit_then(Some(place), set, Some("#air".into()), move |_, _| {
        if let Err(e) = go(&cx2, feet) {
            cx2.error(e.message);
        }
    })
}

pub fn up(cx: &Cx, n: i32) -> Result<()> {
    let at = cx.info()?.position.block();
    let seen = Seen::column(cx.space()?, at)?;
    let free = (1..=n.max(1) + 1).take_while(|d| seen.open(add(at, [0, *d, 0]))).last().unwrap_or(0) - 1;
    if free < 1 {
        return fail("There is something above you");
    }
    glass(cx, add(at, [0, free.min(n), 0]))
}

/// Right below the ceiling.
pub fn ceiling(cx: &Cx, clear: i32) -> Result<()> {
    let at = cx.info()?.position.block();
    let seen = Seen::column(cx.space()?, at)?;
    let Some(top) = (at.y + 2..=seen.0.to.y).find(|y| !seen.open(BlockPos::new(at.x, *y, at.z))) else {
        return fail("There is no ceiling above you");
    };
    let feet = top - 2 - clear.max(0);
    if feet <= at.y { fail("There is not enough room") } else { glass(cx, BlockPos::new(at.x, feet, at.z)) }
}

pub fn jump_to(cx: &Cx) -> Result<()> {
    match cx.player.looks_at(cx.we.config.range)? {
        Some(t) => go_up(cx, add(t.pos, [0, 1, 0])),
        None => fail("There is no block in sight"),
    }
}

/// Through the wall ahead.
pub fn through(cx: &Cx) -> Result<()> {
    let at = cx.info()?.position;
    let (yaw, pitch) = (f64::from(at.yaw).to_radians(), f64::from(at.pitch).to_radians());
    let look = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
    let mut walls = false;
    let mut seen: Option<Seen> = None;
    for step in 1..200 {
        let d = f64::from(step) * 0.5;
        let p = Position { x: at.x + look[0] * d, y: at.y + look[1] * d, z: at.z + look[2] * d, ..at }.block();
        // A small box is read again whenever the way leaves it.
        if seen.as_ref().is_none_or(|s| s.0.get(add(p, [0, 1, 0])).is_none() || s.0.get(p).is_none()) {
            seen = Some(Seen::around(at.space(), p, 8, 8)?);
        }
        let s = seen.as_ref().expect("just read");
        let free = s.open(p) && s.open(add(p, [0, 1, 0]));
        if walls && free {
            return go(cx, p);
        }
        walls |= !free;
    }
    fail("There is nothing to go through")
}
