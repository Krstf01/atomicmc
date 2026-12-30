//! Does what plugins ask for while they run in the game.

use super::engine::Desk;
use super::{Letter, Map, Plugin, Return, Sidebar, gone, values};
use crate::messages::Message;
use crate::permissions::Place;
use crate::tenant::{ConnectedPlayer, TenantInner, TenantRuntime, TransferRequest};
use crate::vanilla::args::Source;
use crate::worlds::config::{TYPES, WorldConfig};
use crate::worlds::make::{New, Tell};
use atomic_plugin_api::{
    Area, CommandResult, Dimension, Error, ErrorCode, InstanceInfo, Item, Level, Located, PlayerId, PlayerInfo, Registry, Request, Scope, Stats,
    Target, TransferError, WorldSource,
};
use atomic_world::World;
use atomic_world::physics::ClipFluid;
use atomic_protocol::ids::play_cb;
use atomic_protocol::packets::encode_system_chat_text;
use atomic_protocol::types::{BlockPos, build_packet};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Blocks one request may touch.
const AREA_LIMIT: i64 = 32_768;
/// Jobs of one plugin in one Instance that may be under way.
const JOB_LIMIT: usize = 8;

/// The desk of a plugin that runs in the game.
pub(super) struct InWorld<'a> {
    pub rt: &'a TenantRuntime,
    pub g: &'a mut TenantInner,
    pub plugin: usize,
}

type Answer = Result<Value, Error>;

pub(super) fn ok(value: impl Serialize) -> Answer {
    Ok(serde_json::to_value(value)?)
}

pub(super) fn invalid(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::Invalid, message)
}

pub(super) fn unavailable(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::Unavailable, message)
}

fn left() -> Error {
    gone("The player is not in this Instance")
}

pub(super) fn log(plugin: &Plugin, place: &Place, level: Level, message: &str) {
    let (name, place) = (&plugin.config.name, place.address());
    match level {
        Level::Error => tracing::error!(instance = place, "[{name}] {message}"),
        Level::Warn => tracing::warn!(instance = place, "[{name}] {message}"),
        Level::Info => tracing::info!(instance = place, "[{name}] {message}"),
        Level::Debug => tracing::debug!(instance = place, "[{name}] {message}"),
    }
}

/// Instances a plugin may look at from outside.
fn within<'a>(plugin: &'a Plugin, map: &'a Map) -> Result<impl Iterator<Item = &'a Arc<Place>>, Error> {
    if plugin.config.scope == Scope::Instance {
        let message = "A plugin of an Instance cannot look beyond it. Install it on the Service or the Network for that";
        return Err(Error::new(ErrorCode::Forbidden, message));
    }
    Ok(map.places.iter().filter(|p| plugin.config.may_see(p)))
}

/// Requests that are answered alike in the game and in the background. `map` is there when plugins are tried out for
/// Services and Instances that do not exist yet.
pub(super) fn anywhere(
    plugin: &Plugin, layout: &crate::layout::Layout, map: Option<&Map>, place: &Place, request: &Request,
) -> Option<Answer> {
    let map = || map.cloned().unwrap_or_else(|| layout.map());
    Some(match request {
        Request::Log { level, message } => {
            log(plugin, place, *level, message);
            ok(())
        }
        Request::Names { of } => ok(names(*of)),
        Request::Now => ok(crate::vanilla::server_state::now_ms()),
        Request::Usage => crate::usage::now().map_or_else(|| Err(unavailable("The server cannot measure this on its system")), ok),
        Request::StorageGet { keys } => ok(plugin.storage.get(keys)),
        Request::StorageList { prefix, after, limit } => {
            ok(plugin.storage.list(prefix, after.as_deref(), (*limit as usize).min(10_000)))
        }
        Request::Instances => {
            let map = map();
            let one = |p: &Arc<Place>| {
                let room = layout.plugins.room(&p.id);
                InstanceInfo {
                    service: p.service.clone(),
                    instance: p.instance.clone(),
                    players: room.as_ref().map_or(0, |r| r.players.lock().len() as u32),
                    max_players: map.structure.instance(&p.id).map_or(0, |i| u32::from(i.max_players)),
                    awake: room.is_some(),
                }
            };
            within(plugin, &map).and_then(|places| ok(places.map(one).collect::<Vec<_>>()))
        }
        Request::NetworkPlayers => within(plugin, &map()).and_then(|places| {
            let rooms = places.filter_map(|p| layout.plugins.room(&p.id));
            let everybody = rooms.flat_map(|room| {
                let instance = room.place().address();
                let one = |(id, name): &(uuid::Uuid, String)| Located {
                    player: atomic_plugin_api::Player { id: PlayerId(*id), name: name.clone() },
                    instance: instance.clone(),
                };
                room.players.lock().iter().map(one).collect::<Vec<_>>()
            });
            ok(everybody.collect::<Vec<_>>())
        }),
        _ => return None,
    })
}

