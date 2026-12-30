//! Compasses that point to a lodestone (`CompassItem`, `LodestoneTracker`).

use super::nbt::{parse_snbt, to_snbt, Compound, Tag};
use crate::tenant::{TenantInner, TenantRuntime};
use atomic_protocol::items::ItemStack;
use atomic_protocol::types::BlockPos;
use atomic_world::{ChunkPos, Dimension};

const TRACKER: &str = "lodestone_tracker";

/// The value of the component for a lodestone.
fn tracker(dim: Dimension, pos: BlockPos) -> String {
    let mut target = Compound::new();
    target.put("pos", Tag::IntArray(vec![pos.x, pos.y, pos.z]));
    target.put("dimension", Tag::String(dim.registry_name().to_string()));
    let mut c = Compound::new();
    c.put("target", Tag::Compound(target));
    to_snbt(&Tag::Compound(c))
}

/// The lodestone a compass watches. None when it points nowhere, or stays as it is (`tracked:0b`).
fn watched(s: &ItemStack) -> Option<(Dimension, BlockPos)> {
    let t = parse_snbt(&s.component(TRACKER)?).ok()?;
    let t = t.as_compound()?;
    if t.get("tracked").and_then(Tag::as_f64) == Some(0.0) {
        return None;
    }
    let target = t.get("target")?.as_compound()?;
    let at: Vec<i32> = match target.get("pos")? {
        Tag::IntArray(l) => l.clone(),
        Tag::List(l) => l.iter().filter_map(Tag::as_f64).map(|v| v as i32).collect(),
        _ => return None,
    };
    let [x, y, z] = at[..] else { return None };
    Some((Dimension::from_name(target.get("dimension")?.as_str()?)?, BlockPos::new(x, y, z)))
}

impl TenantRuntime {
    /// `CompassItem.useOn` with a lodestone.
    pub(crate) fn lock_compass(&self, g: &mut TenantInner, eid: i32, hand: u8, dim: Dimension, pos: BlockPos) {
        let at = (pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
        g.play_sound(dim, at, "item.lodestone_compass.lock", 7, 1.0, 1.0, None, self.compression());
        let held = self.hand_item(g, eid, hand);
        let mut locked = ItemStack { count: 1, ..held };
        locked.set_component(TRACKER, &tracker(dim, pos));
        if held.count == 1 && g.players.get(&eid).is_some_and(|p| p.gamemode != 1) {
            self.set_hand_item(g, eid, hand, locked);
        } else {
            self.consume_hand(g, eid, hand);
            self.give_or_drop(g, eid, locked);
        }
    }

    /// `CompassItem.inventoryTick`: compasses forget a lodestone that is gone, once its chunk is there to tell.
    pub(crate) fn tick_compasses(&self, g: &mut TenantInner) {
        static COMPASS: std::sync::LazyLock<i32> = std::sync::LazyLock::new(|| atomic_data::item_id_by_name("compass").map_or(-1, i32::from));
        let compass = *COMPASS;
        let mut lost = Vec::new();
        for (eid, p) in &g.players {
            for (i, s) in p.inventory.slots.iter().enumerate().skip(5).filter(|(_, s)| s.item_id == compass && !s.is_empty()) {
                let Some((dim, pos)) = watched(s).filter(|w| w.0 == p.dimension) else { continue };
                let chunk = ChunkPos::from_block(pos.x, pos.z);
                let there = pos.y >= dim.min_y() && pos.y <= dim.max_y();
                let gone = !there
                    || g.chunk_loaded(dim, chunk)
                        && g.world_for(dim).is_some_and(|w| {
                            w.is_ready(chunk) && atomic_data::block_def_for_state(w.get_block(pos)).name != "lodestone"
                        });
                if gone {
                    lost.push((*eid, i, *s));
                }
            }
        }
        for (eid, i, mut s) in lost {
            s.set_component(TRACKER, "{}");
            self.set_inv_slot(g, eid, i, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compass(value: &str) -> ItemStack {
        let mut s = ItemStack::new(atomic_data::item_id_by_name("compass").unwrap() as i32, 1);
        s.set_component(TRACKER, value);
        s
    }

    #[test]
    fn a_compass_knows_its_lodestone() {
        let pos = BlockPos::new(-7, 64, 3000);
        assert_eq!(watched(&compass(&tracker(Dimension::THE_NETHER, pos))), Some((Dimension::THE_NETHER, pos)));
    }

    #[test]
    fn some_compasses_watch_nothing() {
        for value in ["{}", "{tracked:0b,target:{pos:[I;1,2,3],dimension:\"minecraft:overworld\"}}", "{target:{pos:[I;1,2],dimension:\"minecraft:overworld\"}}"] {
            assert_eq!(watched(&compass(value)), None, "{value}");
        }
    }
}
