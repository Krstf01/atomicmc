//! Changes that wait for the word of a plugin. The world cannot ask plugins itself, because they may look at it and
//! change it. So where [`Asks`] says that somebody listens, a change goes to `WorldMutationEvents::asks` instead of being
//! made. The server asks about each, and has those that may happen made with [`apply`]. When nobody listens, nothing
//! is put off.

use crate::blocks;
use crate::fluids::{self, Fluid};
use crate::overlay::{TenantWorld, WorldMutationEvents};
use crate::section::SectionInterner;
use crate::vredstone::{self as eng, Cx, Dir, UPDATE_ALL, UPDATE_LIMIT};
use atomic_protocol::types::BlockPos;

/// What plugins want to be asked about.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Asks {
    pub pistons: bool,
    pub liquids: bool,
    pub fire: bool,
}

/// One change that has not been made.
#[derive(Debug, Clone, Copy)]
pub enum Ask {
    /// A block event of a piston; [`plan`] tells what it would do.
    Piston { pos: BlockPos, block: u16, id: u8, param: u8 },
    /// Water or lava, by its kind, flows into `to`, which holds `old`.
    Flow { from: BlockPos, to: BlockPos, old: u16, dir: Dir, kind: u8, liquid: Fluid },
    /// Fire appears in the air at `pos`, lit by lava or fire at `from`.
    Ignite { from: BlockPos, pos: BlockPos, fire: u16, lava: bool },
    /// The fire at `from` consumes `old` and leaves `new`.
    Burn { from: BlockPos, pos: BlockPos, old: u16, new: u16 },
}

/// What a piston is about to do.
#[derive(Debug, Clone, PartialEq)]
pub struct PistonPlan {
    pub state: u16,
    pub extends: bool,
    /// Blocks that move, and where to.
    pub moves: Vec<(BlockPos, BlockPos)>,
    pub breaks: Vec<BlockPos>,
}

impl Ask {
    /// Whether it is still as it was when the change came up. Another one may have come first.
    pub fn stands(&self, w: &TenantWorld) -> bool {
        match *self {
            Ask::Piston { pos, block, .. } => atomic_data::state_to_block_id(w.get_block(pos)) == block,
            Ask::Flow { to, old, .. } => w.get_block(to) == old,
            Ask::Ignite { pos, .. } => blocks::is_air(w.get_block(pos)),
            Ask::Burn { pos, old, .. } => w.get_block(pos) == old,
        }
    }
}

/// What a block event of a piston would do. `None` when nothing moves, as when its power is gone.
pub fn plan(w: &TenantWorld, pos: BlockPos, id: u8, param: u8, now: u64, interner: &SectionInterner) -> Option<PistonPlan> {
    eng::piston_plan(w, &Cx::new(interner, now, &mut WorldMutationEvents::default()), pos, id, param)
}

/// Make a change that may happen.
pub fn apply(w: &mut TenantWorld, ask: Ask, now: u64, interner: &SectionInterner) -> WorldMutationEvents {
    let mut events = WorldMutationEvents::default();
    let cx = &mut Cx::new(interner, now, &mut events);
    match ask {
        Ask::Piston { pos, block, id, param } => eng::piston_event(w, cx, pos, block, id, param),
        Ask::Flow { to, old, dir, kind, liquid, .. } => fluids::flow_into(w, cx, kind, to, old, dir, liquid),
        Ask::Ignite { pos, fire, .. } => {
            eng::set_block(w, cx, pos, fire, UPDATE_ALL, UPDATE_LIMIT);
        }
        Ask::Burn { pos, old, new, .. } => crate::behavior::burn(w, cx, pos, old, new),
    }
    events
}

/// The block events that came up while changes were made.
pub fn rest(w: &mut TenantWorld, now: u64, interner: &SectionInterner) -> WorldMutationEvents {
    let mut events = WorldMutationEvents::default();
    if eng::has_block_events(w) {
        eng::run_block_events(w, &mut Cx::new(interner, now, &mut events));
    }
    events
}
