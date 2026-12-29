//! Large edits, which the server works out beside the game. Since 1.3.

use crate::{Block, BlockPos, Dimension, World};
use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn no(v: &bool) -> bool {
    !*v
}

/// Something to be done to many blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Edit {
    /// Not written for the first World.
    #[serde(default, skip_serializing_if = "World::is_first")]
    pub world: World,
    pub dimension: Dimension,
    /// Whose clipboard and history it is about, such as the id of a player. Other plugins do not see it.
    pub session: String,
    /// Where it is done. Actions that need no region ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<Region>,
    pub action: Action,
    /// Only blocks that fit may change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    /// Fail if more blocks than this would change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    /// Whether it can be undone.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub history: bool,
    /// Where random choices begin. Without one, every edit is different.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

/// A part of a dimension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum Region {
    /// A box between two corners, both included.
    Cuboid { from: BlockPos, to: BlockPos },
    /// Half a block is added to each radius, as spheres of blocks look best.
    Ellipsoid { center: BlockPos, radius: [f64; 3] },
    /// Upright. The radius is along x and z.
    Cylinder { center: BlockPos, radius: [f64; 2], min_y: i32, max_y: i32 },
    /// Upright, with corners at these x and z.
    Polygon { corners: Vec<(i32, i32)>, min_y: i32, max_y: i32 },
    /// The smallest shape without dents that has all of these.
    Convex { corners: Vec<BlockPos> },
    /// `size` layers from the block in the middle of the lowest one up to a tip.
    Pyramid { base: BlockPos, size: i32 },
    /// The outermost blocks of a region.
    Shell { of: Box<Region> },
    /// Just these.
    Blocks { blocks: Vec<BlockPos> },
    /// What the last [`Action::Find`] of the session found.
    Found,
}

impl Region {
    pub const fn cuboid(from: BlockPos, to: BlockPos) -> Self {
        Self::Cuboid { from, to }
    }

    pub const fn sphere(center: BlockPos, radius: f64) -> Self {
        Self::Ellipsoid { center, radius: [radius; 3] }
    }

    pub fn shell(self) -> Self {
        Self::Shell { of: Box::new(self) }
    }
}

/// Where the formula of [`Action::Generate`], [`Action::GenerateBiome`] and [`Action::Deform`] has its 0, and how long 1 is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Coordinates {
    /// The region goes from -1 to 1.
    #[default]
    Unit,
    /// Coordinates of the world.
    World,
    /// Blocks from this one.
    From(BlockPos),
    /// Blocks from the middle of the region.
    Center,
}

