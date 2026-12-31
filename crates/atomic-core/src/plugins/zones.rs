//! Boxes of blocks plugins watch, so that they do not have to ask everybody where they are in every tick.

use super::copies::Later;
use super::serve::invalid;
use crate::tenant::{TenantInner, TenantRuntime};
use atomic_plugin_api::{Call, Error};
use atomic_protocol::types::BlockPos;
use atomic_world::{Dimension, World};

/// Zones of all plugins in one Instance.
const LIMIT: usize = 10_000;

pub struct Zone {
    pub id: u64,
    pub plugin: usize,
    dim: Dimension,
    /// The lowest corner, and the one beyond the highest block.
    from: [f64; 3],
    to: [f64; 3],
    /// Players who are inside, as the plugin knows it.
    inside: Vec<i32>,
}

impl Zone {
    fn has(&self, p: [f64; 3]) -> bool {
        (0..3).all(|i| self.from[i] <= p[i] && p[i] < self.to[i])
    }

    /// Whether the way between two places leads through it.
    fn is_on_the_way(&self, a: [f64; 3], b: [f64; 3]) -> bool {
        let (mut enter, mut leave) = (0.0f64, 1.0f64);
        for i in 0..3 {
            let d = b[i] - a[i];
            if d == 0.0 {
                if a[i] < self.from[i] || a[i] >= self.to[i] {
                    return false;
                }
                continue;
            }
            let (s, t) = ((self.from[i] - a[i]) / d, (self.to[i] - a[i]) / d);
            (enter, leave) = (enter.max(s.min(t)), leave.min(s.max(t)));
        }
        enter < leave
    }
}

impl TenantInner {
    pub(super) fn watch_zone(&mut self, plugin: usize, dim: Dimension, a: BlockPos, b: BlockPos) -> Result<u64, Error> {
        let c = self.plugins.as_mut().expect("a plugin is running");
        if c.zones.len() >= LIMIT {
            return Err(invalid(format!("The plugins of an Instance can watch {LIMIT} zones")));
        }
        if c.zones.is_empty() {
            // Nobody has looked at this for a long time.
            self.players.values_mut().for_each(|p| p.moves.came_from = None);
        }
        let id = c.number();
        let (a, b) = ([a.x, a.y, a.z], [b.x, b.y, b.z]);
        let from = std::array::from_fn(|i| f64::from(a[i].min(b[i])));
        let to = std::array::from_fn(|i| f64::from(a[i].max(b[i])) + 1.0);
        c.zones.push(Zone { id, plugin, dim, from, to, inside: Vec::new() });
        Ok(id)
    }

    pub(super) fn unwatch_zone(&mut self, plugin: usize, id: u64) {
        if let Some(c) = &mut self.plugins {
            c.zones.retain(|z| z.id != id || z.plugin != plugin);
        }
    }

    /// The plugin stopped.
    pub(super) fn end_zones_of(&mut self, plugin: usize) {
        if let Some(c) = &mut self.plugins {
            c.zones.retain(|z| z.plugin != plugin);
        }
    }

    pub(crate) fn end_zones_in(&mut self, world: World) {
        if let Some(c) = &mut self.plugins {
            c.zones.retain(|z| z.dim.world != world);
        }
    }
}

impl TenantRuntime {
    /// Find out who crossed a border since the last tick, and tell the plugins before anything else.
    pub(super) fn tick_zones(&self, g: &mut TenantInner) {
        let TenantInner { plugins: Some(c), players, .. } = g else { return };
        if c.zones.is_empty() {
            return;
        }
        let mut news = Vec::new();
        for z in &mut c.zones {
            // Who left the Instance is a matter of `PlayerLeave`.
            z.inside.retain(|eid| players.contains_key(eid));
            for (eid, p) in players.iter() {
                let at = [p.x, p.y, p.z];
                let known = z.inside.iter().position(|i| i == eid);
                let here = p.dimension == z.dim;
                let now = here && z.has(at);
                let mut tell = |inside| news.push((z.plugin, Call::ZoneCrossed { zone: z.id, player: super::values::player(p), inside }));
                match known {
                    None if now => {
                        z.inside.push(*eid);
                        tell(true);
                    }
                    Some(i) if !now => {
                        z.inside.swap_remove(i);
                        tell(false);
                    }
                    None if here && p.moves.came_from.is_some_and(|from| z.is_on_the_way(from, at)) => {
                        tell(true);
                        tell(false);
                    }
                    _ => {}
                }
            }
        }
        players.values_mut().for_each(|p| p.moves.came_from = None);
        c.later.extend(news.into_iter().map(|(plugin, call)| Later::One(plugin, call)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_falls_through_is_noticed() {
        let z = Zone { id: 1, plugin: 0, dim: Dimension::OVERWORLD, from: [0.0, 10.0, 0.0], to: [2.0, 11.0, 2.0], inside: Vec::new() };
        assert!(z.has([0.0, 10.0, 1.9]) && !z.has([2.0, 10.0, 1.0]) && !z.has([1.0, 11.0, 1.0]));
        assert!(z.is_on_the_way([1.0, 14.0, 1.0], [1.0, 8.0, 1.0]), "straight down");
        assert!(z.is_on_the_way([-1.0, 12.0, 1.0], [3.0, 9.0, 1.0]), "at an angle");
        assert!(!z.is_on_the_way([3.0, 14.0, 1.0], [3.0, 8.0, 1.0]), "beside it");
        assert!(!z.is_on_the_way([1.0, 14.0, 1.0], [1.0, 12.0, 1.0]), "not yet there");
        assert!(!z.is_on_the_way([-1.0, 10.5, 1.0], [1.0, 14.0, 1.0]), "over it");
    }
}
