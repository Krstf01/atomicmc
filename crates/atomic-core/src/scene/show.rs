//! NPCs and holograms as the packets that put them in front of a client.
//!
//! None of them is an entity of the game. Their packets are made once, when somebody changes them, and every client gets
//! the same bytes. Only a text that is different for everybody is written for everybody.

use super::Sort;
use super::config::{Action, Common, Content, Entry, Hologram, Line, Npc, POSES, SITTING, Style};
use super::skins::{self, VIEWER};
use super::words::{self, Nature, See, Words};
use crate::looks::Facts;
use crate::mob::meta::{angle, encode_equipment};
use crate::mob::wrap_degrees;
use crate::mob_ai::WorldMob;
use crate::tenant::TenantRuntime;
use crate::vanilla::attributes::{AttrHolder, AttrOverride, attr, encode_attributes};
use crate::vanilla::cmd_items::parse_item_arg;
use crate::vanilla::entity_data::VANILLA_ENTITY_TYPES;
use crate::vanilla::entity_state::{is_mob, load_mob};
use crate::vanilla::nbt::{Compound, Tag, parse_snbt_compound};
use crate::vanilla::server_state::Team;
use crate::vanilla::things::{hang_data, thing_data};
use atomic_protocol::ids::play_cb;
use atomic_protocol::items::ItemStack;
use atomic_protocol::packets::{
    encode_remove_entities, encode_rotate_head, encode_set_passengers, encode_spawn_entity,
    encode_spawn_entity_with_data, encode_spawn_player, write_slot,
};
use atomic_protocol::types::{PacketWriter, build_packet};
use atomic_world::{Dimension, World};
use bytes::Bytes;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use uuid::Uuid;

const BYTE: u8 = 0;
const INT: u8 = 1;
const FLOAT: u8 = 3;
const COMPONENT: u8 = 5;
const ITEM: u8 = 7;
const BOOL: u8 = 8;
const POSE: u8 = 21;
const VECTOR3: u8 = 33;
const QUATERNION: u8 = 34;

/// Ticks between two pictures of something that moves.
const FRAME: u32 = 2;
/// How far the head can turn before the body comes along.
const NECK: f32 = 60.0;
/// Between the head and the name above it, for each block the body is wide: from below, a large head would hide the name.
const GAP: f64 = 0.25 / 0.6;
/// Clients let items float so much above where they are, on average.
const FLOATING: f64 = 0.11;
/// Of a line of text without any scale.
const TEXT: f64 = 0.25;

/// An NPC or a hologram, ready to be shown.
pub struct Thing {
    pub key: u32,
    pub sort: Sort,
    pub world: World,
    pub name: String,
    pub dim: Dimension,
    pub at: [f64; 3],
    pub common: Common,
    /// How far around `at` it can be clicked.
    pub size: f64,
    pub body: Option<Body>,
    /// An NPC has one page, which is its name.
    pub pages: Vec<Panel>,
    /// Entity ids of the players who see it.
    pub seen_by: Vec<i32>,
}

pub enum Info {
    /// It is not a player.
    None,
    Same(Bytes),
    /// The skin of whoever looks.
    Viewer,
}

pub struct Body {
    pub id: i32,
    pub uuid: Uuid,
    pub info: Info,
    /// The color it glows in, and its name in the team that has it.
    pub team: Option<(u8, String)>,
    packets: Vec<Bytes>,
    ids: Vec<i32>,
    /// Whether it has a head to turn.
    alive: bool,
    eyes: f64,
    /// How far it looks, and whether everybody sees something else.
    pub look: Option<(f64, bool)>,
    rest: (f32, f32),
    /// How it stands for everybody.
    pub now: Turn,
}

/// Angles of body, head and pitch as clients get them.
pub type Turn = [i8; 3];

/// Lines above each other.
#[derive(Default)]
pub struct Panel {
    still: Vec<Bytes>,
    pub texts: Vec<Part>,
    ids: Vec<i32>,
    /// Mobs in it, which would push players away.
    members: Vec<String>,
    /// What clicks go to.
    pub click: Option<i32>,
    pub actions: Vec<Action>,
    /// Of all its lines together.
    height: f64,
}

