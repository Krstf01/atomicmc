//! Worlds of an Instance and their dimensions, small enough to stand next to every position.

use crate::DimensionKind;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use std::sync::OnceLock;

/// A World by its name. The first one is what an Instance always has; its dimensions have the names of vanilla.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct World(u32);

/// Names that were used since the program started. There are few of them, and they stay.
#[derive(Default)]
struct Names {
    numbers: FxHashMap<&'static str, u32>,
    /// The name, and the ids of its three dimensions.
    list: Vec<(&'static str, [&'static str; 3])>,
}

fn names() -> &'static RwLock<Names> {
    static N: OnceLock<RwLock<Names>> = OnceLock::new();
    N.get_or_init(Default::default)
}

impl World {
    pub const FIRST: Self = Self(0);
    /// The name of the first one, which is also its folder.
    pub const FIRST_NAME: &'static str = "survival";

    /// Whether this can be the name of a World, and so of a folder and of a dimension.
    pub fn valid_name(name: &str) -> bool {
        let device = matches!(name, "con" | "prn" | "aux" | "nul")
            || name.len() == 4
                && (name.starts_with("com") || name.starts_with("lpt"))
                && name.as_bytes()[3].is_ascii_digit();
        let fits = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
        (1..=32).contains(&name.len())
            && !device
            && !matches!(name.as_bytes()[0], b'-' | b'_')
            && name.bytes().all(fits)
    }

    /// The World of this name, whether or not somebody has one.
    pub fn named(name: &str) -> Self {
        if name == Self::FIRST_NAME {
            return Self::FIRST;
        }
        if let Some(n) = names().read().numbers.get(name) {
            return Self(*n);
        }
        let mut all = names().write();
        if let Some(n) = all.numbers.get(name) {
            return Self(*n);
        }
        let own: &'static str = Box::leak(name.to_string().into_boxed_str());
        let id = |rest: &str| -> &'static str { Box::leak(format!("atomicmc:{name}{rest}").into_boxed_str()) };
        all.list.push((own, [id(""), id("/the_nether"), id("/the_end")]));
        let n = all.list.len() as u32;
        all.numbers.insert(own, n);
        Self(n)
    }

    pub fn name(self) -> &'static str {
        match self.0 {
            0 => Self::FIRST_NAME,
            n => names().read().list[n as usize - 1].0,
        }
    }

    pub const fn is_first(self) -> bool {
        self.0 == 0
    }

    pub const fn dimension(self, kind: DimensionKind) -> Dimension {
        Dimension { world: self, kind }
    }

    pub const fn dimensions(self) -> [Dimension; 3] {
        [
            self.dimension(DimensionKind::Overworld),
            self.dimension(DimensionKind::TheNether),
            self.dimension(DimensionKind::TheEnd),
        ]
    }
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// A dimension of a World.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Dimension {
    pub world: World,
    pub kind: DimensionKind,
}

impl Dimension {
    /// Those every Instance has.
    pub const OVERWORLD: Self = World::FIRST.dimension(DimensionKind::Overworld);
    pub const THE_NETHER: Self = World::FIRST.dimension(DimensionKind::TheNether);
    pub const THE_END: Self = World::FIRST.dimension(DimensionKind::TheEnd);

    /// Another dimension of the same World.
    pub const fn beside(self, kind: DimensionKind) -> Self {
        self.world.dimension(kind)
    }

    pub const fn is_overworld(self) -> bool {
        matches!(self.kind, DimensionKind::Overworld)
    }

    pub const fn is_nether(self) -> bool {
        matches!(self.kind, DimensionKind::TheNether)
    }

    pub const fn is_end(self) -> bool {
        matches!(self.kind, DimensionKind::TheEnd)
    }

    /// `minecraft:the_nether`, or `atomicmc:farms/the_nether` in the World `farms`.
    pub fn registry_name(self) -> &'static str {
        match self.world.0 {
            0 => self.kind.registry_name(),
            n => names().read().list[n as usize - 1].1[self.kind as usize],
        }
    }

    /// Any dimension with a possible name, whether or not somebody has it.
    pub fn from_name(s: &str) -> Option<Self> {
        let Some(own) = s.trim().strip_prefix("atomicmc:") else {
            return DimensionKind::from_name(s).map(|kind| World::FIRST.dimension(kind));
        };
        let (world, kind) = own.split_once('/').unwrap_or((own, "overworld"));
        if !World::valid_name(world) || !matches!(kind, "overworld" | "the_nether" | "the_end") {
            return None;
        }
        DimensionKind::from_name(kind).map(|kind| World::named(world).dimension(kind))
    }

    pub const fn dimension_type_id(self) -> i32 {
        self.kind.dimension_type_id()
    }

    pub const fn min_y(self) -> i32 {
        self.kind.min_y()
    }

    pub const fn height(self) -> i32 {
        self.kind.height()
    }

    pub const fn max_y(self) -> i32 {
        self.kind.max_y()
    }

    pub const fn num_sections(self) -> usize {
        self.kind.num_sections()
    }

    pub const fn sea_level(self) -> i32 {
        self.kind.sea_level()
    }

    pub const fn is_ultrawarm(self) -> bool {
        self.kind.is_ultrawarm()
    }
}

impl From<DimensionKind> for Dimension {
    fn from(kind: DimensionKind) -> Self {
        World::FIRST.dimension(kind)
    }
}

impl std::fmt::Debug for Dimension {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.registry_name())
    }
}

/// A number for the dimensions every Instance has, as saves always had it. The others by name.
impl serde::Serialize for Dimension {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.world.is_first() { s.serialize_u8(self.kind as u8) } else { s.serialize_str(self.registry_name()) }
    }
}

impl<'de> serde::Deserialize<'de> for Dimension {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Either;
        impl serde::de::Visitor<'_> for Either {
            type Value = Dimension;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the number or the name of a dimension")
            }

            fn visit_u64<E: serde::de::Error>(self, n: u64) -> Result<Dimension, E> {
                Ok(DimensionKind::from_u8(n as u8).into())
            }

            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Dimension, E> {
                Dimension::from_name(s).ok_or_else(|| E::custom(format!("{s:?} is no dimension")))
            }
        }
        d.deserialize_any(Either)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_go_there_and_back() {
        let farms = World::named("farms");
        for dim in
            [Dimension::THE_NETHER, farms.dimension(DimensionKind::Overworld), farms.dimension(DimensionKind::TheEnd)]
        {
            assert_eq!(Dimension::from_name(dim.registry_name()), Some(dim));
        }
        assert_eq!(World::named("survival"), World::FIRST);
        assert_ne!(World::named("a_nether").dimensions(), World::named("a").dimensions());
        assert_eq!(farms.dimension(DimensionKind::TheNether).registry_name(), "atomicmc:farms/the_nether");
        for bad in ["", "Farms", "../x", "a/b", "con", "com1", "-a", "a b", &"x".repeat(33)] {
            assert!(!World::valid_name(bad), "{bad}");
        }
        for (dim, json) in
            [(Dimension::THE_END, "2"), (farms.dimension(DimensionKind::TheNether), "\"atomicmc:farms/the_nether\"")]
        {
            assert_eq!(serde_json::to_string(&dim).unwrap(), json);
            assert_eq!(serde_json::from_str::<Dimension>(json).unwrap(), dim);
        }
        assert_eq!(Dimension::from_name("atomicmc:../x"), None);
        assert_eq!(Dimension::from_name("atomicmc:farms/hell"), None);
    }
}
