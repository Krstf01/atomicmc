//! What a player selected.

use atomic_sdk::edit::Region;
use atomic_sdk::fail;
use atomic_sdk::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Cuboid,
    Extend,
    Polygon,
    Ellipsoid,
    Sphere,
    Cylinder,
    Convex,
    /// Everything connected to a block.
    Fuzzy,
}

pub const KINDS: [(&str, Kind); 8] = [
    ("cuboid", Kind::Cuboid),
    ("extend", Kind::Extend),
    ("poly", Kind::Polygon),
    ("ellipsoid", Kind::Ellipsoid),
    ("sphere", Kind::Sphere),
    ("cyl", Kind::Cylinder),
    ("convex", Kind::Convex),
    ("fuzzy", Kind::Fuzzy),
];

#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub kind: Kind,
    pub space: Space,
    /// Corners, or the middle.
    pub points: Vec<BlockPos>,
    pub radius: [f64; 3],
    /// Of shapes that stand upright.
    pub y: Option<(i32, i32)>,
}

pub fn add(p: BlockPos, d: [i32; 3]) -> BlockPos {
    BlockPos::new(p.x + d[0], p.y + d[1], p.z + d[2])
}

fn arr(p: BlockPos) -> [i32; 3] {
    [p.x, p.y, p.z]
}

fn pos(p: [i32; 3]) -> BlockPos {
    BlockPos::new(p[0], p[1], p[2])
}

fn far(a: BlockPos, b: BlockPos) -> [f64; 3] {
    let (a, b) = (arr(a), arr(b));
    std::array::from_fn(|i| f64::from((a[i] - b[i]).abs()))
}

/// The lowest and highest y of a dimension.
pub fn height(d: Dimension) -> (i32, i32) {
    if d == Dimension::Overworld { (-64, 319) } else { (0, 255) }
}

impl Selection {
    pub fn new(kind: Kind, space: Space) -> Self {
        Self { kind, space, ..Self::default() }
    }

    pub fn cuboid(space: Space, a: BlockPos, b: BlockPos) -> Self {
        Self { points: vec![a, b], ..Self::new(Kind::Cuboid, space) }
    }

    fn include_y(&mut self, y: i32) {
        self.y = Some(self.y.map_or((y, y), |(a, b)| (a.min(y), b.max(y))));
    }

    /// Left click. Says what it did.
    pub fn first(&mut self, p: BlockPos) -> String {
        let told = format!("({}, {}, {})", p.x, p.y, p.z);
        match self.kind {
            Kind::Cuboid => {
                self.points.resize(2, p);
                self.points[0] = p;
                format!("First position set to {told}")
            }
            Kind::Extend | Kind::Convex => {
                self.points = vec![p];
                format!("Started a new selection at {told}")
            }
            Kind::Polygon => {
                (self.points, self.y) = (vec![p], Some((p.y, p.y)));
                format!("Started a new polygon at {told}")
            }
            Kind::Ellipsoid | Kind::Sphere | Kind::Cylinder => {
                (self.points, self.radius, self.y) = (vec![p], [0.0; 3], Some((p.y, p.y)));
                format!("Center set to {told}")
            }
            Kind::Fuzzy => {
                self.points = vec![p];
                "Looking for everything connected".into()
            }
        }
    }

    /// Right click.
    pub fn second(&mut self, p: BlockPos) -> Result<String> {
        let told = format!("({}, {}, {})", p.x, p.y, p.z);
        if self.points.is_empty() && self.kind != Kind::Cuboid {
            return fail("Set the first position before this one");
        }
        Ok(match self.kind {
            Kind::Cuboid => {
                self.points.resize(2, p);
                self.points[1] = p;
                format!("Second position set to {told}")
            }
            Kind::Extend => {
                self.points.push(p);
                let (a, b) = self.corners();
                self.points = vec![a, b];
                format!("Extended to {told}")
            }
            Kind::Convex => {
                if self.points.len() >= 200 {
                    return fail("That are enough points");
                }
                self.points.push(p);
                format!("Added point {} at {told}", self.points.len())
            }
            Kind::Polygon => {
                if self.points.len() >= 200 {
                    return fail("That are enough points");
                }
                self.points.push(p);
                self.include_y(p.y);
                format!("Added point {} at {told}", self.points.len())
            }
            Kind::Ellipsoid => {
                let d = far(p, self.points[0]);
                self.radius = std::array::from_fn(|i| self.radius[i].max(d[i]));
                format!("Radius set to {}, {}, {}", self.radius[0], self.radius[1], self.radius[2])
            }
            Kind::Sphere => {
                let d = far(p, self.points[0]);
                self.radius = [d.iter().map(|v| v * v).sum::<f64>().sqrt().round(); 3];
                format!("Radius set to {}", self.radius[0])
            }
            Kind::Cylinder => {
                let d = far(p, self.points[0]);
                self.radius = [self.radius[0].max(d[0]), 0.0, self.radius[2].max(d[2])];
                self.include_y(p.y);
                format!("Radius set to {}, {}", self.radius[0], self.radius[2])
            }
            Kind::Fuzzy => self.first(p),
        })
    }

    /// Whether there is something in it.
    pub fn complete(&self) -> bool {
        match self.kind {
            Kind::Cuboid => self.points.len() == 2,
            Kind::Polygon => self.points.len() >= 3,
            _ => !self.points.is_empty(),
        }
    }