impl InWorld<'_> {
    fn plugin(&self) -> Arc<Plugin> {
        self.g.plugins.as_ref().expect("a plugin is running").installed[self.plugin].plugin.clone()
    }

    fn eid(&self, player: PlayerId) -> Result<i32, Error> {
        self.g.players.values().find(|p| p.uuid == player.0).map(|p| p.entity_id).ok_or_else(left)
    }

    fn player(&mut self, player: PlayerId) -> Result<&mut ConnectedPlayer, Error> {
        self.g.players.values_mut().find(|p| p.uuid == player.0).ok_or_else(left)
    }

    fn send(&self, player: PlayerId, packet: bytes::Bytes) -> Answer {
        let p = self.g.players.values().find(|p| p.uuid == player.0).ok_or_else(left)?;
        let _ = p.tx.try_send(packet);
        ok(())
    }

    /// An operation of this plugin, and where its result goes.
    fn operation(&mut self) -> Result<(u64, Return), Error> {
        let home = self.rt.home.as_ref().ok_or_else(|| unavailable("There is no Network"))?;
        let c = self.g.plugins.as_mut().expect("a plugin is running");
        let op = c.number();
        let plugin = &c.installed[self.plugin].plugin;
        Ok((op, Return { room: Arc::downgrade(&home.room), plugin: plugin.config.name.clone(), number: plugin.number, op }))
    }

    fn transfer(&mut self, player: PlayerId, destination: &str) -> Answer {
        let eid = self.eid(player)?;
        let (op, back) = self.operation()?;
        let refuse = |back: Return, why: TransferError| back.send(Err(refused(why)));
        let destination = destination.to_ascii_lowercase();
        let config = &self.plugin().config;
        let home = self.rt.home.as_ref().expect("checked by operation");
        let listed = |d: &str| config.transfers.iter().any(|t| t == d || d.split_once('/').is_some_and(|(service, _)| t == service));
        let own = |d: &str| config.scope == Scope::Service && d.split('/').next() == config.service.as_deref();
        if !home.layout.network {
            refuse(back, TransferError::Unavailable);
        } else if config.scope != Scope::Network && !own(&destination) && !listed(&destination) {
            refuse(back, TransferError::Forbidden);
        } else {
            let p = &self.g.players[&eid];
            p.request_transfer(TransferRequest { destination, answer: Some(back), closing: false });
        }
        ok(op)
    }

    fn area(&self, from: atomic_plugin_api::BlockPos, to: atomic_plugin_api::BlockPos) -> Result<(BlockPos, BlockPos), Error> {
        let (a, b) = (values::pos(from), values::pos(to));
        let (from, to) = (
            BlockPos::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            BlockPos::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        );
        let size = |a: i32, b: i32| i64::from(b) - i64::from(a) + 1;
        let (x, y, z) = (size(from.x, to.x), size(from.y, to.y), size(from.z, to.z));
        if x.max(y).max(z) > AREA_LIMIT || x * y * z > AREA_LIMIT {
            return Err(invalid(format!("That is more than {AREA_LIMIT} blocks")));
        }
        Ok((from, to))
    }

    fn set_blocks(&mut self, dim: atomic_world::Dimension, blocks: impl IntoIterator<Item = (BlockPos, u16)>) -> u32 {
        let tick = self.rt.game_time.load(Ordering::Relaxed);
        let interner = self.rt.interner.clone();
        let mut changed = Vec::new();
        for (pos, state) in blocks {
            if !(dim.min_y()..=dim.max_y()).contains(&pos.y) {
                continue;
            }
            if let Some(old) = self.rt.place_block_raw_locked(self.g, dim, pos, state, None, &interner) {
                if old != state {
                    changed.push((pos, old, state));
                }
            }
        }
        // Neighbours only react once everything stands, as with /fill.
        for (pos, old, state) in &changed {
            self.rt.finish_block_change_locked(self.g, dim, *pos, *old, *state, tick, &interner);
        }
        changed.len() as u32
    }

    /// A World beside the first one.
    fn open_world(&self, world: atomic_plugin_api::World) -> Result<(Arc<crate::tenant::Home>, World), Error> {
        let own = World::named(world.name());
        if own.is_first() {
            return Err(invalid("The first World is always there as it is"));
        }
        if !self.g.worlds.has(own) {
            return Err(gone(&format!("There is no World {world}")));
        }
        Ok((self.rt.home.clone().ok_or_else(|| unavailable("There is no Network"))?, own))
    }

    fn make_world(&mut self, world: atomic_plugin_api::World, from: WorldSource) -> Answer {
        let home = self.rt.home.clone().ok_or_else(|| unavailable("There is no Network"))?;
        let from = match from {
            WorldSource::Terrain { kind, seed } => {
                let mut config = WorldConfig::of_type(&kind).ok_or_else(|| invalid(format!("There is no type {kind}. There are {}", TYPES.join(", "))))?;
                config.seed = seed.unwrap_or_else(rand::random) as u64;
                Ok(New::Terrain(config))
            }
            WorldSource::Schematic { file } => Ok(New::Schematic(file)),
            WorldSource::World { world } => Err(values::dimension(self.g, world, Dimension::Overworld)?.world),
        };
        let (op, back) = self.operation()?;
        let plugin = self.plugin().config.name.clone();
        let say = Arc::new(move |line: Message| tracing::info!("{plugin}: {}", line.plain()));
        let done = Box::new(move |result: Result<atomic_plugin_api::WorldInfo, String>| {
            back.send(result.map_err(failed).and_then(|info| serde_json::to_value(info).map_err(|e| failed(e.to_string()))));
        });
        let how = Tell { say, done: Some(done) };
        match from {
            Ok(new) => self.rt.make_world(&home, world.name(), new, how),
            Err(source) => self.rt.clone_world(self.g, &home, source, world.name(), how),
        }
        .map_err(|why| failed(why.plain()))?;
        ok(op)
    }

    fn run_command(&mut self, line: &str) -> Answer {
        let name = self.plugin().config.name.clone();
        ok(self.rt.run_command_as(self.g, &name, line))
    }

    fn take(&mut self, player: PlayerId, item: &Item, all_or_nothing: bool) -> Answer {
        values::stack(item)?;
        let p = self.player(player)?;
        let slots = || (36..=45).chain(9..=35);
        let there: u32 = slots().map(|i| p.inventory.slots[i]).filter(|s| values::means(item, s)).map(|s| u32::from(s.count)).sum();
        if all_or_nothing && there < item.count {
            return ok(0);
        }
        let mut left = item.count;
        for i in slots() {
            let slot = &mut p.inventory.slots[i];
            if left > 0 && values::means(item, slot) {
                let n = left.min(u32::from(slot.count));
                slot.count -= n as u8;
                left -= n;
                if slot.count == 0 {
                    *slot = atomic_protocol::items::ItemStack::EMPTY;
                }
            }
        }
        self.g.survival_dirty = true;
        ok(item.count - left)
    }

    fn act(&mut self, request: Request) -> Answer {
        let comp = self.rt.compression;
        if self.g.plugins.as_ref().is_some_and(|c| c.deciding) && changes_the_game(&request) {
            return Err(unavailable(
                "The game cannot be changed while damage or an explosion is being decided. \
                 Do it a tick later: spawn(async { wait(1).await; ... })",
            ));
        }
        if crate::scene::figures::is_one(&request) {
            let plugin = self.plugin();
            return self.rt.figure_request(self.g, self.plugin, &plugin.config.name, request);
        }
        match request {
            Request::Stats => ok(self.rt.stats(self.g)),
            Request::Timings => {
                let latest = self.rt.home.as_ref().and_then(|home| home.watch.latest());
                ok(latest.ok_or_else(|| Error::new(ErrorCode::Unavailable, "Nothing was measured yet. Ask again in the next tick"))?)
            }
            Request::Spawn => ok(values::api_pos(self.g.spawn_point(atomic_world::Dimension::OVERWORLD))),
            Request::Players => ok(self.g.players.values().map(values::player).collect::<Vec<_>>()),
            Request::Player { player } => {
                let eid = self.eid(player)?;
                ok(self.rt.describe_player(self.g, eid))
            }
            Request::FindPlayer { name } => {
                ok(self.g.players.values().find(|p| p.username.eq_ignore_ascii_case(&name)).map(values::player))
            }
            Request::Tell { player: Some(player), text } => {
                self.send(player, encode_system_chat_text(&values::text(&text), false, comp))
            }
            Request::Tell { player: None, text } => {
                let packet = encode_system_chat_text(&values::text(&text), false, comp);
                for p in self.g.players.values() {
                    let _ = p.tx.try_send(packet.clone());
                }
                ok(())
            }
            Request::ActionBar { player, text } => self.send(player, encode_system_chat_text(&values::text(&text), true, comp)),
            Request::Title { player, title, subtitle, fade_in, stay, fade_out } => {
                let (title, subtitle) = (values::text(&title), values::text(&subtitle));
                self.send(player, build_packet(play_cb::SET_TITLES_ANIMATION, comp, |w| {
                    [fade_in, stay, fade_out].iter().for_each(|v| w.write_i32(*v));
                }))?;
                self.send(player, build_packet(play_cb::SET_SUBTITLE_TEXT, comp, |w| subtitle.write_nbt(w)))?;
                self.send(player, build_packet(play_cb::SET_TITLE_TEXT, comp, |w| title.write_nbt(w)))
            }
            Request::Sound { player, sound, volume, pitch } => {
                let name = sound.trim_start_matches("minecraft:");
                let id = atomic_data::sound_event_id(name).ok_or_else(|| invalid(format!("There is no sound {sound}")))?;
                let seed = self.g.meta.world_age;
                let p = self.player(player)?;
                let packet = atomic_protocol::packets::encode_sound(id, 0, (p.x, p.y, p.z), volume, pitch, seed, comp);
                self.send(player, packet)
            }
            Request::Teleport { player, to } => {
                let eid = self.eid(player)?;
                if ![to.x, to.y, to.z].iter().all(|v| v.is_finite() && v.abs() < 3.0e7) || !to.yaw.is_finite() || !to.pitch.is_finite() {
                    return Err(invalid("That place is outside the world"));
                }
                let (dim, rot) = (values::dimension(self.g, to.world, to.dimension)?, (to.yaw, to.pitch.clamp(-90.0, 90.0)));
                self.rt.stop_riding(self.g, eid);
                let p = self.player(player)?;
                if p.dimension == dim {
                    crate::vanilla::player_move::send_teleport(p, [to.x, to.y, to.z], rot, 0, comp);
                    self.rt.follow_player(self.g, eid);
                } else {
                    self.rt.change_dimension(self.g, eid, dim, [to.x, to.y, to.z], rot, 0);
                }
                ok(())
            }
            Request::Kick { player, reason } => {
                let reason = values::text(&reason);
                let p = self.g.players.values().find(|p| p.uuid == player.0).ok_or_else(left)?;
                self.rt.disconnect_player(p, &reason);
                ok(())
            }
            Request::SetGameMode { player, mode } => {
                let eid = self.eid(player)?;
                self.rt.set_gamemode(self.g, eid, mode as u8);
                ok(())
            }
            Request::SetHealth { player, health } => {
                let eid = self.eid(player)?;
                if !health.is_finite() {
                    return Err(invalid("Health is a number"));
                }
                if health <= 0.0 {
                    self.rt.kill_player(self.g, eid);
                } else {
                    let p = self.player(player)?;
                    let most = crate::vanilla::living::player_attribute(p, "max_health") as f32;
                    if !p.vitals.is_dead {
                        p.vitals.health = health.min(most);
                    }
                }
                ok(())
            }
            Request::SetFood { player, food } => {
                self.player(player)?.vitals.food = food.clamp(0, 20);
                ok(())
            }
            Request::HasPermission { player, permission } => {
                let eid = self.eid(player)?;
                ok(self.g.allows(eid, &permission))
            }
            Request::Inventory { player } => {
                let p = self.player(player)?;
                ok((0..=40).filter_map(values::slot).map(|i| values::item(&p.inventory.slots[i])).collect::<Vec<_>>())
            }
            Request::SetSlot { player, slot, item } => {
                let place = values::slot(slot).ok_or_else(|| invalid(format!("There is no slot {slot}. They go from 0 to 40")))?;
                let stack = match &item {
                    None => atomic_protocol::items::ItemStack::EMPTY,
                    Some(item) => match values::stacks(item)?[..] {
                        [stack] => stack,
                        _ => return Err(invalid(format!("{} {} do not fit into one slot", item.count, item.id))),
                    },
                };
                self.player(player)?.inventory.slots[place] = stack;
                self.g.survival_dirty = true;
                ok(())
            }
            Request::Fits { player, item } => {
                let stacks = values::stacks(&item)?;
                let mut inventory = self.player(player)?.inventory.clone();
                ok(item.count - stacks.into_iter().map(|s| u32::from(inventory.add_stack(s))).sum::<u32>())
            }
            Request::Give { player, item } => {
                let stacks = values::stacks(&item)?;
                let p = self.player(player)?;
                let left: u32 = stacks.into_iter().map(|s| u32::from(p.inventory.add_stack(s))).sum();
                self.g.survival_dirty = true;
                ok(left)
            }
            Request::Take { player, item, all_or_nothing } => self.take(player, &item, all_or_nothing),
            Request::Transfer { player, destination } => self.transfer(player, &destination),
            Request::OpenMenu { player, title, rows, items } => {
                let eid = self.eid(player)?;
                self.rt.open_plugin_menu(self.g, self.plugin, eid, &title, rows, &items).and_then(ok)
            }
            Request::UpdateMenu { menu, items } => self.rt.update_plugin_menu(self.g, self.plugin, menu, &items).and_then(ok),
            Request::CloseMenu { menu } => self.rt.close_plugin_menu(self.g, self.plugin, menu).and_then(ok),
            Request::Sidebar { player, title, lines } => {
                let eid = self.eid(player)?;
                if lines.len() > 15 {
                    return Err(invalid("The sidebar has at most 15 lines"));
                }
                let lines: Vec<_> = lines.iter().map(values::text).collect();
                let plugin = self.plugin();
                let new = (!lines.is_empty()).then(|| Sidebar::new(&plugin.config.name, values::text(&title), lines));
                self.rt.show_sidebar(self.g, eid, new);
                ok(())
            }
            Request::Block { world, dimension, pos } => {
                let (dim, pos) = (values::dimension(self.g, world, dimension)?, values::pos(pos));
                ok(values::block(self.g.world_for_mut(dim).get_block(pos)))
            }
            Request::SetBlocks { world, dimension, blocks } => {
                let dim = values::dimension(self.g, world, dimension)?;
                if blocks.len() as i64 > AREA_LIMIT {
                    return Err(invalid(format!("That is more than {AREA_LIMIT} blocks")));
                }
                let list = blocks.iter().map(|(p, b)| Ok((values::pos(*p), values::state(b)?))).collect::<Result<Vec<_>, Error>>()?;
                ok(self.set_blocks(dim, list) > 0)
            }
            Request::Fill { world, dimension, from, to, block } => {
                let dim = values::dimension(self.g, world, dimension)?;
                let (from, to) = self.area(from, to)?;
                let state = values::state(&block)?;
                ok(self.set_blocks(dim, each(from, to).map(|p| (p, state))))
            }
            Request::ReadArea { world, dimension, from, to } => {
                let dim = values::dimension(self.g, world, dimension)?;
                let (from, to) = self.area(from, to)?;
                let world = self.g.world_for_mut(dim);
                let mut palette: Vec<u16> = Vec::new();
                let mut last = (u16::MAX, 0);
                let blocks = each(from, to).map(|p| {
                    let state = world.get_block(p);
                    if state != last.0 {
                        let at = palette.iter().position(|s| *s == state).unwrap_or_else(|| {
                            palette.push(state);
                            palette.len() - 1
                        });
                        last = (state, at as u16);
                    }
                    last.1
                });
                let blocks = blocks.collect();
                let palette = palette.into_iter().map(values::block).collect();
                ok(Area { from: values::api_pos(from), to: values::api_pos(to), palette, blocks })
            }
            Request::Edit { edit } => {
                let dim = values::dimension(self.g, edit.world, edit.dimension)?;
                let (op, back) = self.operation()?;
                let name = format!("{}\0{}", self.plugin().config.name, edit.session);
                self.rt.begin_edit(self.g, name, edit, dim, back)?;
                ok(op)
            }
            Request::EditSession { session } => ok(self.g.edits.session(&format!("{}\0{session}", self.plugin().config.name))),
            Request::CheckEdit { pattern, mask } => crate::edits::check(pattern.as_deref(), mask.as_deref()).and_then(ok),
            Request::LookAt { player, range, fluids } => {
                let p = self.player(player)?;
                let (dim, from) = (p.dimension, [p.x, p.y + if p.pose == 5 { 1.27 } else { 1.62 }, p.z]);
                let (yaw, pitch) = (f64::from(p.yaw).to_radians(), f64::from(p.pitch).to_radians());
                let range = if range.is_finite() { range.clamp(0.0, 512.0) } else { 0.0 };
                let to = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
                let to = std::array::from_fn(|i| from[i] + to[i] * range);
                let fluid = if fluids { ClipFluid::Any } else { ClipFluid::None };
                let w = self.g.world_for_mut(dim);
                let hit = atomic_world::physics::clip_outline(w, from, to, fluid);
                ok(hit.map(|h| Target {
                    pos: values::api_pos(h.pos),
                    block: values::block(w.get_block(h.pos)),
                    face: [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]][usize::from(h.face % 6)],
                }))
            }
            Request::RunCommand { line } => self.run_command(&line),
            Request::Worlds => ok(self.g.world_list().map(|w| values::world_info(self.g, w)).collect::<Vec<_>>()),
            Request::MakeWorld { world, from } => self.make_world(world, from),
            Request::ResetWorld { world } => {
                let (home, own) = self.open_world(world)?;
                self.rt.reset_world(self.g, &home, own).map_err(|why| failed(why.plain())).and_then(|_| ok(()))
            }
            Request::DeleteWorld { world } => {
                let (home, own) = self.open_world(world)?;
                self.rt.delete_world(self.g, &home, own).map_err(|why| failed(why.plain())).and_then(|_| ok(()))
            }
            Request::Wait { ticks } => {
                let plugin = self.plugin;
                ok(self.g.plugins.as_mut().map(|c| c.wait(plugin, ticks)))
            }
            Request::RunJob { name, input } => {
                let c = self.g.plugins.as_ref().expect("a plugin is running");
                if c.jobs.values().filter(|p| **p == self.plugin).count() >= JOB_LIMIT {
                    return Err(Error::new(ErrorCode::Busy, format!("{JOB_LIMIT} jobs of this plugin are under way already")));
                }
                let frozen = self.rt.freeze(self.g);
                let (op, back) = self.operation()?;
                let home = self.rt.home.as_ref().expect("checked by operation");
                home.layout.plugins.pool.submit(&home.layout, &self.plugin().config.name, &home.place(), name, input, frozen, back)?;
                let plugin = self.plugin;
                self.g.plugins.as_mut().map(|c| c.jobs.insert(op, plugin));
                ok(op)
            }
            Request::StorageCommit { expect, write } => ok(self.plugin().storage.commit(&expect, write)?),
            Request::CallExport { plugin, name, input } => self.rt.call_export(self.g, self.plugin, &plugin, &name, input),
            Request::SendMessage { instance, topic, payload } => {
                let home = self.rt.home.as_ref().ok_or_else(|| unavailable("There is no Network"))?;
                let plugin = self.plugin();
                let map = home.layout.map();
                let place = within(&plugin, &map)?.find(|p| p.address() == instance);
                let place = place.ok_or_else(|| gone(&format!("No Instance {instance} is within reach of this plugin")))?;
                let room = home.layout.plugins.room(&place.id).ok_or_else(|| unavailable(format!("{instance} is asleep")))?;
                let from = home.place().address();
                let (op, back) = self.operation()?;
                let plugin = plugin.config.name.clone();
                room.letters.lock().push(Letter::Message { plugin, topic, from, payload, answer: Some(back) });
                ok(op)
            }
            Request::ShowFigure { .. } | Request::ChangeFigure { .. } | Request::MoveFigure { .. } | Request::RemoveFigure { .. }
            | Request::LetSeeFigure { .. } | Request::SetFigureValues { .. } | Request::TurnFigurePage { .. } | Request::WatchFigure { .. }
            | Request::SavedFigures { .. } | Request::SavedFigure { .. } | Request::SaveFigure { .. } | Request::DeleteFigure { .. } => {
                unreachable!("answered above")
            }
            Request::Snapshot | Request::Sleep { .. } => Err(unavailable("Only a background job can do that")),
            Request::Log { .. } | Request::Now | Request::Names { .. } | Request::Usage | Request::StorageGet { .. } | Request::StorageList { .. } | Request::Instances | Request::NetworkPlayers => {
                unreachable!("answered by anywhere")
            }
        }
    }
}