/// Lines in one entity.
pub struct Part {
    id: i32,
    born: Bytes,
    /// Everything about it but the text.
    look: Vec<u8>,
    lines: Vec<Words>,
    nature: Nature,
    /// Ticks after which its text can be different.
    pub every: u32,
    /// What everybody sees, unless it is personal.
    shared: Option<Shared>,
}

struct Shared {
    tick: u64,
    hash: u64,
    nbt: Vec<u8>,
    whole: Option<Bytes>,
    change: Option<Bytes>,
}

/// Where a panel is.
struct Base<'a> {
    at: [f64; 3],
    yaw: f32,
    pitch: f32,
    style: &'a Style,
    from_bottom: bool,
    every: u32,
    range: f64,
}

fn entry(out: &mut PacketWriter, i: u8, kind: u8, f: impl FnOnce(&mut PacketWriter)) {
    out.write_u8(i);
    out.write_varint(i32::from(kind));
    f(out);
}

fn data(id: i32, comp: Option<usize>, f: impl FnOnce(&mut PacketWriter)) -> Bytes {
    build_packet(play_cb::SET_ENTITY_DATA, comp, |w| {
        w.write_varint(id);
        f(w);
        w.write_u8(0xFF);
    })
}

fn type_id(name: &str) -> u16 {
    atomic_data::entity_id_by_name(name).unwrap_or_default()
}

fn team(color: u8, method: u8, who: &str, comp: Option<usize>) -> Bytes {
    // Names of clients cannot be told to stay away, but teams can: nobody is pushed, and no name of Minecraft is above it.
    let t = Team { color, nametag: 1, collision: 1, ..Team::new(&format!("atomicmc.{color}")) };
    t.packet(method, &[who.to_string()], comp)
}

/// Put somebody into the team of a color. `made` are the teams the client has.
pub fn join_team(color: u8, who: &str, made: &mut u32, comp: Option<usize>) -> Bytes {
    let bit = 1 << color;
    let method = if *made & bit == 0 { 0 } else { 3 };
    *made |= bit;
    team(color, method, who, comp)
}

/// The team without a color.
pub const PLAIN: u8 = 21;

/// `PlayerInfoUpdate` with only `ADD_PLAYER`, so that the name is not in the list on Tab.
pub fn info_packet(uuid: Uuid, name: &str, properties: &[(&str, &str, Option<&str>)], comp: Option<usize>) -> Bytes {
    build_packet(play_cb::PLAYER_INFO_UPDATE, comp, |w| {
        w.write_u8(1);
        w.write_varint(1);
        w.write_uuid(uuid);
        w.write_str(name);
        w.write_varint(properties.len() as i32);
        for (name, value, signature) in properties {
            w.write_str(name);
            w.write_str(value);
            w.write_bool(signature.is_some());
            if let Some(s) = signature {
                w.write_str(s);
            }
        }
    })
}

/// The name of the profile, which nobody gets to see.
pub fn profile_name(uuid: Uuid) -> String {
    format!("npc_{:08x}", uuid.as_u128() as u32)
}

/// An entity that is only in packets.
struct Made {
    packets: Vec<Bytes>,
    width: f64,
    height: f64,
    eyes: f64,
    alive: bool,
    member: String,
}

#[derive(Default)]
struct Extras {
    scale: f64,
    /// Glowing, invisible and so on, as clients get them.
    flags: u8,
    pose: u8,
    equipment: Vec<(u8, ItemStack)>,
}

