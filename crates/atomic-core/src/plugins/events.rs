//! Where the game asks plugins, and tells them. Each function is cheap when nobody listens, and builds the event only
//! when somebody does.

use super::values;
use crate::tenant::{TenantInner, TenantRuntime};
use atomic_plugin_api::*;
use atomic_protocol::items::ItemStack;
use atomic_protocol::types::BlockPos;

/// Whether any plugin wants to hear of something.
pub fn listens(g: &TenantInner, kind: EventKind, phase: Phase) -> bool {
    g.plugins.as_ref().is_some_and(|c| c.hears(kind, phase))
}

fn hand(hand: u8) -> Hand {
    if hand == 0 { Hand::Main } else { Hand::Off }
}

impl TenantRuntime {
    fn asker(&self, g: &TenantInner, kind: EventKind, eid: i32) -> Option<Player> {
        listens(g, kind, Phase::Before).then(|| Self::plugin_player(g, eid)).flatten()
    }

    fn teller(&self, g: &TenantInner, kind: EventKind, eid: i32) -> Option<Player> {
        listens(g, kind, Phase::After).then(|| Self::plugin_player(g, eid)).flatten()
    }

    pub(crate) fn may_break(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, state: u16) -> bool {
        let Some(player) = self.asker(g, EventKind::BlockBreak, eid) else { return true };
        let (world, dimension) = (values::api_world(g.players[&eid].dimension), values::api_dimension(g.players[&eid].dimension));
        self.may_happen(g, BlockBreak { player, world, dimension, pos: values::api_pos(pos), block: values::block(state) }.into()).is_some()
    }

    pub(crate) fn broke(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, state: u16) {
        let Some(player) = self.teller(g, EventKind::BlockBreak, eid) else { return };
        let (world, dimension) = (values::api_world(g.players[&eid].dimension), values::api_dimension(g.players[&eid].dimension));
        self.happened(g, BlockBreak { player, world, dimension, pos: values::api_pos(pos), block: values::block(state) }.into());
    }

    pub(crate) fn may_place(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, state: u16, by: u8) -> bool {
        let Some(player) = self.asker(g, EventKind::BlockPlace, eid) else { return true };
        let (world, dimension) = (values::api_world(g.players[&eid].dimension), values::api_dimension(g.players[&eid].dimension));
        let event = BlockPlace { player, world, dimension, pos: values::api_pos(pos), block: values::block(state), hand: hand(by) };
        self.may_happen(g, event.into()).is_some()
    }

    pub(crate) fn placed(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, by: u8) {
        let Some(player) = self.teller(g, EventKind::BlockPlace, eid) else { return };
        let dim = g.players[&eid].dimension;
        let block = values::block(g.world_for_mut(dim).get_block(pos));
        let (world, dimension) = (values::api_world(dim), values::api_dimension(dim));
        self.happened(g, BlockPlace { player, world, dimension, pos: values::api_pos(pos), block, hand: hand(by) }.into());
    }

    fn block_use(&self, g: &mut TenantInner, player: Player, eid: i32, pos: BlockPos, by: u8, item: &ItemStack) -> Event {
        let dim = g.players[&eid].dimension;
        let block = values::block(g.world_for_mut(dim).get_block(pos));
        let (world, dimension) = (values::api_world(dim), values::api_dimension(dim));
        BlockUse { player, world, dimension, pos: values::api_pos(pos), block, hand: hand(by), item: values::item(item) }.into()
    }

    pub(crate) fn may_use_block(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, by: u8) -> bool {
        let Some(player) = self.asker(g, EventKind::BlockUse, eid) else { return true };
        let item = self.hand_item(g, eid, by);
        let event = self.block_use(g, player, eid, pos, by, &item);
        self.may_happen(g, event).is_some()
    }

    pub(crate) fn used_a_block(&self, g: &mut TenantInner, eid: i32, pos: BlockPos, by: u8, item: &ItemStack) {
        let Some(player) = self.teller(g, EventKind::BlockUse, eid) else { return };
        let event = self.block_use(g, player, eid, pos, by, item);
        self.happened(g, event);
    }

    pub(crate) fn may_use_item(&self, g: &mut TenantInner, eid: i32, by: u8) -> bool {
        let Some(player) = self.asker(g, EventKind::ItemUse, eid) else { return true };
        let Some(item) = values::item(&self.hand_item(g, eid, by)) else { return true };
        self.may_happen(g, ItemUse { player, hand: hand(by), item }.into()).is_some()
    }