    pub fn corners(&self) -> (BlockPos, BlockPos) {
        let of = |f: fn(i32, i32) -> i32| {
            let all = self.points.iter().copied().map(arr);
            pos(all.reduce(|a, b| std::array::from_fn(|i| f(a[i], b[i]))).unwrap_or_default())
        };
        let (mut a, mut b) = (of(i32::min), of(i32::max));
        let r = self.radius.map(|r| r.floor() as i32);
        match self.kind {
            Kind::Ellipsoid | Kind::Sphere => (a, b) = (add(a, r.map(|r| -r)), add(b, r)),
            Kind::Cylinder => (a, b) = (add(a, [-r[0], 0, -r[2]]), add(b, [r[0], 0, r[2]])),
            _ => {}
        }
        if let (Kind::Cylinder | Kind::Polygon, Some((low, high))) = (self.kind, self.y) {
            (a.y, b.y) = (low, high);
        }
        (a, b)
    }

    pub fn region(&self) -> Result<Region> {
        if !self.complete() {
            return fail("Make a selection first");
        }
        let (a, b) = self.corners();
        let first = self.points[0];
        Ok(match self.kind {
            Kind::Cuboid | Kind::Extend => Region::Cuboid { from: a, to: b },
            Kind::Polygon => {
                Region::Polygon { corners: self.points.iter().map(|p| (p.x, p.z)).collect(), min_y: a.y, max_y: b.y }
            }
            Kind::Ellipsoid | Kind::Sphere => Region::Ellipsoid { center: first, radius: self.radius },
            Kind::Cylinder => {
                Region::Cylinder { center: first, radius: [self.radius[0], self.radius[2]], min_y: a.y, max_y: b.y }
            }
            Kind::Convex => Region::Convex { corners: self.points.clone() },
            Kind::Fuzzy => Region::Found,
        })
    }

    pub fn shift(&mut self, d: [i32; 3]) -> Result<()> {
        if self.kind == Kind::Fuzzy {
            return fail("This selection cannot be moved");
        }
        self.points.iter_mut().for_each(|p| *p = add(*p, d));
        self.y = self.y.map(|(a, b)| (a + d[1], b + d[1]));
        Ok(())
    }

    /// Move the lower corner by `low` and the upper one by `high`.
    pub fn grow(&mut self, low: [i32; 3], high: [i32; 3]) -> Result<()> {
        let (a, b) = self.corners();
        let (a, b) = (add(a, low), add(b, high));
        if a.x > b.x || a.y > b.y || a.z > b.z {
            return fail("Nothing would be left of the selection");
        }
        let flat = [low[0], low[2], high[0], high[2]] == [0; 4];
        match self.kind {
            Kind::Cuboid | Kind::Extend => {
                // Which corner was set first is remembered for the next click.
                let first = arr(self.points[0]);
                let old = arr(self.corners().0);
                let (a, b) = (arr(a), arr(b));
                let one = std::array::from_fn(|i| if first[i] == old[i] { a[i] } else { b[i] });
                let two = std::array::from_fn(|i| if first[i] == old[i] { b[i] } else { a[i] });
                self.points = vec![pos(one), pos(two)];
            }
            Kind::Polygon | Kind::Cylinder if flat => self.y = Some((a.y, b.y)),
            Kind::Cylinder => {
                let d = [(high[0] - low[0]) / 2, 0, (high[2] - low[2]) / 2];
                self.radius = std::array::from_fn(|i| (self.radius[i] + f64::from(d[i])).max(0.0));
                self.points[0] = add(self.points[0], [(high[0] + low[0]) / 2, 0, (high[2] + low[2]) / 2]);
                self.y = Some((a.y, b.y));
            }
            Kind::Ellipsoid | Kind::Sphere => {
                self.radius = std::array::from_fn(|i| (self.radius[i] + f64::from(high[i] - low[i]) / 2.0).max(0.0));
                self.points[0] = add(self.points[0], std::array::from_fn(|i| (high[i] + low[i]) / 2));
                self.kind = Kind::Ellipsoid;
            }
            _ => return fail("This selection can only be moved. //sel cuboid begins another"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_stay_where_they_are() {
        let p = BlockPos::new;
        let mut s = Selection::cuboid(Space::default(), p(5, 5, 5), p(0, 9, 0));
        s.grow([-1, 0, 0], [0, 2, 0]).unwrap();
        assert_eq!(s.corners(), (p(-1, 5, 0), p(5, 11, 5)));
        assert_eq!(s.points[0], p(5, 5, 5));
        assert!(s.grow([0, 7, 0], [0; 3]).is_err());
        s.shift([1, 1, 1]).unwrap();
        assert_eq!(s.points, [p(6, 6, 6), p(0, 12, 1)]);
    }

    #[test]
    fn every_kind_becomes_a_region() {
        let p = BlockPos::new;
        for (name, kind) in KINDS {
            let mut s = Selection::new(kind, Space::default());
            assert!(s.region().is_err(), "{name}");
            s.first(p(0, 0, 0));
            s.second(p(4, 3, 0)).unwrap();
            s.second(p(0, 0, 5)).unwrap();
            assert!(s.region().is_ok(), "{name}");
        }
    }
}