/// What could pull the ground from under the feet of the game while it is at work itself.
fn changes_the_game(request: &Request) -> bool {
    use Request::*;
    matches!(
        request,
        Teleport { .. } | SetGameMode { .. } | SetHealth { .. } | SetSlot { .. } | Give { .. } | Take { .. } | OpenMenu { .. }
            | CloseMenu { .. } | SetBlocks { .. } | Edit { .. } | Fill { .. } | RunCommand { .. } | MakeWorld { .. } | ResetWorld { .. } | DeleteWorld { .. }
    )
}

fn names(of: Registry) -> Vec<&'static str> {
    use atomic_data::generated::{blocks::BLOCK_NAMES, entities::ENTITY_NAMES, items::ITEM_NAMES};
    let mut all: Vec<&str> = match of {
        Registry::Block => BLOCK_NAMES.iter().map(|n| n.0).collect(),
        Registry::Item => ITEM_NAMES.iter().map(|n| n.0).collect(),
        Registry::Entity => ENTITY_NAMES.iter().map(|n| n.0).collect(),
        Registry::Biome => atomic_world::worldgen::biome_names::BIOME_NAMES.to_vec(),
        Registry::Feature => atomic_world::worldgen::data::list("worldgen/configured_feature").iter().map(|n| n.0).collect(),
    };
    all.sort_unstable();
    all
}