    pub(crate) fn used_an_item(&self, g: &mut TenantInner, eid: i32, by: u8, item: &ItemStack) {
        let Some(player) = self.teller(g, EventKind::ItemUse, eid) else { return };
        let Some(item) = values::item(item) else { return };
        self.happened(g, ItemUse { player, hand: hand(by), item }.into());
    }

    pub(crate) fn may_drop(&self, g: &mut TenantInner, eid: i32, item: &ItemStack) -> bool {
        let Some(player) = self.asker(g, EventKind::ItemDrop, eid) else { return true };
        let Some(item) = values::item(item) else { return true };
        self.may_happen(g, ItemDrop { player, item }.into()).is_some()
    }

    pub(crate) fn dropped(&self, g: &mut TenantInner, eid: i32, item: &ItemStack) {
        let Some(player) = self.teller(g, EventKind::ItemDrop, eid) else { return };
        let Some(item) = values::item(item) else { return };
        self.happened(g, ItemDrop { player, item }.into());
    }

    /// Also no if a plugin has put something else into the hand meanwhile.
    pub(crate) fn may_consume(&self, g: &mut TenantInner, eid: i32, by: u8, stack: &ItemStack) -> bool {
        let Some(player) = self.asker(g, EventKind::ItemConsume, eid) else { return true };
        let Some(item) = values::item(stack) else { return true };
        self.may_happen(g, ItemConsume { player, hand: hand(by), item }.into()).is_some() && self.hand_item(g, eid, by) == *stack
    }

    pub(crate) fn has_consumed(&self, g: &mut TenantInner, eid: i32, by: u8, item: &ItemStack) {
        let Some(player) = self.teller(g, EventKind::ItemConsume, eid) else { return };
        let Some(item) = values::item(item) else { return };
        self.happened(g, ItemConsume { player, hand: hand(by), item }.into());
    }

    /// Also no if a plugin has put something else into the hand meanwhile.
    pub(crate) fn may_shoot(&self, g: &mut TenantInner, eid: i32, by: u8, stack: &ItemStack, power: f32) -> bool {
        let Some(player) = self.asker(g, EventKind::ItemShoot, eid) else { return true };
        let Some(item) = values::item(stack) else { return true };
        self.may_happen(g, ItemShoot { player, hand: hand(by), item, power }.into()).is_some() && self.hand_item(g, eid, by) == *stack
    }

    pub(crate) fn has_shot(&self, g: &mut TenantInner, eid: i32, by: u8, item: &ItemStack, power: f32) {
        let Some(player) = self.teller(g, EventKind::ItemShoot, eid) else { return };
        let Some(item) = values::item(item) else { return };
        self.happened(g, ItemShoot { player, hand: hand(by), item, power }.into());
    }

    pub(crate) fn may_use_entity(&self, g: &mut TenantInner, eid: i32, target: i32, by: u8) -> bool {
        let Some(player) = self.asker(g, EventKind::EntityUse, eid) else { return true };
        let Some(entity) = values::entity(g, target) else { return true };
        let item = values::item(&self.hand_item(g, eid, by));
        self.may_happen(g, EntityUse { player, entity, hand: hand(by), item }.into()).is_some()
    }

    pub(crate) fn may_attack(&self, g: &mut TenantInner, eid: i32, target: i32) -> bool {
        let Some(player) = self.asker(g, EventKind::EntityAttack, eid) else { return true };
        let Some(entity) = values::entity(g, target) else { return true };
        let item = values::item(&self.hand_item(g, eid, 0));
        self.may_happen(g, EntityAttack { player, entity, item }.into()).is_some()
    }

    pub(crate) fn entity_died(&self, g: &mut TenantInner, eid: i32, killer: Option<i32>) {
        if !listens(g, EventKind::EntityDeath, Phase::After) {
            return;
        }
        let Some(entity) = values::entity(g, eid) else { return };
        let killer = killer.and_then(|k| Self::plugin_player(g, k));
        self.happened(g, EntityDeath { entity, killer }.into());
    }

    /// The damage plugins leave of it, or `None` when it must not happen.
    pub(crate) fn may_hurt(&self, g: &mut TenantInner, eid: i32, amount: f32, cause: &str, by: Option<i32>) -> Option<f32> {
        let Some(player) = self.asker(g, EventKind::PlayerDamage, eid) else { return Some(amount) };
        let attacker = by.and_then(|a| values::entity(g, a));
        let event = PlayerDamage { player, amount, cause: format!("minecraft:{cause}"), attacker };
        match self.may_happen(g, event.into())? {
            Event::PlayerDamage(e) if e.amount.is_finite() => Some(e.amount.max(0.0)),
            _ => Some(amount),
        }
    }

