//! Edits of many blocks: shapes, masks, patterns, clipboards, and what can be done with them. Everything is worked out
//! from a frozen look at the world on as many threads as there are, and comes out as whole sections that only have to
//! be put in place.

mod canvas;
mod clip;
mod expr;
mod frozen;
mod image;
mod kernel;
mod land;
mod mask;
mod noise;
mod ops;
mod parse;
mod pattern;
mod sculpt;
mod shape;
mod turn;

pub use clip::Clipboard;
pub use expr::{Clock, Expression};
pub use frozen::Frozen;
pub use image::{Heights, png};
pub use mask::Mask;
pub use ops::{BiomeEdit, Input, Output, area, run};
pub use parse::{Parser, check, may_calculate};
pub use pattern::Pattern;
pub use shape::Shape;
pub use turn::Turn;

use atomic_protocol::types::BlockPos;

pub type Result<T> = std::result::Result<T, String>;

/// Corners of a box, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    pub from: [i32; 3],
    pub to: [i32; 3],
}

impl Bounds {
    pub fn new(a: [i32; 3], b: [i32; 3]) -> Self {
        Self { from: std::array::from_fn(|i| a[i].min(b[i])), to: std::array::from_fn(|i| a[i].max(b[i])) }
    }

    pub fn around(p: [i32; 3], r: i32) -> Self {
        Self { from: p.map(|v| v.saturating_sub(r)), to: p.map(|v| v.saturating_add(r)) }
    }

    pub fn has(&self, p: [i32; 3]) -> bool {
        (0..3).all(|i| (self.from[i]..=self.to[i]).contains(&p[i]))
    }

    pub fn join(self, o: Self) -> Self {
        Self {
            from: std::array::from_fn(|i| self.from[i].min(o.from[i])),
            to: std::array::from_fn(|i| self.to[i].max(o.to[i])),
        }
    }

    pub fn meet(self, o: Self) -> Self {
        Self {
            from: std::array::from_fn(|i| self.from[i].max(o.from[i])),
            to: std::array::from_fn(|i| self.to[i].min(o.to[i])),
        }
    }

    pub fn by(self, d: [i32; 3]) -> Self {
        Self { from: add(self.from, d), to: add(self.to, d) }
    }

    pub fn grow(self, n: i32) -> Self {
        Self { from: self.from.map(|v| v.saturating_sub(n)), to: self.to.map(|v| v.saturating_add(n)) }
    }

    pub fn is_empty(&self) -> bool {
        (0..3).any(|i| self.from[i] > self.to[i])
    }

    pub fn size(&self) -> [i32; 3] {
        std::array::from_fn(|i| self.to[i].saturating_sub(self.from[i]).saturating_add(1).max(0))
    }

    pub fn volume(&self) -> u64 {
        self.size().iter().map(|v| *v as u64).product()
    }

    /// Chunks it touches.
    pub fn chunks(&self) -> (atomic_world::ChunkPos, atomic_world::ChunkPos) {
        let at = |p: [i32; 3]| atomic_world::ChunkPos::from_block(p[0], p[2]);
        (at(self.from), at(self.to))
    }
}

pub fn add(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|i| a[i].saturating_add(b[i]))
}

pub fn sub(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|i| a[i].saturating_sub(b[i]))
}

pub(crate) fn at(p: [i32; 3]) -> BlockPos {
    BlockPos::new(p[0], p[1], p[2])
}

pub(crate) const SIDES: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
