//! What happens when somebody clicks an NPC or a hologram.

use super::commands::{self, By};
use super::config::{Action, ORDERS, place, sound};
use super::words::{See, Words};
use super::{Name, Npc, Scene, Sort};
use crate::permissions::{NPCS, duration};
use crate::tenant::{TenantInner, TenantRuntime, TransferRequest};
use crate::vanilla::args::Source;
use crate::vanilla::server_state::now_ms;
use crate::worlds::places::SpawnPlace;
use atomic_plugin_api::Text;
use atomic_protocol::ids::play_cb;
use atomic_protocol::packets::{InteractPacket, encode_sound, encode_system_chat_text};
use atomic_protocol::types::build_packet;
use atomic_world::{Dimension, World};
use rustc_hash::FxHashMap;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// Clients send one click in up to four packets.
const ONE_CLICK: Duration = Duration::from_millis(120);
/// The longest cooldown, in seconds.
const LONGEST: f64 = 1.0e6;
/// How far away something can be clicked, beyond its own size.
const REACH: f64 = 7.0;

struct Later {
    due: u64,
    player: Uuid,
    /// What was clicked, and where it is.
    key: u32,
    dim: Dimension,
    action: Action,
}

#[derive(Default)]
pub struct Clicks {
    later: Vec<Later>,
    /// When somebody has clicked what has a cooldown. It is saved with the Instance, like what they got for it.
    rests: FxHashMap<Name, FxHashMap<Uuid, u64>>,
    /// Which action comes next, for those that take turns.
    turns: FxHashMap<(u32, Uuid), usize>,
}

impl Clicks {
    pub fn is_idle(&self) -> bool {
        self.later.is_empty()
    }

    pub fn forget(&mut self, key: u32) {
        self.turns.retain(|k, _| k.0 != key);
    }

    /// What has a new name goes on resting.
    pub fn carry(&mut self, from: &Name, to: Name) {
        let rests = self.rests.remove(from).unwrap_or_default();
        self.rests.insert(to, rests);
    }

    /// It is gone, and another one of this name is something else.
    pub fn end_rests(&mut self, gone: impl Fn(&Name) -> bool) {
        self.rests.retain(|name, _| !gone(name));
    }
}

/// How long something still rests, in milliseconds.
fn left(cooldown: f64, clicked: u64, now: u64) -> u64 {
    ((cooldown * 1000.0) as u64).saturating_sub(now.saturating_sub(clicked))
}

/// The rests of one thing: its World, whether it is a hologram, its name, and who clicked it when.
pub type SavedRests = (String, bool, String, Vec<(Uuid, u64)>);

impl Scene {
    /// Those who still have to wait, to be saved.
    pub fn save_rests(&self) -> Vec<SavedRests> {
        let now = now_ms();
        let one = |(name, all): (&Name, &FxHashMap<Uuid, u64>)| {
            // A World that is not loaded may come back.
            let cooldown = self.cooldown(name).unwrap_or(LONGEST);
            let all = all.iter().filter(|(_, clicked)| left(cooldown, **clicked, now) > 0);
            let all: Vec<(Uuid, u64)> = all.map(|(who, clicked)| (*who, *clicked)).collect();
            (!all.is_empty()).then(|| (name.0.name().into(), name.1 == Sort::Hologram, name.2.clone(), all))
        };
        self.clicks.rests.iter().filter_map(one).collect()
    }

    pub fn load_rests(&mut self, saved: Vec<SavedRests>) {
        for (world, hologram, name, all) in saved.into_iter().filter(|s| World::valid_name(&s.0)) {
            let sort = if hologram { Sort::Hologram } else { Sort::Npc };
            self.clicks.rests.insert((World::named(&world), sort, name), all.into_iter().collect());
        }
    }
}