fn make(
    rt: &TenantRuntime,
    id: i32,
    uuid: Uuid,
    kind: &str,
    nbt: &Compound,
    at: [f64; 3],
    (yaw, pitch): (f32, f32),
    x: &Extras,
) -> Made {
    let comp = rt.compression();
    let etype = type_id(kind);
    let d = &VANILLA_ENTITY_TYPES[usize::from(etype)];
    let [px, py, pz] = at;
    let mut out;
    let (mut width, mut height, mut eyes, alive);
    if kind == "player" {
        width = 0.6;
        (height, eyes) = match x.pose {
            5 => (1.5, 1.27),
            1 | 3 => (0.6, 0.4),
            2 => (0.2, 0.2),
            _ => (1.8, 1.62),
        };
        alive = true;
        out = vec![encode_spawn_player(id, uuid, px, py, pz, yaw, pitch, comp)];
        // Every layer of the skin
        out.push(data(id, comp, |w| entry(w, 17, BYTE, |w| w.write_u8(0x7F))));
    } else if atomic_data::entity_def(etype).is_some_and(is_mob) {
        let mut m = WorldMob::new(id, uuid, etype, Dimension::OVERWORLD, px, py, pz);
        let mut nbt = nbt.clone();
        nbt.put("Silent", Tag::Byte(1));
        load_mob(&mut m, &nbt);
        (m.x, m.y, m.z, m.yaw) = (px, py, pz, yaw);
        (width, height, eyes) = crate::mob::dims(&m);
        alive = true;
        out = rt.mob_spawn_packets(&m);
    } else {
        (width, height, eyes, alive) = (f64::from(d.width), f64::from(d.height), f64::from(d.eye_height), false);
        let extra = match kind {
            "falling_block" => {
                let state = nbt
                    .get("BlockState")
                    .and_then(Tag::as_compound)
                    .and_then(crate::vanilla::entity_nbt::block_state_from_nbt);
                i32::from(state.or_else(|| atomic_data::default_state_by_name("sand")).unwrap_or_default())
            }
            _ => hang_data(kind, Some(nbt)),
        };
        out = vec![encode_spawn_entity_with_data(
            id,
            uuid,
            i32::from(etype),
            at.into(),
            yaw,
            pitch,
            extra,
            (0.0, 0.0, 0.0),
            comp,
        )];
        let mut l = thing_data(kind, Some(nbt));
        if kind == "item" {
            let item = nbt.get("Item").and_then(Tag::as_compound).and_then(crate::vanilla::cmd_data::item_from_nbt);
            let mut w = PacketWriter::new();
            w.write_varint(i32::from(ITEM));
            write_slot(&mut w, item.unwrap_or_else(|| ItemStack::new(1, 1)));
            l.push((8, w.into_bytes()));
        }
        // It would fall on the client otherwise.
        l.retain(|e| e.0 != 5);
        l.push((5, vec![BOOL, 1]));
        out.push(data(id, comp, |w| {
            for (i, v) in &l {
                w.write_u8(*i);
                w.write_bytes(v);
            }
        }));
    }
    if x.flags != 0 || x.pose != 0 {
        out.push(data(id, comp, |w| {
            entry(w, 0, BYTE, |w| w.write_u8(x.flags));
            entry(w, 6, POSE, |w| w.write_varint(i32::from(x.pose)));
        }));
    }
    if alive && x.scale != 1.0 {
        (width, height, eyes) = (width * x.scale, height * x.scale, eyes * x.scale);
        let holder = if kind == "player" { AttrHolder::Player } else { AttrHolder::Mob(etype) };
        let scale = AttrOverride { attr: attr::SCALE, base: Some(x.scale), modifiers: Vec::new() };
        out.push(encode_attributes(id, holder, &[scale], comp));
    }
    if !x.equipment.is_empty() {
        out.push(encode_equipment(id, &x.equipment, comp));
    }
    let member = if kind == "player" { profile_name(uuid) } else { uuid.to_string() };
    Made { packets: out, width, height, eyes, alive, member }
}