/// What is done. Patterns say what blocks become, such as `stone`, `50%stone,50%andesite` or `#clipboard`; masks say
/// which blocks fit, such as `##logs`, `!air` or `>grass_block`. `docs/sdk/edits.md` has all of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    Set {
        pattern: String,
    },
    /// Without `from`, everything but air.
    Replace {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
        to: String,
    },
    /// Put blocks on top of the ground.
    Overlay {
        pattern: String,
    },
    /// Change the uppermost blocks.
    Lay {
        pattern: String,
    },
    /// The outside of the region without its top and bottom.
    Walls {
        pattern: String,
    },
    /// The outside of the region.
    Faces {
        pattern: String,
    },
    /// The one to eight blocks in the middle.
    Center {
        pattern: String,
    },
    /// Three layers of dirt below grass, and stone below that.
    Naturalize,
    /// Leave only a shell of the things in the region.
    Hollow {
        thickness: u32,
        pattern: String,
    },
    /// From point to point. `curve` bends it smoothly.
    Line {
        points: Vec<BlockPos>,
        pattern: String,
        radius: f64,
        #[serde(default, skip_serializing_if = "no")]
        hollow: bool,
        #[serde(default, skip_serializing_if = "no")]
        curve: bool,
    },
    /// Even the ground out. `ground` is a mask of what counts as such.
    Smooth {
        iterations: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ground: Option<String>,
    },
    /// `leave` is a pattern for where it was, air without one.
    Move {
        by: [i32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leave: Option<String>,
        #[serde(default, skip_serializing_if = "no")]
        skip_air: bool,
        #[serde(default, skip_serializing_if = "no")]
        entities: bool,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<String>,
    },
    /// Repeat it `times` times, each one `by` blocks further.
    Stack {
        by: [i32; 3],
        times: u32,
        #[serde(default, skip_serializing_if = "no")]
        skip_air: bool,
        #[serde(default, skip_serializing_if = "no")]
        entities: bool,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<String>,
    },
    /// As the generator made it, or as it would with another seed.
    Regenerate {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<i64>,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
    },
    /// Take every block from where the formula puts `x`, `y` and `z`.
    Deform {
        formula: String,
        #[serde(default)]
        coordinates: Coordinates,
    },
    /// Set blocks where the formula is above 0.
    Generate {
        formula: String,
        pattern: String,
        #[serde(default)]
        coordinates: Coordinates,
        #[serde(default, skip_serializing_if = "no")]
        hollow: bool,
    },
    GenerateBiome {
        formula: String,
        biome: String,
        #[serde(default)]
        coordinates: Coordinates,
        #[serde(default, skip_serializing_if = "no")]
        hollow: bool,
    },
    SetBiome {
        biome: String,
    },
    /// Everything falls down onto what is below. `within` keeps it from falling out of the region.
    Fall {
        #[serde(default, skip_serializing_if = "no")]
        within: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leave: Option<String>,
    },
    /// Grass, flowers and the like, on `density` percent of the ground.
    Flora {
        density: f64,
    },
    /// `kind` is a configured feature such as `oak` or `birch`, or `random`.
    Forest {
        kind: String,
        density: f64,
    },
    /// One tree or any other configured feature on this block.
    Plant {
        at: BlockPos,
        kind: String,
    },
    Pumpkins {
        density: f64,
    },
    /// `size` blocks at most in every cave, `chance` percent of the chunks.
    Caves {
        size: u32,
        chance: f64,
    },
    /// Every ore of the overworld in `material`.
    Ores {
        material: String,
    },
    /// `count` veins of `size` blocks in every chunk.
    Ore {
        material: String,
        pattern: String,
        size: u32,
        count: u32,
        min_y: i32,
        max_y: i32,
    },
    Snow {
        #[serde(default, skip_serializing_if = "no")]
        layers: bool,
    },
    Thaw,
    /// Dirt with nothing on it becomes grass.
    Green,

    /// Fill a hole from here to the sides and then down, or into every corner below with `everywhere`.
    Fill {
        at: BlockPos,
        pattern: String,
        radius: f64,
        depth: u32,
        #[serde(default, skip_serializing_if = "no")]
        everywhere: bool,
    },
    /// Take away connected water and lava.
    Drain {
        at: BlockPos,
        radius: f64,
        #[serde(default, skip_serializing_if = "no")]
        waterlogged: bool,
    },
    /// Make connected `water` or `lava` still.
    FixFluid {
        at: BlockPos,
        fluid: String,
        radius: f64,
    },
    /// Everything connected to this block that fits `mask`, or that is the same block.
    Flood {
        at: BlockPos,
        pattern: String,
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mask: Option<String>,
    },
    /// Remember what is connected to this block as [`Region::Found`].
    Find {
        at: BlockPos,
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mask: Option<String>,
    },
    /// Logs and leaves that nothing holds up.
    FloatingTree {
        at: BlockPos,
    },

    /// Blocks grow and shrink towards their neighbours: `erode` faces of air take a block away, `fill` faces of blocks
    /// add one.
    Morph {
        at: BlockPos,
        radius: f64,
        erode: u32,
        erode_times: u32,
        fill: u32,
        fill_times: u32,
    },
    /// Every block becomes what is most around it.
    Blend {
        at: BlockPos,
        radius: f64,
    },
    /// Raise the ground by `height` in the middle and less towards the edge. `image` is a file in `heightmaps/`, and
    /// `flatten` goes to the height of `at` instead.
    Height {
        at: BlockPos,
        radius: u32,
        height: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
        #[serde(default)]
        turn: u32,
        #[serde(default, skip_serializing_if = "no")]
        flatten: bool,
        #[serde(default, skip_serializing_if = "no")]
        steep: bool,
        #[serde(default, skip_serializing_if = "no")]
        smooth: bool,
    },
    /// Paint the ground where the picture says so.
    Stencil {
        at: BlockPos,
        radius: u32,
        pattern: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
        #[serde(default)]
        turn: u32,
    },
    /// Change the ground in layers from the top down.
    Layers {
        at: BlockPos,
        radius: f64,
        patterns: Vec<String>,
    },
    /// Spots that grow on the surface.
    Splatter {
        at: BlockPos,
        radius: f64,
        pattern: String,
        seeds: u32,
        growth: u32,
        #[serde(default, skip_serializing_if = "no")]
        solid: bool,
    },
    /// Single blocks on the surface, at least `distance` apart. `on_top` puts them above it.
    Scatter {
        at: BlockPos,
        radius: f64,
        pattern: String,
        count: u32,
        distance: u32,
        #[serde(default, skip_serializing_if = "no")]
        on_top: bool,
    },
    /// Cracks between `count` pieces.
    Shatter {
        at: BlockPos,
        radius: f64,
        pattern: String,
        count: u32,
    },
    /// A rock with bumps. `roughness` and `frequency` are percent.
    Rock {
        at: BlockPos,
        radius: [f64; 3],
        pattern: String,
        roughness: f64,
        frequency: f64,
    },
    /// Connected blocks on the surface.
    Surface {
        at: BlockPos,
        radius: f64,
        pattern: String,
    },

    /// Take entities of these kinds away, all but players without any. Those with a name and those that belong to
    /// somebody stay unless told otherwise. They leave nothing behind, and undo brings them back.
    RemoveEntities {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kinds: Vec<String>,
        #[serde(default, skip_serializing_if = "no")]
        named: bool,
        #[serde(default, skip_serializing_if = "no")]
        tamed: bool,
    },

    /// How many blocks fit, and the corners around them.
    Count {
        mask: String,
    },
    /// The biomes there are, most first.
    Biomes,
    /// How many there are of each block, or of each state.
    Distribution {
        #[serde(default, skip_serializing_if = "no")]
        states: bool,
    },

    /// Into the clipboard. `origin` is where the one who copies stands.
    Copy {
        origin: BlockPos,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<String>,
        #[serde(default, skip_serializing_if = "no")]
        entities: bool,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
    },
    Cut {
        origin: BlockPos,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leave: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<String>,
        #[serde(default, skip_serializing_if = "no")]
        entities: bool,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
    },
    /// Without `at`, where it was copied. `select` changes nothing and only tells where it would go.
    Paste {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<BlockPos>,
        #[serde(default, skip_serializing_if = "no")]
        skip_air: bool,
        #[serde(default, skip_serializing_if = "no")]
        entities: bool,
        #[serde(default, skip_serializing_if = "no")]
        biomes: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<String>,
        #[serde(default, skip_serializing_if = "no")]
        select: bool,
        /// More places for the same clipboard, such as along a path. Later ones cover earlier ones.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        also: Vec<BlockPos>,
    },
    /// Turn the clipboard by multiples of 90 degrees.
    Rotate {
        #[serde(default)]
        x: i32,
        y: i32,
        #[serde(default)]
        z: i32,
    },
    /// Mirror the clipboard along `x`, `y` or `z`.
    Flip {
        axis: String,
    },
    ClearClipboard,
    /// Write the clipboard to a file in `schematics/`.
    Save {
        file: String,
        #[serde(default, skip_serializing_if = "no")]
        overwrite: bool,
    },
    /// Read a file in `schematics/` into the clipboard.
    Load {
        file: String,
    },
    /// Take a file out of `schematics/`.
    DeleteFile {
        file: String,
    },
    /// Names of the files in `schematics/`.
    Files,

    Undo {
        times: u32,
    },
    Redo {
        times: u32,
    },
    ClearHistory,
}