impl TenantRuntime {
    /// A click on an entity. `false` when it is one of the game.
    pub(crate) fn scene_click(&self, g: &mut TenantInner, eid: i32, pkt: &InteractPacket) -> bool {
        let Some(key) = g.scene.entities.get(&pkt.entity_id).copied() else { return false };
        let (Some(t), Some(p)) = (g.scene.things.get(&key), g.players.get(&eid)) else { return true };
        let now = Instant::now();
        let again = p.scene.clicked.is_some_and(|(id, at)| id == pkt.entity_id && now.duration_since(at) < ONE_CLICK);
        let Some(page) = p.scene.find(key).map(|i| p.scene.shown[i].page).filter(|_| pkt.hand == 0 && !again) else {
            return true;
        };
        if t.dim != p.dimension {
            return true;
        }
        let d: f64 = [p.x - t.at[0], p.y - t.at[1], p.z - t.at[2]].iter().map(|d| d * d).sum();
        if d > (REACH + t.size).powi(2) || p.gamemode == 3 {
            return true;
        }
        let (uuid, world, dim, right) = (p.uuid, t.world, t.dim, pkt.action != 1);
        let click = 1 + usize::from(right) + 2 * usize::from(pkt.sneaking);
        let stick = right && atomic_protocol::items::item_name(p.inventory.hotbar_slot(p.held_slot).item_id) == "stick";
        let chosen = (t.sort == Sort::Npc && stick && g.allows(eid, NPCS)).then(|| t.name.clone());
        let fits = |a: &&Action| a.click == 0 || a.click == click;
        let all: Vec<Action> =
            t.pages.get(page).map(|p| p.actions.iter().filter(fits).cloned().collect()).unwrap_or_default();
        let (cooldown, order) = (t.common.cooldown, ORDERS[t.common.order]);
        let name: Name = (t.world, t.sort, t.name.clone());
        if let Some(p) = g.players.get_mut(&eid) {
            p.scene.clicked = Some((pkt.entity_id, now));
        }
        if let Some(chosen) = chosen {
            let said = Text::new(format!("You are working on the NPC {chosen} now"));
            g.scene.chosen.insert(Some(uuid), (world, chosen));
            self.tell_text(g, eid, &said, false);
            return true;
        }
        if all.is_empty() {
            return true;
        }
        let who = (key, uuid);
        let clock = now_ms();
        let clicked = g.scene.clicks.rests.get(&name).and_then(|all| all.get(&uuid));
        let left = clicked.map_or(0, |clicked| left(cooldown, *clicked, clock)).div_ceil(1000);
        if left > 0 {
            let left = if left < 60 { format!("{left} s") } else { duration(left) };
            self.tell_text(g, eid, &Text::new(format!("Wait {left}")).color("gray"), true);
            return true;
        }
        // What asks for a permission counts for everything after it.
        let mut may = Vec::with_capacity(all.len());
        for a in all {
            if a.verb() == "permission" {
                if !g.allows(eid, &a.value) {
                    break;
                }
            } else if a.permission.as_ref().is_none_or(|p| g.allows(eid, p)) {
                may.push(a);
            }
        }
        // Who is not allowed to do anything here can come back as soon as they are.
        if cooldown > 0.0 && !may.is_empty() {
            let rests = g.scene.clicks.rests.entry(name).or_default();
            if rests.len() >= 1024 && rests.len().is_power_of_two() {
                rests.retain(|_, clicked| self::left(cooldown, *clicked, clock) > 0);
            }
            rests.insert(uuid, clock);
            g.survival_dirty = true;
        }
        if order != "all" && !may.is_empty() {
            let turn = g.scene.clicks.turns.entry(who).or_default();
            let one = if order == "random" { rand::random::<usize>() } else { *turn } % may.len();
            *turn = one + 1;
            may = vec![may.swap_remove(one)];
        }
        let tick = g.tick_rate.server_ticks;
        let later =
            may.into_iter().map(|action| Later { due: tick + u64::from(action.delay), player: uuid, key, dim, action });
        g.scene.clicks.later.extend(later);
        true
    }

    /// Do what is due.
    pub(super) fn run_clicks(&self, g: &mut TenantInner, tick: u64) {
        while let Some(i) = g.scene.clicks.later.iter().position(|l| l.due <= tick) {
            let l = g.scene.clicks.later.remove(i);
            let Some(eid) = g.players.values().find(|p| p.uuid == l.player).map(|p| p.entity_id) else { continue };
            self.act(g, eid, &l);
        }
    }

    fn tell_text(&self, g: &TenantInner, eid: i32, text: &Text, above_hotbar: bool) {
        if let Some(p) = g.players.get(&eid) {
            let _ = p.tx.try_send(encode_system_chat_text(
                &crate::plugins::values::text(text),
                above_hotbar,
                self.compression(),
            ));
        }
    }

    /// A text for one player, with its colors and places filled in.
    fn worded(&self, g: &TenantInner, eid: i32, source: &str) -> Text {
        let mut out = Text::new("");
        if let (Ok(words), Some(facts)) = (Words::parse(source), g.players.get(&eid).and_then(|p| self.facts(g, p, "")))
        {
            out.extra = words.fill(&See { facts: &facts, tick: g.tick_rate.server_ticks, page: 0, pages: 1 });
        }
        out
    }

