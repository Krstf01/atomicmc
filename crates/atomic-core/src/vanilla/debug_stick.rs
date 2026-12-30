//! The debug stick (`DebugStickItem`): changes the state of a block, one property at a time.

use super::nbt::{parse_snbt, to_snbt, Compound, Tag};
use crate::permissions::GAME_MASTER;
use crate::tenant::{TenantInner, TenantRuntime};
use atomic_data::block_state::{block_properties, get_property, with_property};
use atomic_protocol::packets::encode_system_chat_text;
use atomic_protocol::text::Text;
use atomic_protocol::types::BlockPos;
use atomic_world::section::SectionInterner;
use atomic_world::Dimension;

/// Which property of each block the stick is set to.
const STATE: &str = "debug_stick_state";

/// `Util.findNextInIterable`, `findPreviousInIterable`: the one beside `now`, or the first.
fn beside<T: Copy + PartialEq>(all: &[T], now: Option<T>, back: bool) -> T {
    match now.and_then(|n| all.iter().position(|v| *v == n)) {
        Some(i) => all[(i + if back { all.len() - 1 } else { 1 }) % all.len()],
        None => all[0],
    }
}

impl TenantRuntime {
    /// `DebugStickItem.handleInteraction`: `cycles` changes the block, otherwise the next property is chosen.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn debug_stick(&self, g: &mut TenantInner, eid: i32, hand: u8, dim: Dimension, pos: BlockPos, cycles: bool, interner: &SectionInterner) -> bool {
        let Some(p) = g.players.get(&eid) else { return false };
        let back = p.vitals.is_sneaking;
        if p.gamemode != 1 || !g.allows(eid, GAME_MASTER) {
            return false;
        }
        let st = g.world_for_mut(dim).get_block(pos);
        let block = format!("minecraft:{}", atomic_data::block_def_for_state(st).name);
        let names: Vec<&str> = block_properties(atomic_data::state_to_block_id(st)).map(|p| p.name).collect();
        let tell = |g: &TenantInner, what: &str, args: Vec<Text>| {
            if let Some(p) = g.players.get(&eid) {
                let t = Text::tr(format!("item.minecraft.debug_stick.{what}"), args);
                let _ = p.tx.try_send(encode_system_chat_text(&t, true, self.compression()));
            }
        };
        if names.is_empty() {
            tell(g, "empty", vec![Text::lit(block)]);
            return false;
        }
        let mut stick = self.hand_item(g, eid, hand);
        let mut state = stick.component(STATE).and_then(|s| parse_snbt(&s).ok()).and_then(|t| t.as_compound().cloned()).unwrap_or_else(Compound::new);
        let chosen = state.get(&block).and_then(Tag::as_str).and_then(|n| names.iter().copied().find(|m| *m == n));
        if cycles {
            let name = chosen.unwrap_or(names[0]);
            let Some(def) = block_properties(atomic_data::state_to_block_id(st)).find(|p| p.name == name) else { return false };
            let value = beside(def.values, get_property(st, name), back);
            if let Some(new) = with_property(st, name, value) {
                self.set_state(g, dim, interner, pos, new, 18);
            }
            tell(g, "update", vec![Text::lit(name), Text::lit(value)]);
        } else {
            let name = beside(&names, chosen, back);
            state.put(&block, Tag::String(name.to_string()));
            stick.set_component(STATE, &to_snbt(&Tag::Compound(state)));
            self.set_hand_item(g, eid, hand, stick);
            tell(g, "select", vec![Text::lit(name), Text::lit(get_property(st, name).unwrap_or_default())]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::beside;

    #[test]
    fn values_go_round_in_both_directions() {
        let all = ["a", "b", "c"];
        assert_eq!(beside(&all, Some("c"), false), "a");
        assert_eq!(beside(&all, Some("a"), true), "c");
        assert_eq!(beside(&all, None, true), "a");
    }
}