fn failed(why: String) -> Error {
    Error::new(ErrorCode::Failed, why)
}

/// `TransferError` on its way through [`Error`].
pub(crate) fn refused(why: TransferError) -> Error {
    let name = serde_json::to_value(why).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
    Error::new(ErrorCode::Failed, name)
}

/// Along x first, then z, then y.
fn each(from: BlockPos, to: BlockPos) -> impl Iterator<Item = BlockPos> {
    (from.y..=to.y).flat_map(move |y| (from.z..=to.z).flat_map(move |z| (from.x..=to.x).map(move |x| BlockPos::new(x, y, z))))
}

impl Desk for InWorld<'_> {
    fn serve(&mut self, request: Request) -> Answer {
        let Some(home) = &self.rt.home else { return Err(unavailable("There is no Network")) };
        match anywhere(&self.plugin(), &home.layout, None, &home.place(), &request) {
            Some(answer) => answer,
            None => self.act(request),
        }
    }
}

impl TenantRuntime {
    /// Run a vanilla command at the spawn, with the rights of a command block.
    pub(super) fn run_command_as(&self, g: &mut TenantInner, name: &str, line: &str) -> CommandResult {
        let line = line.trim().trim_start_matches('/').to_string();
        let dim = atomic_world::Dimension::OVERWORLD;
        let spawn = g.spawn_point(dim);
        let pos = (f64::from(spawn.x) + 0.5, f64::from(spawn.y), f64::from(spawn.z) + 0.5);
        let source = Source { entity: None, dim, pos, rot: (0.0, 0.0), eye_height: 0.0, eyes: false };
        self.run_command_at(g, name, &line, source)
    }