impl Action {
    pub fn set(pattern: impl Into<String>) -> Self {
        Self::Set { pattern: pattern.into() }
    }

    /// Everything that fits a mask becomes a pattern.
    pub fn replace(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self::Replace { from: Some(from.into()), to: to.into() }
    }

    /// Copy blocks for somebody who stands at `origin`.
    pub fn copy(origin: BlockPos) -> Self {
        Self::Copy { origin, only: None, entities: false, biomes: false }
    }

    /// Paste for somebody who stands at `at`.
    pub fn paste(at: BlockPos) -> Self {
        Self::Paste { at: Some(at), skip_air: false, entities: false, biomes: false, only: None, select: false, also: Vec::new() }
    }
}

/// What came of an [`Edit`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct Edited {
    /// How many blocks changed, or how many were counted or copied.
    pub changed: u64,
    /// How many edits were undone or redone.
    pub edits: u32,
    /// From the request to the last block.
    pub millis: f64,
    /// The corners of what it was about, such as where the clipboard went.
    pub from: Option<BlockPos>,
    pub to: Option<BlockPos>,
    /// Of [`Action::Distribution`], most first.
    pub blocks: Vec<(Block, u64)>,
    /// Of [`Action::Files`] and [`Action::Biomes`].
    pub names: Vec<String>,
}

/// What a session has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct EditSession {
    /// Size of the clipboard, if there is something in it.
    pub clipboard: Option<[i32; 3]>,
    pub undo: u32,
    pub redo: u32,
}

/// Something the game has a list of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Registry {
    Block,
    Item,
    Biome,
    Entity,
    /// Trees and everything else [`Action::Plant`] and [`Action::Forest`] know.
    Feature,
}

/// The block somebody looks at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Target {
    pub pos: BlockPos,
    pub block: Block,
    /// From the block out of the side that was hit.
    pub face: [i32; 3],
}
