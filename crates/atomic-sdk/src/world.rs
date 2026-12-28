use crate::rt::ask;
use crate::{Block, BlockPos, Dimension, Position, Result, Space, World};
use atomic_plugin_api::Request;
use serde::{Deserialize, Serialize};

/// Blocks of a dimension of this Instance. Changes made here fire no events.
pub trait DimensionExt {
    fn block(&self, pos: BlockPos) -> Result<Block>;

    /// Gives back whether it changed anything.
    fn set_block(&self, pos: BlockPos, block: impl Into<Block>) -> Result<bool>;

    /// Many blocks in one go, which is much faster than one by one.
    fn set_blocks(&self, blocks: Vec<(BlockPos, Block)>) -> Result<bool>;

    /// Fill a box of up to 32,768 blocks. Gives back how many changed.
    fn fill(&self, area: Area, block: impl Into<Block>) -> Result<u32>;

    /// Read a box of up to 32,768 blocks in one go.
    fn read(&self, area: Area) -> Result<atomic_plugin_api::Area>;
}

/// The dimensions of the first World.
impl DimensionExt for Dimension {
    fn block(&self, pos: BlockPos) -> Result<Block> {
        World::FIRST.at(*self).block(pos)
    }

    fn set_block(&self, pos: BlockPos, block: impl Into<Block>) -> Result<bool> {
        World::FIRST.at(*self).set_block(pos, block)
    }

    fn set_blocks(&self, blocks: Vec<(BlockPos, Block)>) -> Result<bool> {
        World::FIRST.at(*self).set_blocks(blocks)
    }

    fn fill(&self, area: Area, block: impl Into<Block>) -> Result<u32> {
        World::FIRST.at(*self).fill(area, block)
    }

    fn read(&self, area: Area) -> Result<atomic_plugin_api::Area> {
        World::FIRST.at(*self).read(area)
    }
}

/// The dimensions of any World, such as `position.space()`.
impl DimensionExt for Space {
    fn block(&self, pos: BlockPos) -> Result<Block> {
        ask(&Request::Block { world: self.world, dimension: self.dimension, pos })
    }

    fn set_block(&self, pos: BlockPos, block: impl Into<Block>) -> Result<bool> {
        self.set_blocks(vec![(pos, block.into())])
    }

    fn set_blocks(&self, blocks: Vec<(BlockPos, Block)>) -> Result<bool> {
        ask(&Request::SetBlocks { world: self.world, dimension: self.dimension, blocks })
    }

    fn fill(&self, area: Area, block: impl Into<Block>) -> Result<u32> {
        ask(&Request::Fill { world: self.world, dimension: self.dimension, from: area.from, to: area.to, block: block.into() })
    }

    fn read(&self, area: Area) -> Result<atomic_plugin_api::Area> {
        ask(&Request::ReadArea { world: self.world, dimension: self.dimension, from: area.from, to: area.to })
    }
}

/// A box of blocks, both corners included. In a configuration it reads
/// `{ from = [0, 60, 0], to = [31, 100, 31] }`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Corners", into = "Corners")]
pub struct Area {
    pub from: BlockPos,
    pub to: BlockPos,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Corners {
    from: [i32; 3],
    to: [i32; 3],
}

impl From<Corners> for Area {
    fn from(c: Corners) -> Self {
        let pos = |p: [i32; 3]| BlockPos::new(p[0], p[1], p[2]);
        Self::new(pos(c.from), pos(c.to))
    }
}

impl From<Area> for Corners {
    fn from(a: Area) -> Self {
        Self { from: [a.from.x, a.from.y, a.from.z], to: [a.to.x, a.to.y, a.to.z] }
    }
}

impl Area {
    /// Between any two corners.
    pub fn new(a: BlockPos, b: BlockPos) -> Self {
        Self {
            from: BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            to: BlockPos::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        }
    }

    /// Everything up to `radius` blocks away from a place, from the bottom to the top of the world.
    pub fn around(center: BlockPos, radius: i32) -> Self {
        Self::new(
            BlockPos::new(center.x - radius, -2048, center.z - radius),
            BlockPos::new(center.x + radius, 2047, center.z + radius),
        )
    }

    pub fn contains(&self, pos: BlockPos) -> bool {
        (self.from.x..=self.to.x).contains(&pos.x)
            && (self.from.y..=self.to.y).contains(&pos.y)
            && (self.from.z..=self.to.z).contains(&pos.z)
    }

    /// Ignores the World and the dimension.
    pub fn contains_position(&self, position: &Position) -> bool {
        self.contains(position.block())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_come_in_any_order() {
        let area: Area = serde_json::from_str(r#"{"from":[5,10,-3],"to":[-5,0,3]}"#).unwrap();
        assert_eq!(area.from, BlockPos::new(-5, 0, -3));
        assert!(area.contains(BlockPos::new(5, 10, 3)) && !area.contains(BlockPos::new(6, 10, 3)));
        assert!(serde_json::from_str::<Area>(r#"{"from":[5,10,-3],"to":[-5,0,3],"tp":1}"#).is_err());
        assert!(Area::around(BlockPos::new(0, 0, 0), 2).contains(BlockPos::new(-2, 300, 2)));
    }
}