impl Body {
    /// Give it a new direction. `None` when clients would see no difference.
    pub fn turn(&self, eyes_at: [f64; 3], to: Option<[f64; 3]>) -> Turn {
        let (rest, pitch) = self.rest;
        let Some(to) = to else { return [angle(rest), angle(rest), angle(pitch)] };
        let d = [0, 1, 2].map(|i| to[i] - eyes_at[i]);
        let flat = d[0].hypot(d[2]);
        let (yaw, pitch) = if flat < 1.0e-3 {
            (rest, if d[1] > 0.0 { -90.0 } else { 90.0 })
        } else {
            (crate::mob::yaw_to(d[0], d[2]), -d[1].atan2(flat).to_degrees() as f32)
        };
        if !self.alive {
            return [angle(yaw), angle(yaw), angle(pitch)];
        }
        let off = wrap_degrees(yaw - rest);
        let body = if off.abs() > NECK { yaw - NECK.copysign(off) } else { rest };
        [angle(body), angle(yaw), angle(pitch)]
    }

    pub fn turn_packets(&self, t: Turn, comp: Option<usize>) -> Vec<Bytes> {
        let mut out = vec![build_packet(play_cb::MOVE_ENTITY_ROT, comp, |w| {
            w.write_varint(self.id);
            w.write_i8(t[0]);
            w.write_i8(t[2]);
            w.write_bool(true);
        })];
        if self.alive {
            out.push(encode_rotate_head(self.id, f32::from(t[1]) * 360.0 / 256.0 + 0.1, comp));
        }
        out
    }
}

impl Part {
    fn text(&self, see: &See) -> Vec<u8> {
        let mut all = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                all.push(atomic_plugin_api::Text::new("\n"));
            }
            let mut filled = line.fill(see);
            if filled.is_empty() && self.lines.len() == 1 {
                filled.push(atomic_plugin_api::Text::new(" "));
            }
            all.append(&mut filled);
        }
        let mut w = PacketWriter::new();
        words::write(&mut w, &all);
        w.into_bytes()
    }

    fn packet(&self, nbt: &[u8], whole: bool, comp: Option<usize>) -> Bytes {
        data(self.id, comp, |w| {
            if whole {
                w.write_bytes(&self.look);
            }
            entry(w, 23, COMPONENT, |w| w.write_bytes(nbt));
        })
    }

    /// The packet with the text as it is now, and what tells it from another one. `None` when the client has it already.
    pub(crate) fn now(&mut self, see: &See, whole: bool, known: u64, comp: Option<usize>) -> (Option<Bytes>, u64) {
        let hash = |b: &[u8]| {
            let mut h = rustc_hash::FxHasher::default();
            b.hash(&mut h);
            h.finish()
        };
        if self.nature.personal {
            let nbt = self.text(see);
            let h = hash(&nbt);
            return ((whole || h != known).then(|| self.packet(&nbt, whole, comp)), h);
        }
        if self.shared.as_ref().is_none_or(|s| s.tick != see.tick && !self.nature.is_still()) {
            let nbt = self.text(see);
            let h = hash(&nbt);
            match &mut self.shared {
                Some(s) if s.hash == h => s.tick = see.tick,
                s => *s = Some(Shared { tick: see.tick, hash: h, nbt, whole: None, change: None }),
            }
        }
        let Some(mut s) = self.shared.take() else { return (None, known) };
        let h = s.hash;
        let out = (whole || h != known).then(|| {
            let kept = if whole { &mut s.whole } else { &mut s.change };
            kept.get_or_insert_with(|| self.packet(&s.nbt, whole, comp)).clone()
        });
        self.shared = Some(s);
        (out, h)
    }

    pub fn is_still(&self) -> bool {
        self.nature.is_still()
    }
}

impl Panel {
    /// Everything of it, for somebody who does not see it yet. Gives back what tells its texts apart.
    fn show(
        &mut self,
        facts: &Facts,
        (tick, page, pages): (u64, usize, usize),
        made: &mut u32,
        comp: Option<usize>,
        send: &mut dyn FnMut(Bytes),
    ) -> Vec<u64> {
        for who in &self.members {
            send(join_team(PLAIN, who, made, comp));
        }
        self.still.iter().for_each(|b| send(b.clone()));
        let see = See { facts, tick, page, pages };
        let one = |t: &mut Part| {
            send(t.born.clone());
            let (packet, hash) = t.now(&see, true, 0, comp);
            packet.into_iter().for_each(&mut *send);
            hash
        };
        self.texts.iter_mut().map(one).collect()
    }
}