    fn act(&self, g: &mut TenantInner, eid: i32, l: &Later) {
        let comp = self.compression();
        let value = l.action.value.as_str();
        match l.action.verb() {
            "command" | "console" => {
                let Some(p) = g.players.get(&eid) else { return };
                let line = value
                    .replace("{NAME}", &p.username)
                    .replace("{UUID}", &p.uuid.to_string())
                    .replace("{WORLD}", p.dimension.world.name());
                if l.action.verb() == "console" {
                    return self.console_line(g, eid, &line);
                }
                g.exec_source = None;
                g.pending_dim_teleports.clear();
                g.pending_dim_looks.clear();
                let interner = self.interner.clone();
                self.run_line(g, eid, &line, &interner);
                g.exec_source = None;
            }
            "message" => self.tell_text(g, eid, &self.worded(g, eid, value), false),
            "actionbar" => self.tell_text(g, eid, &self.worded(g, eid, value), true),
            "title" => {
                let (title, below) = value.split_once('|').unwrap_or((value, ""));
                for (packet, text) in [(play_cb::SET_SUBTITLE_TEXT, below), (play_cb::SET_TITLE_TEXT, title)] {
                    let text = crate::plugins::values::text(&self.worded(g, eid, text));
                    if let Some(p) = g.players.get(&eid) {
                        let _ = p.tx.try_send(build_packet(packet, comp, |w| text.write_nbt(w)));
                    }
                }
            }
            "sound" => {
                if let (Ok((id, volume, pitch)), Some(p)) = (sound(value), g.players.get(&eid)) {
                    let _ = p.tx.try_send(encode_sound(id, 0, (p.x, p.y, p.z), volume, pitch, g.meta.world_age, comp));
                }
            }
            "teleport" => {
                let Some((at, world)) = place(value) else { return };
                let world = world.filter(|name| World::valid_name(name)).map(World::named);
                if world.is_none_or(|w| g.worlds.has(w)) {
                    let dim = world.map_or(l.dim, |w| g.entry(w));
                    self.send_to(g, eid, SpawnPlace { dim, at });
                }
            }
            "connect" => {
                if let Some(p) = g.players.get(&eid) {
                    p.request_transfer(TransferRequest {
                        destination: value.to_ascii_lowercase(),
                        answer: None,
                        closing: false,
                    });
                }
            }
            verb @ ("page" | "next_page" | "previous_page") => {
                // `shop:2` is about another hologram.
                let (name, number) = match (verb, value.rsplit_once(':')) {
                    ("page", Some((name, n))) => (name, n),
                    ("page", None) => ("", value),
                    _ => (value, ""),
                };
                let key = if name.is_empty() {
                    Some(l.key)
                } else {
                    g.scene.names.get(&(l.dim.world, Sort::Hologram, name.to_string())).copied()
                };
                let Some(key) = key else { return };
                self.turn_page(g, eid, key, |page, pages| match verb {
                    "next_page" => (page + 1) % pages.max(1),
                    "previous_page" => page.checked_sub(1).unwrap_or(pages.max(1) - 1),
                    _ => number.parse::<usize>().unwrap_or(1).saturating_sub(1),
                });
            }
            _ => {}
        }
    }

    /// Run something as the console would, where a player is.
    fn console_line(&self, g: &mut TenantInner, eid: i32, line: &str) {
        let say = std::sync::Arc::new(|said: &str| tracing::info!("{said}"));
        if commands::is_one(line) {
            self.scene_line(g, By::Console, line, say).iter().for_each(|l| tracing::info!("{l}"));
            return;
        }
        if crate::worlds::commands::is_one(line) {
            self.world_line(g, line, say).iter().for_each(|l| tracing::info!("{l}"));
            return;
        }
        let Some(home) = self.home.clone() else { return };
        if let Some(answer) = crate::commands::run::console(&home.layout.permissions, line) {
            answer.unwrap_or_else(|why| vec![why]).iter().for_each(|l| tracing::info!("{l}"));
            return;
        }
        let Some(p) = g.players.get(&eid) else { return };
        let source = Source {
            entity: None,
            dim: p.dimension,
            pos: (p.x, p.y, p.z),
            rot: (p.yaw, p.pitch),
            eye_height: 0.0,
            eyes: false,
        };
        self.run_command_at(g, "NPC", line, source);
    }

    /// The NPC somebody works on, if it is still there.
    pub(super) fn chosen_npc(&self, g: &TenantInner, who: Option<Uuid>) -> Option<(World, String)> {
        g.scene.chosen.get(&who).filter(|(w, n)| g.scene.get::<Npc>(*w, n).is_some()).cloned()
    }
}