    pub(crate) fn hurt(&self, g: &mut TenantInner, eid: i32, amount: f32, cause: &str, by: Option<i32>) {
        let Some(player) = self.teller(g, EventKind::PlayerDamage, eid) else { return };
        let attacker = by.and_then(|a| values::entity(g, a));
        self.happened(g, PlayerDamage { player, amount, cause: format!("minecraft:{cause}"), attacker }.into());
    }

    /// Whether somebody whose health is gone dies of it. If a plugin says no, they have half a heart again.
    pub(crate) fn may_die(&self, g: &mut TenantInner, eid: i32, cause: &str, by: Option<i32>) -> bool {
        let Some(player) = self.asker(g, EventKind::PlayerDeath, eid) else { return true };
        let attacker = by.and_then(|a| values::entity(g, a));
        let dies = self.may_happen(g, PlayerDeath { player, cause: format!("minecraft:{cause}"), attacker }.into()).is_some();
        if let Some(p) = g.players.get_mut(&eid).filter(|_| !dies) {
            (p.vitals.is_dead, p.vitals.health) = (false, 1.0);
        }
        dies
    }

    pub(crate) fn player_died(&self, g: &mut TenantInner, eid: i32, cause: &str, by: Option<i32>) {
        let Some(player) = self.teller(g, EventKind::PlayerDeath, eid) else { return };
        let attacker = by.and_then(|a| values::entity(g, a));
        self.happened(g, PlayerDeath { player, cause: format!("minecraft:{cause}"), attacker }.into());
    }

    pub(crate) fn respawned(&self, g: &mut TenantInner, eid: i32) {
        let Some(player) = self.teller(g, EventKind::PlayerRespawn, eid) else { return };
        self.happened(g, PlayerRespawn { player }.into());
    }

    pub(crate) fn player_joined(&self, g: &mut TenantInner, eid: i32, first_time: bool, from: Option<String>) {
        let Some(player) = self.teller(g, EventKind::PlayerJoin, eid) else { return };
        self.happened(g, PlayerJoin { player, first_time, from }.into());
    }

    pub(crate) fn player_left(&self, g: &mut TenantInner, player: Player, to: Option<String>) {
        self.figures_forget(g, player.id.0);
        if listens(g, EventKind::PlayerLeave, Phase::After) {
            self.happened(g, PlayerLeave { player, to }.into());
        }
    }

    /// What is said in the end, if anything.
    pub(crate) fn may_chat(&self, g: &mut TenantInner, eid: i32, message: &str) -> Option<String> {
        let Some(player) = self.asker(g, EventKind::Chat, eid) else { return Some(message.into()) };
        match self.may_happen(g, Chat { player, message: message.into() }.into())? {
            Event::Chat(e) => Some(e.message.chars().filter(|c| *c >= ' ' && *c != '\u{7f}').take(256).collect()),
            _ => None,
        }
    }

    pub(crate) fn chatted(&self, g: &mut TenantInner, eid: i32, message: &str) {
        let Some(player) = self.teller(g, EventKind::Chat, eid) else { return };
        self.happened(g, Chat { player, message: message.into() }.into());
    }

    pub(crate) fn may_command(&self, g: &mut TenantInner, eid: i32, line: &str) -> bool {
        let Some(player) = self.asker(g, EventKind::PlayerCommand, eid) else { return true };
        self.may_happen(g, PlayerCommand { player, line: line.into() }.into()).is_some()
    }

    /// Take out of an explosion what plugins want to keep.
    pub(crate) fn may_blow_up(
        &self, g: &mut TenantInner, dim: atomic_world::Dimension, at: [f64; 3], blocks: Vec<BlockPos>, source: Option<i32>,
    ) -> Vec<BlockPos> {
        if blocks.is_empty() || !listens(g, EventKind::Explosion, Phase::Before) {
            return blocks;
        }
        let source = source.and_then(|s| values::entity(g, s));
        let all = blocks.iter().map(|p| values::api_pos(*p)).collect();
        let event = Explosion { world: values::api_world(dim), dimension: values::api_dimension(dim), x: at[0], y: at[1], z: at[2], blocks: all, source };
        match self.may_happen(g, event.into()) {
            Some(Event::Explosion(e)) => {
                let keep: rustc_hash::FxHashSet<(i32, i32, i32)> = e.blocks.iter().map(|p| (p.x, p.y, p.z)).collect();
                blocks.into_iter().filter(|p| keep.contains(&(p.x, p.y, p.z))).collect()
            }
            _ => Vec::new(),
        }
    }
}