impl Thing {
    pub fn ids(&self, page: usize) -> Arc<[i32]> {
        let body = self.body.iter().flat_map(|b| &b.ids);
        body.chain(self.pages.get(page).into_iter().flat_map(|p| &p.ids)).copied().collect()
    }

    /// Entities that can be clicked.
    pub fn clickable(&self) -> impl Iterator<Item = i32> + '_ {
        self.body.iter().map(|b| b.id).chain(self.pages.iter().filter_map(|p| p.click))
    }

    pub fn eyes_at(&self) -> [f64; 3] {
        [self.at[0], self.at[1] + self.body.as_ref().map_or(0.0, |b| b.eyes), self.at[2]]
    }

    pub(crate) fn show_body(
        &self,
        facts: &Facts,
        turn: Turn,
        made: &mut u32,
        comp: Option<usize>,
        send: &mut dyn FnMut(Bytes),
    ) {
        let Some(b) = &self.body else { return };
        match &b.info {
            Info::None => {}
            Info::Same(info) => send(info.clone()),
            Info::Viewer => {
                let own: Vec<_> = facts
                    .p
                    .properties
                    .iter()
                    .filter(|p| p.0 == "textures")
                    .map(|(n, v, s)| (n.as_str(), v.as_str(), s.as_deref()))
                    .collect();
                send(info_packet(b.uuid, &profile_name(b.uuid), &own, comp));
            }
        }
        if let Some((color, who)) = &b.team {
            send(join_team(*color, who, made, comp));
        }
        b.packets.iter().for_each(|p| send(p.clone()));
        b.turn_packets(turn, comp).into_iter().for_each(send);
    }

    pub(crate) fn show_page(
        &mut self,
        facts: &Facts,
        tick: u64,
        page: usize,
        made: &mut u32,
        comp: Option<usize>,
        send: &mut dyn FnMut(Bytes),
    ) -> Vec<u64> {
        let pages = self.pages.len();
        self.pages.get_mut(page).map(|p| p.show(facts, (tick, page, pages), made, comp, send)).unwrap_or_default()
    }

    /// Whether there is something to do for it while somebody looks.
    pub fn is_busy(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.look.is_some())
            || self.pages.iter().any(|p| p.texts.iter().any(|t| !t.is_still()))
    }
}

pub fn hide(ids: &[i32], comp: Option<usize>) -> Option<Bytes> {
    (!ids.is_empty()).then(|| encode_remove_entities(ids, comp))
}

fn display(rt: &TenantRuntime, kind: &str, at: [f64; 3], (yaw, pitch): (f32, f32)) -> (i32, Bytes) {
    let id = rt.alloc_entity_id();
    let [x, y, z] = at;
    (id, encode_spawn_entity(id, Uuid::new_v4(), i32::from(type_id(kind)), x, y, z, yaw, pitch, rt.compression()))
}

/// What displays have in common.
fn display_look(w: &mut PacketWriter, up: f64, scale: f64, billboard: usize, brightness: Option<u8>, range: f64) {
    let mut vector = |i: u8, v: [f64; 3]| entry(w, i, VECTOR3, |w| v.iter().for_each(|v| w.write_f32(*v as f32)));
    vector(11, [0.0, up, 0.0]);
    vector(12, [scale; 3]);
    entry(w, 15, BYTE, |w| w.write_u8(billboard as u8));
    if let Some(b) = brightness {
        entry(w, 16, INT, |w| w.write_varint(i32::from(b) << 4 | i32::from(b) << 20));
    }
    // Clients stop at 64 blocks by themselves.
    entry(w, 17, FLOAT, |w| w.write_f32((range / 64.0 + 0.2).max(1.0) as f32));
}