    /// Run a vanilla command somewhere, with the rights of a command block.
    pub(crate) fn run_command_at(&self, g: &mut TenantInner, name: &str, line: &str, source: Source) -> CommandResult {
        use crate::vanilla::command_blocks::{BLOCK, Speaker};
        let name = atomic_protocol::text::Text::lit(name);
        // This may run in the middle of another command.
        let before = (
            g.exec_source.replace(source),
            g.speaker.replace(Speaker { name, listens: false, heard: None, runs: 0, silent: true }),
            g.quiet,
            g.outcome,
            g.result.take(),
        );
        let teleports = (std::mem::take(&mut g.pending_dim_teleports), std::mem::take(&mut g.pending_dim_looks));
        g.quiet = true;
        let interner = self.interner.clone();
        self.run_line(g, BLOCK, line, &interner);
        let result = CommandResult { success: g.outcome.0, result: if g.outcome.0 { g.outcome.1 } else { 0 } };
        (g.exec_source, g.speaker, g.quiet, g.outcome, g.result) = before;
        (g.pending_dim_teleports, g.pending_dim_looks) = teleports;
        result
    }

    /// For tests: what [`Self::run_command_as`] does, and whether it worked.
    pub fn run_as_server(&self, line: &str) -> (bool, i32) {
        let result = self.run_command_as(&mut self.inner.lock(), "Test", line);
        (result.success, result.result)
    }

