//! Keeps the area around the spawn as it is. Nobody without the permission `spawn_protection.bypass` can build there,
//! open or press anything, or touch what hangs and stands there. Explosions leave it alone.
//!
//! It guards against what players do and against explosions. Water and lava that flow in from outside, pistons, fire
//! and mobs that move blocks are not covered.

use atomic_sdk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

const BYPASS: &str = "spawn_protection.bypass";

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    /// Blocks around the spawn of the first World that are protected, over the whole height.
    radius: i32,
    /// Protect this box instead, given by two corners.
    area: Option<Area>,
    /// The World of that box, and its dimension.
    world: World,
    dimension: Dimension,
    /// Shown above the hotbar.
    message: String,
    /// Blocks everybody may use there, such as `oak_door`.
    usable: Vec<String>,
    /// Whether players can hurt each other there.
    pvp: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            radius: 16,
            area: None,
            world: World::FIRST,
            dimension: Dimension::Overworld,
            message: "The spawn is protected".into(),
            usable: Vec::new(),
            pvp: false,
        }
    }
}

/// The protected box. The spawn can be moved while the server runs, so it is looked up again now and then.
struct Guard {
    space: Space,
    fixed: Option<Area>,
    radius: i32,
    around_spawn: Cell<Option<Area>>,
}

impl Guard {
    fn look_up(&self) {
        if self.fixed.is_none() {
            self.around_spawn.set(server::spawn_point().ok().map(|at| Area::around(at, self.radius)));
        }
    }

    fn contains(&self, space: Space, pos: BlockPos) -> bool {
        if space != self.space {
            return false;
        }
        if self.fixed.is_none() && self.around_spawn.get().is_none() {
            self.look_up();
        }
        self.fixed.or(self.around_spawn.get()).is_some_and(|area| area.contains(pos))
    }

    /// The area comes first: it is quick to check, and most of what happens is elsewhere.
    fn stops(&self, player: &Player, space: Space, pos: BlockPos) -> bool {
        self.contains(space, pos) && !player.has(BYPASS)
    }
}

fn setup(app: &mut App) -> Result<()> {
    let Config { radius, area, world, dimension, message, usable, pvp } = app.config()?;
    app.permission(BYPASS, "Build and use everything at the spawn", Access::Granted);
    // The spawn is in the first World.
    let space = if area.is_some() { world.at(dimension) } else { Space::default() };
    let guard = Rc::new(Guard { space, fixed: area, radius, around_spawn: Cell::new(None) });

    let g = guard.clone();
    app.every(100, move || g.look_up());

    let (g, why) = (guard.clone(), message.clone());
    app.before::<BlockBreak>(move |e| {
        if g.stops(&e.player, e.world.at(e.dimension), e.pos) {
            e.deny(&why);
        }
    });
    let (g, why) = (guard.clone(), message.clone());
    app.before::<BlockPlace>(move |e| {
        if g.stops(&e.player, e.world.at(e.dimension), e.pos) {
            e.deny(&why);
        }
    });
    let (g, why) = (guard.clone(), message.clone());
    app.before::<BlockUse>(move |e| {
        if !usable.iter().any(|u| e.block.is(u)) && g.stops(&e.player, e.world.at(e.dimension), e.pos) {
            e.deny(&why);
        }
    });
    let (g, why) = (guard.clone(), message.clone());
    app.before::<EntityUse>(move |e| {
        let at = e.entity.position;
        if e.entity.player.is_none() && g.stops(&e.player, at.space(), at.block()) {
            e.deny(&why);
        }
    });
    let g = guard.clone();
    app.before::<EntityAttack>(move |e| {
        let at = e.entity.position;
        let exempt = pvp && e.entity.player.is_some();
        if !exempt && g.stops(&e.player, at.space(), at.block()) {
            e.deny(&message);
        }
    });
    app.before::<Explosion>(move |e| {
        let space = e.world.at(e.dimension);
        if e.blocks.iter().any(|b| guard.contains(space, *b)) {
            e.blocks.retain(|b| !guard.contains(space, *b));
        }
    });
    Ok(())
}

atomic_sdk::plugin!(setup);