fn text_look(b: &Base, up: f64) -> Vec<u8> {
    let s = b.style;
    let mut w = PacketWriter::new();
    display_look(&mut w, up, s.scale, s.billboard, s.brightness, b.range);
    entry(&mut w, 24, INT, |w| w.write_varint(if s.line_width == 0 { 1_000_000 } else { s.line_width as i32 }));
    entry(&mut w, 25, INT, |w| w.write_varint(s.background as i32));
    entry(&mut w, 26, BYTE, |w| w.write_u8((u32::from(s.opacity) * 255 / 100) as u8));
    entry(&mut w, 27, BYTE, |w| {
        w.write_u8(u8::from(s.shadow) | u8::from(s.see_through) << 1 | [0, 8, 16][s.alignment])
    });
    w.into_bytes()
}

/// Whether an item looks like a whole block.
fn is_cube(item: &ItemStack) -> bool {
    let name = atomic_protocol::items::item_name(item.item_id);
    atomic_data::default_state_by_name(name.trim_start_matches("minecraft:"))
        .is_some_and(atomic_data::state_props::full_block)
}

/// The entity clicks go to where there is nothing else to click.
fn click_box(rt: &TenantRuntime, at: [f64; 3], width: f64, height: f64) -> (i32, [Bytes; 2]) {
    let (id, born) = display(rt, "interaction", at, (0.0, 0.0));
    let look = data(id, rt.compression(), |w| {
        entry(w, 8, FLOAT, |w| w.write_f32(width as f32));
        entry(w, 9, FLOAT, |w| w.write_f32(height as f32));
        // The arm swings.
        entry(w, 10, BOOL, |w| w.write_bool(true));
    });
    (id, [born, look])
}