    /// For tests: whether something waits for the plugins of this Instance.
    pub fn has_letters(&self) -> bool {
        self.home.as_ref().is_some_and(|h| !h.room.letters.lock().is_empty())
    }

    /// For tests: look at a player who is here.
    pub fn with_player<R: Default>(&self, name: &str, look: impl FnOnce(&ConnectedPlayer, &TenantInner) -> R) -> R {
        let g = self.inner.lock();
        g.players.values().find(|p| p.username.eq_ignore_ascii_case(name)).map_or_else(R::default, |p| look(p, &g))
    }

    /// For tests: the name with what stands around it.
    pub fn shown_name(&self, p: &ConnectedPlayer) -> String {
        self.decorated_name(p).map_or_else(|| p.username.clone(), |t| t.to_plain())
    }

    /// For tests: the items of the screen a player has open, without those of the inventory below.
    pub fn menu_items(&self, g: &TenantInner, p: &ConnectedPlayer) -> Vec<Option<Item>> {
        let slots = self.open_slots(g, p);
        slots[..slots.len().saturating_sub(36)].iter().map(values::item).collect()
    }

    pub fn stats(&self, g: &TenantInner) -> Stats {
        let Some(home) = &self.home else { return Stats::default() };
        let mspt = home.pace.mspt();
        let rate = f64::from(g.tick_rate.tickrate);
        Stats {
            tick: self.game_time.load(Ordering::Relaxed),
            mspt,
            tps: if mspt > 50.0 { (1000.0 / mspt).min(rate) } else { rate },
            players: g.players.len() as u32,
            max_players: u32::from(g.meta.max_players),
            network_players: home.layout.plugins.online(),
        }
    }

    pub(super) fn describe_player(&self, g: &TenantInner, eid: i32) -> Option<PlayerInfo> {
        let (home, p) = (self.home.as_ref()?, g.players.get(&eid)?);
        Some(PlayerInfo {
            id: PlayerId(p.uuid),
            name: p.username.clone(),
            position: values::position(p),
            gamemode: values::gamemode(p.gamemode),
            health: p.vitals.health,
            max_health: crate::vanilla::living::player_attribute(p, "max_health") as f32,
            food: p.vitals.food,
            level: p.vitals.xp_level,
            sneaking: p.vitals.is_sneaking,
            ping_ms: p.ping.ms.max(0) as u32,
            held_slot: p.held_slot,
            rank: home.layout.permissions.shown_rank(p.uuid, Some(&home.place())),
        })
    }

    fn freeze(&self, g: &TenantInner) -> super::Frozen {
        let players = g.players.keys().filter_map(|eid| self.describe_player(g, *eid)).collect();
        super::Frozen { stats: self.stats(g), players }
    }
}