fn panel(rt: &TenantRuntime, lines: &[Line], actions: &[Action], b: &Base) -> Panel {
    let comp = rt.compression();
    let s = b.style;
    let natural = TEXT * s.scale;
    let made: Vec<(&Line, Content)> = lines.iter().filter_map(|l| Some((l, l.content().ok()?))).collect();
    // Entities are made before anybody knows where they go, because their height counts.
    let mut out = Panel { actions: actions.to_vec(), ..Panel::default() };
    let heights: Vec<f64> = made
        .iter()
        .map(|(l, c)| {
            l.height.unwrap_or_else(|| match c {
                Content::Text(_) => natural,
                Content::Icon(_) => 0.6,
                Content::Head(_, size) => 0.7 * size * s.scale,
                Content::Entity(kind, nbt) => {
                    let x = Extras { scale: s.scale, ..Extras::default() };
                    make(rt, 0, Uuid::nil(), kind, nbt, [0.0; 3], (0.0, 0.0), &x).height + 0.1
                }
            })
        })
        .collect();
    let total: f64 = heights.iter().sum();
    let mut top = if b.from_bottom { total } else { 0.0 };
    let bottom = top - total;
    out.height = total;
    // Lines that are where they would be anyway go into one entity.
    let mut open: Option<(Vec<Words>, Nature, f64)> = None;
    let mut width: f64 = 0.5;
    let close = |open: &mut Option<(Vec<Words>, Nature, f64)>, out: &mut Panel| {
        if let Some((lines, nature, up)) = open.take() {
            text(rt, out, b, b.at, lines, nature, up);
        }
    };
    for ((line, content), height) in made.into_iter().zip(heights) {
        top -= height;
        let at = [b.at[0] + line.x, b.at[1], b.at[2] + line.z];
        let there = [at[0], at[1] + top, at[2]];
        match content {
            Content::Text(words) => {
                width = width.max(words.plain().chars().count() as f64 * 0.15 * s.scale);
                let nature = words.nature();
                let aside = line.x != 0.0 || line.z != 0.0 || (height - natural).abs() > 1.0e-6;
                if aside {
                    close(&mut open, &mut out);
                    text(rt, &mut out, b, at, vec![words], nature, top);
                    continue;
                }
                match &mut open {
                    // What changes is sent alone, unless they share a background.
                    Some((lines, n, up)) if s.background != 0 || nature.is_still() && n.is_still() => {
                        lines.push(words);
                        (*n, *up) = (n.and(nature), top);
                    }
                    _ => {
                        close(&mut open, &mut out);
                        open = Some((vec![words], nature, top));
                    }
                }
                continue;
            }
            Content::Icon(item) => {
                let there = [at[0], at[1] + top - if is_cube(&item) { 0.0 } else { FLOATING }, at[2]];
                // It sits on something without a look, so that neither water nor gravity takes it along.
                let (seat, born) = display(rt, "item_display", there, (0.0, 0.0));
                let (id, icon) = display(rt, "item", there, (0.0, 0.0));
                out.still.extend([born, icon]);
                out.still.push(data(id, comp, |w| {
                    entry(w, 5, BOOL, |w| w.write_bool(true));
                    entry(w, 8, ITEM, |w| write_slot(w, item));
                }));
                out.still.push(encode_set_passengers(seat, &[id], comp));
                out.ids.extend([id, seat]);
            }
            Content::Head(item, size) => {
                let block = atomic_protocol::items::item_name(item.item_id);
                let skull = block.ends_with("_head") || block.ends_with("_skull");
                let side = 0.6 * size * s.scale;
                // A head fills the lower half of its block, everything else all of it.
                let (scale, up) = if skull { (side * 2.0, side / 2.0) } else { (side, 0.0) };
                let middle = [at[0], at[1] + top + height / 2.0, at[2]];
                let (id, born) = display(rt, "item_display", middle, (b.yaw, 0.0));
                out.still.push(born);
                out.still.push(data(id, comp, |w| {
                    // Upright, but towards whoever looks if the text does that.
                    display_look(w, up, scale, usize::from(s.billboard != 0), s.brightness, b.range);
                    if !is_cube(&item) {
                        // Only the fronts of whole blocks are where the front of a text is.
                        entry(w, 13, QUATERNION, |w| [0.0, 1.0, 0.0, 0.0].iter().for_each(|v| w.write_f32(*v)));
                    }
                    entry(w, 23, ITEM, |w| write_slot(w, item));
                }));
                out.ids.push(id);
            }
            Content::Entity(kind, nbt) => {
                let (id, uuid) = (rt.alloc_entity_id(), Uuid::new_v4());
                let x = Extras { scale: s.scale, ..Extras::default() };
                let e = make(rt, id, uuid, &kind, &nbt, there, (b.yaw, 0.0), &x);
                out.still.extend(e.packets);
                out.ids.push(id);
                if e.alive {
                    out.members.push(e.member);
                }
            }
        }
        close(&mut open, &mut out);
    }
    close(&mut open, &mut out);
    if !actions.is_empty() {
        let (id, packets) = click_box(rt, [b.at[0], b.at[1] + bottom, b.at[2]], width.min(2.0), total.max(0.25));
        out.still.extend(packets);
        out.ids.push(id);
        out.click = Some(id);
    }
    out
}

/// Another entity with text. Its place is where the whole panel turns, and `up` where its lowest line is.
fn text(rt: &TenantRuntime, out: &mut Panel, b: &Base, at: [f64; 3], lines: Vec<Words>, nature: Nature, up: f64) {
    if lines.iter().all(|l| *l == Words::default()) {
        return;
    }
    let (id, born) = display(rt, "text_display", at, (b.yaw, b.pitch));
    let every = if nature.moving { FRAME } else { b.every };
    out.ids.push(id);
    out.texts.push(Part { id, born, look: text_look(b, up), lines, nature, every, shared: None });
}

/// The NPC as it is shown, and whether its skin still has to be found.
pub fn npc(rt: &TenantRuntime, n: &Npc, key: u32, world: World, name: &str) -> (Thing, bool) {
    let comp = rt.compression();
    let at = [n.at.x, n.at.y, n.at.z];
    let (id, uuid) = (rt.alloc_entity_id(), Uuid::new_v4());
    let mut nbt = n.data.as_deref().and_then(|d| parse_snbt_compound(d).ok()).unwrap_or_default();
    if n.baby {
        nbt.put("IsBaby", Tag::Byte(1));
        nbt.put("Age", Tag::Int(-24000));
    }
    let equipment =
        n.equipment.iter().filter_map(|(slot, item)| Some((*slot as u8, parse_item_arg(item).ok()?))).collect();
    let flags = u8::from(n.pose == 1) << 1 | u8::from(n.invisible) << 5 | u8::from(n.glowing.is_some()) << 6;
    let x = Extras { scale: n.scale, flags, pose: POSES[n.pose].1, equipment };
    let made = make(rt, id, uuid, &n.kind, &nbt, at, (n.at.yaw, n.at.pitch), &x);
    let mut packets = made.packets;
    let mut ids = vec![id];
    let (mut height, mut eyes) = (made.height, made.eyes);
    if n.pose == SITTING && made.alive {
        let (seat, born) = display(rt, "item_display", at, (n.at.yaw, 0.0));
        packets.extend([born, encode_set_passengers(seat, &[id], comp)]);
        ids.push(seat);
        (height, eyes) = (height - 0.6 * n.scale, eyes - 0.6 * n.scale);
    }
    let mut missing = false;
    let info = match (n.kind.as_str(), n.skin.as_deref()) {
        ("player", Some(VIEWER)) => Info::Viewer,
        ("player", source) => {
            let root = rt.home.as_ref().map(|h| h.layout.root.clone()).unwrap_or_default();
            let skin = source.and_then(|s| skins::known(&root, s, n.slim));
            missing = source.is_some() && skin.is_none();
            let own: Vec<_> = skin.iter().map(|s| ("textures", s.value.as_str(), Some(s.signature.as_str()))).collect();
            Info::Same(info_packet(uuid, &profile_name(uuid), &own, comp))
        }
        _ => Info::None,
    };
    let style = Style::default();
    let base = Base {
        at: [at[0], at[1] + height + (made.width * GAP).clamp(0.25, 1.0) + n.name_height, at[2]],
        yaw: 0.0,
        pitch: 0.0,
        style: &style,
        from_bottom: true,
        every: 20,
        range: n.common.view_distance,
    };
    let lines: Vec<Line> = n.name.iter().map(|l| Line { text: l.clone(), ..Line::default() }).collect();
    let mut above = panel(rt, &lines, &[], &base);
    above.actions = n.actions.clone();
    if !made.alive && !n.actions.is_empty() {
        let (click, packets) = click_box(rt, at, 1.0, height.max(0.5));
        above.still.extend(packets);
        above.ids.push(click);
        above.click = Some(click);
    }
    let rest = (n.at.yaw, n.at.pitch);
    let team = made.alive.then(|| (n.glowing.unwrap_or(PLAIN), made.member));
    let look = n.look.map(|r| (r, n.look_at == 1));
    let mut body = Body { id, uuid, info, team, packets, ids, alive: made.alive, eyes, look, rest, now: [0; 3] };
    body.now = body.turn([0.0; 3], None);
    let (dim, size) = (world.dimension(n.dim), height + 1.0);
    let thing = Thing {
        key,
        sort: Sort::Npc,
        world,
        name: name.into(),
        dim,
        at,
        common: n.common.clone(),
        size,
        body: Some(body),
        pages: vec![above],
        seen_by: Vec::new(),
    };
    (thing, missing)
}

pub fn hologram(rt: &TenantRuntime, h: &Hologram, key: u32, world: World, name: &str) -> Thing {
    let at = [h.at.x, h.at.y, h.at.z];
    let base = Base {
        at,
        yaw: h.at.yaw,
        pitch: h.at.pitch,
        style: &h.style,
        from_bottom: h.from_bottom,
        every: h.update_interval,
        range: h.common().view_distance,
    };
    let pages: Vec<Panel> = h.pages.iter().map(|p| panel(rt, &p.lines, &p.actions, &base)).collect();
    let tallest = pages.iter().map(|p| p.height).fold(0.0, f64::max);
    let (dim, size) = (world.dimension(h.dim), 2.0 + tallest);
    Thing {
        key,
        sort: Sort::Hologram,
        world,
        name: name.into(),
        dim,
        at,
        common: h.common.clone(),
        size,
        body: None,
        pages,
        seen_by: Vec::new(),
    }
}
