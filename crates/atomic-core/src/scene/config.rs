//! `npcs.toml` and `holograms.toml`: what stands in a World without being part of the game.
//!
//! Commands and files say the same things with the same words: a setting is changed with [`Entry::set`], whether its
//! value was typed or read.

use super::words::{Words, hex};
use crate::vanilla::cmd_items::parse_item_arg;
use crate::vanilla::entity_data::VANILLA_ENTITY_TYPES;
use crate::vanilla::english::english;
use crate::vanilla::nbt::{Compound, parse_snbt_compound};
use crate::vanilla::server_state::FORMATS;
use crate::worlds::config::Spot;
use atomic_protocol::items::ItemStack;
use atomic_world::DimensionKind;
use std::collections::BTreeMap;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

pub const NPCS: &str = "npcs.toml";
pub const HOLOGRAMS: &str = "holograms.toml";
/// Of a page or a name.
pub const LINES: usize = 128;
/// Bytes of a line or a command.
const LENGTH: usize = 4000;

/// Name of a setting, whether it is text even if it looks like a number, and what it is about.
pub type Setting = (&'static str, bool, &'static str);

pub const NPC_SETTINGS: [Setting; 19] = [
    ("type", true, "player, or any entity such as villager"),
    ("skin", true, "The name of a player, the address of an image, or viewer"),
    ("slim", false, "Whether the image of the skin has slim arms"),
    ("look", false, "Follow players this many blocks away with the head, or false"),
    ("look_at", true, "closest: the closest player. each: everybody sees it look at them"),
    ("pose", true, "standing, sneaking, sitting, sleeping, swimming or gliding"),
    ("glowing", true, "true, or a color such as gold"),
    ("scale", false, "0.0625 to 16"),
    ("baby", false, "true or false"),
    ("invisible", false, "true or false"),
    ("data", true, "NBT as in /summon, such as {VillagerData:{profession:farmer}}"),
    ("name_height", false, "Moves the name up or down by some blocks"),
    ("view_distance", false, "Shown up to this many blocks away"),
    ("permission", true, "Only those who have it see this"),
    ("cooldown", false, "Seconds before the same player can click again"),
    ("order", true, "What a click does: all, random or sequential"),
    ("clickable", false, "Whether plugins hear of clicks on it even if nothing happens then"),
    ("plugin", true, "The plugin that may change it"),
    ("shown", false, "false hides it from everybody"),
];

pub const HOLOGRAM_SETTINGS: [Setting; 20] = [
    ("billboard", true, "center, vertical, horizontal or fixed: how it turns to who looks"),
    ("yaw", false, "Where it faces with billboard fixed, and where heads and entities look"),
    ("pitch", false, "How it leans with billboard fixed. 90 and -90 lie flat"),
    ("background", true, "none, default, #rrggbb or #aarrggbb"),
    ("shadow", false, "Whether letters have a shadow"),
    ("see_through", false, "Whether it can be seen through blocks"),
    ("alignment", true, "center, left or right"),
    ("scale", false, "0.1 to 20"),
    ("opacity", false, "10 to 100 percent"),
    ("brightness", true, "0 to 15, or world for the light of the place"),
    ("line_width", false, "Longer lines are wrapped after so many pixels. 0 for never"),
    ("origin", true, "top or bottom: which end stays when lines are added"),
    ("view_distance", false, "Shown up to this many blocks away"),
    ("update_interval", false, "Ticks between two looks at values such as {ONLINE}"),
    ("permission", true, "Only those who have it see this"),
    ("cooldown", false, "Seconds before the same player can click again"),
    ("order", true, "What a click does: all, random or sequential"),
    ("clickable", false, "Whether plugins hear of clicks on it even if nothing happens then"),
    ("plugin", true, "The plugin that may change it"),
    ("shown", false, "false hides it from everybody"),
];

/// By the number clients have for them; sitting is done with a seat.
pub const POSES: [(&str, u8); 6] =
    [("standing", 0), ("sneaking", 5), ("sitting", 0), ("sleeping", 2), ("swimming", 3), ("gliding", 1)];
pub const SITTING: usize = 2;
pub const SLOTS: [&str; 8] = ["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"];
pub const CLICKS: [&str; 5] = ["any", "left", "right", "shift_left", "shift_right"];
pub const ORDERS: [&str; 3] = ["all", "random", "sequential"];
pub const BILLBOARDS: [&str; 4] = ["fixed", "vertical", "horizontal", "center"];
const ALIGNMENTS: [&str; 3] = ["center", "left", "right"];
const LOOKS: [&str; 2] = ["closest", "each"];

/// What a click can do, and what it needs for that.
pub const VERBS: [(&str, &str); 12] = [
    ("command", "The player runs a command"),
    ("console", "The console runs a command"),
    ("message", "The player reads something in the chat"),
    ("actionbar", "The player reads something above the hotbar"),
    ("title", "Big letters on the screen. A | begins the line below"),
    ("sound", "entity.villager.yes [volume] [pitch]"),
    ("teleport", "x y z [yaw pitch] [world]"),
    ("connect", "Go to another Service or Instance"),
    ("permission", "Nothing after this happens without it"),
    ("page", "Turn a hologram to this page"),
    ("next_page", "Turn a hologram to the next page"),
    ("previous_page", "Turn a hologram to the page before"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    /// Place in [`CLICKS`].
    pub click: usize,
    /// Place in [`VERBS`].
    pub verb: usize,
    pub value: String,
    /// Who does not have it is passed over.
    pub permission: Option<String>,
    /// Ticks.
    pub delay: u32,
}

/// What NPCs and holograms have in common.
#[derive(Clone, Debug, PartialEq)]
pub struct Common {
    pub shown: bool,
    pub view_distance: f64,
    pub permission: Option<String>,
    /// Seconds.
    pub cooldown: f64,
    pub order: usize,
    pub clickable: bool,
    /// Who may change it besides people.
    pub plugin: Option<String>,
}

impl Default for Common {
    fn default() -> Self {
        Self {
            shown: true,
            view_distance: 48.0,
            permission: None,
            cooldown: 0.0,
            order: 0,
            clickable: false,
            plugin: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Npc {
    pub at: Spot,
    pub dim: DimensionKind,
    pub kind: String,
    /// From top to bottom.
    pub name: Vec<String>,
    pub skin: Option<String>,
    pub slim: bool,
    pub look: Option<f64>,
    pub look_at: usize,
    pub pose: usize,
    /// White when it only says true.
    pub glowing: Option<u8>,
    pub scale: f64,
    pub baby: bool,
    pub invisible: bool,
    pub data: Option<String>,
    pub equipment: BTreeMap<usize, String>,
    pub name_height: f64,
    pub common: Common,
    pub actions: Vec<Action>,
}

impl Default for Npc {
    fn default() -> Self {
        Self {
            at: Spot::default(),
            dim: DimensionKind::Overworld,
            kind: "player".into(),
            name: Vec::new(),
            skin: None,
            slim: false,
            look: Some(8.0),
            look_at: 0,
            pose: 0,
            glowing: None,
            scale: 1.0,
            baby: false,
            invisible: false,
            data: None,
            equipment: BTreeMap::new(),
            name_height: 0.0,
            common: Common::default(),
            actions: Vec::new(),
        }
    }
}

/// How text of a hologram looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub billboard: usize,
    /// With its opacity in the first byte; 0 for none.
    pub background: u32,
    pub shadow: bool,
    pub see_through: bool,
    pub alignment: usize,
    pub scale: f64,
    /// Percent.
    pub opacity: u8,
    /// `None` for the light of the place.
    pub brightness: Option<u8>,
    pub line_width: u32,
}

/// What Minecraft puts behind such text.
const DEFAULT_BACKGROUND: u32 = 0x4000_0000;

impl Default for Style {
    fn default() -> Self {
        Self {
            billboard: 3,
            background: 0,
            shadow: true,
            see_through: false,
            alignment: 0,
            scale: 1.0,
            opacity: 100,
            brightness: Some(15),
            line_width: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub text: String,
    pub height: Option<f64>,
    pub x: f64,
    pub z: f64,
}

/// What a line of a hologram is.
pub enum Content {
    Text(Words),
    /// Turns and floats like something that lies around.
    Icon(ItemStack),
    /// With its size: 1 for a large one.
    Head(ItemStack, f64),
    Entity(String, Compound),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub lines: Vec<Line>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hologram {
    pub at: Spot,
    pub dim: DimensionKind,
    /// `at` is the lowest point.
    pub from_bottom: bool,
    pub style: Style,
    /// Ticks.
    pub update_interval: u32,
    pub common: Common,
    /// There is always at least one.
    pub pages: Vec<Page>,
}

impl Default for Hologram {
    fn default() -> Self {
        Self {
            at: Spot::default(),
            dim: DimensionKind::Overworld,
            from_bottom: false,
            style: Style::default(),
            update_interval: 20,
            common: Common::default(),
            pages: vec![Page::default()],
        }
    }
}

fn yes_or_no(name: &str, v: &str) -> Result<bool, String> {
    match v {
        "true" | "on" | "yes" => Ok(true),
        "false" | "off" | "no" => Ok(false),
        _ => Err(format!("{name} is true or false, not {v}")),
    }
}

pub fn number(name: &str, v: &str, min: f64, max: f64) -> Result<f64, String> {
    v.parse()
        .ok()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{name} is a number from {min} to {max}, not {v}"))
}

fn one_of(name: &str, v: &str, all: &[&str]) -> Result<usize, String> {
    all.iter()
        .position(|a| a.eq_ignore_ascii_case(v))
        .ok_or_else(|| format!("{name} is one of {}, not {v}", all.join(", ")))
}

pub fn permission(v: &str) -> Result<String, String> {
    if crate::permissions::valid_permission(v) {
        Ok(v.into())
    } else {
        Err(format!("{v} is no permission. It is lower case words with dots, such as shop.buy"))
    }
}

/// Entities an NPC can be.
pub fn kinds() -> impl Iterator<Item = &'static str> {
    // Without a look of their own, or only there for others.
    const NOT: [&str; 7] =
        ["fishing_bobber", "lightning_bolt", "leash_knot", "marker", "interaction", "painting", "text_display"];
    VANILLA_ENTITY_TYPES.iter().filter(|t| t.tracking_range > 0 && !NOT.contains(&t.name)).map(|t| t.name)
}

pub fn kind(v: &str) -> Result<String, String> {
    let name = v.trim_start_matches("minecraft:").to_ascii_lowercase();
    if kinds().any(|k| k == name) {
        Ok(name)
    } else {
        Err(format!("There is nothing like {v} here. It is player or an entity such as villager"))
    }
}

/// `x y z [yaw pitch] [world]`
pub fn place(value: &str) -> Option<(Spot, Option<&str>)> {
    let words: Vec<&str> = value.split_whitespace().collect();
    let count = if matches!(words.len(), 4 | 6) { words.len() - 1 } else { words.len() };
    let l: Option<Vec<f64>> = words[..count].iter().map(|w| w.parse().ok()).collect();
    let l = l.filter(|l| matches!(l.len(), 3 | 5))?;
    let turn = |i: usize| l.get(i).map_or(0.0, |v| *v as f32);
    let spot = Spot { x: l[0], y: l[1], z: l[2], yaw: turn(3), pitch: turn(4) };
    spot.is_possible().then(|| (spot, words.get(count).copied()))
}

/// Number, volume and pitch.
pub fn sound(value: &str) -> Result<(i32, f32, f32), String> {
    let mut words = value.split_whitespace();
    let name = words.next().unwrap_or("");
    let id = atomic_data::sound_event_id(name.trim_start_matches("minecraft:"))
        .ok_or_else(|| format!("There is no sound {name}"))?;
    let mut next = |what: &str| words.next().map_or(Ok(1.0), |w| number(what, w, 0.0, 100.0));
    Ok((id, next("volume")? as f32, next("pitch")? as f32))
}

impl Action {
    pub fn new(click: &str, verb: &str, value: &str) -> Result<Self, String> {
        let click = one_of("The click", click, &CLICKS)?;
        let verb = one_of("What it does", verb, &VERBS.map(|v| v.0))?;
        let (name, about) = VERBS[verb];
        let value = value.trim();
        if value.is_empty() && !name.ends_with("_page") {
            return Err(format!("{name} needs something behind it: {about}"));
        }
        if value.len() > LENGTH {
            return Err("That is too long".into());
        }
        match name {
            "message" | "actionbar" => drop(Words::parse(value)?),
            "title" => value.splitn(2, '|').try_for_each(|w| Words::parse(w).map(drop))?,
            "sound" => drop(sound(value)?),
            "teleport" => drop(place(value).ok_or_else(|| format!("teleport is {about}, not {value}"))?),
            "permission" => drop(permission(value)?),
            // `shop:2` is a page of another hologram.
            "page" => drop(number(name, value.rsplit_once(':').map_or(value, |v| v.1), 1.0, 1000.0)?),
            _ => {}
        }
        let value = match name {
            "command" | "console" => value.trim_start_matches('/'),
            "next_page" | "previous_page" if value == "true" => "",
            _ => value,
        };
        // Names of holograms and Worlds are lower case, however somebody types them.
        let value = match name {
            "page" | "next_page" | "previous_page" | "teleport" => value.to_ascii_lowercase(),
            _ => value.into(),
        };
        Ok(Self { click, verb, value, ..Self::default() })
    }

    pub fn verb(&self) -> &'static str {
        VERBS[self.verb].0
    }

    fn read(t: &toml::Table) -> Result<Self, String> {
        let mut verbs = t.iter().filter(|(k, _)| VERBS.iter().any(|v| v.0 == *k));
        let (first, second) = (verbs.next(), verbs.next());
        // `permission` is something an action can need, too.
        let main = match (first, second) {
            (Some(one), None) => Some(one),
            (Some(one), Some(two)) if verbs.next().is_none() => match (one.0.as_str(), two.0.as_str()) {
                ("permission", _) => Some(two),
                (_, "permission") => Some(one),
                _ => None,
            },
            _ => None,
        };
        let (verb, value) =
            main.ok_or_else(|| format!("an action needs exactly one of {}", VERBS.map(|v| v.0).join(", ")))?;
        let mut a = Self::new("any", verb, &plain(verb, value)?)?;
        for (k, v) in t.iter().filter(|(k, _)| *k != verb) {
            let v = plain(k, v)?;
            match k.as_str() {
                "click" => a.click = one_of(k, &v, &CLICKS)?,
                "permission" => a.permission = Some(permission(&v)?),
                "delay" => a.delay = number(k, &v, 0.0, 72_000.0)? as u32,
                _ => return Err(format!("an action has no {k}")),
            }
        }
        Ok(a)
    }

    fn write(&self) -> InlineTable {
        let mut t = InlineTable::new();
        t.insert("click", CLICKS[self.click].into());
        t.insert(self.verb(), if self.value.is_empty() { true.into() } else { self.value.as_str().into() });
        if let Some(p) = &self.permission {
            t.insert("permission", p.as_str().into());
        }
        if self.delay > 0 {
            t.insert("delay", i64::from(self.delay).into());
        }
        t
    }
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} {}", CLICKS[self.click], self.verb(), self.value)?;
        if let Some(p) = &self.permission {
            write!(f, " (needs {p})")?;
        }
        if self.delay > 0 {
            write!(f, " (after {} ticks)", self.delay)?;
        }
        Ok(())
    }
}

/// `Ok(false)` when it is a setting of somebody else.
type Known = Result<bool, String>;

impl Common {
    fn set(&mut self, name: &str, value: Option<&str>) -> Known {
        let d = Self::default();
        match name {
            "shown" => self.shown = value.map_or(Ok(d.shown), |v| yes_or_no(name, v))?,
            "view_distance" => {
                self.view_distance = value.map_or(Ok(d.view_distance), |v| number(name, v, 2.0, 512.0))?
            }
            "permission" => self.permission = value.filter(|v| *v != "none").map(permission).transpose()?,
            "cooldown" => self.cooldown = value.map_or(Ok(d.cooldown), |v| number(name, v, 0.0, 1.0e6))?,
            "order" => self.order = value.map_or(Ok(d.order), |v| one_of(name, v, &ORDERS))?,
            "clickable" => self.clickable = value.map_or(Ok(false), |v| yes_or_no(name, v))?,
            "plugin" => {
                if let Some(v) = value.filter(|v| !crate::commands::typed::valid_name(v)) {
                    return Err(format!("{v} is no name of a plugin"));
                }
                self.plugin = value.filter(|v| *v != "none").map(Into::into);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn get(&self, name: &str) -> Option<String> {
        let d = Self::default();
        match name {
            "shown" => (!self.shown).then(|| "false".into()),
            "view_distance" => unless(self.view_distance, d.view_distance),
            "permission" => self.permission.clone(),
            "cooldown" => unless(self.cooldown, d.cooldown),
            "order" => (self.order != 0).then(|| ORDERS[self.order].into()),
            "clickable" => self.clickable.then(|| "true".into()),
            "plugin" => self.plugin.clone(),
            _ => None,
        }
    }
}

fn unless(v: f64, usual: f64) -> Option<String> {
    (v != usual).then(|| v.to_string())
}

fn glow(v: &str) -> Result<Option<u8>, String> {
    let code = v.strip_prefix('&').filter(|c| c.len() == 1).and_then(|c| u8::from_str_radix(c, 16).ok());
    let named = FORMATS[..16].iter().position(|n| n.eq_ignore_ascii_case(v)).map(|i| i as u8);
    match v {
        "true" | "on" => Ok(Some(15)),
        "false" | "off" | "none" => Ok(None),
        _ => code
            .or(named)
            .map(Some)
            .ok_or_else(|| format!("glowing is true, false or one of {}, not {v}", FORMATS[..16].join(", "))),
    }
}

/// Something in `npcs.toml` or `holograms.toml`.
pub trait Entry: Clone + Default + PartialEq {
    const FILE: &'static str;
    const SETTINGS: &'static [Setting];
    fn at(&mut self) -> (&mut Spot, &mut DimensionKind);
    fn common(&self) -> &Common;
    fn actions(&self) -> impl Iterator<Item = &Action>;
    fn set_own(&mut self, name: &str, value: Option<&str>) -> Known;
    /// As it stands in the file; `None` when it is as usual.
    fn get(&self, name: &str) -> Option<String>;
    fn read_more(&mut self, key: &str, value: &toml::Value) -> Known;
    fn write_more(&self, t: &mut Table);

    /// Whether a click on it runs something as the console.
    fn runs_console(&self) -> bool {
        self.actions().any(|a| a.verb() == "console")
    }

    fn place(&self) -> (Spot, DimensionKind) {
        let mut own = self.clone();
        let (at, dim) = own.at();
        (*at, *dim)
    }

    /// `None` puts a setting back to what is usual.
    fn set(&mut self, name: &str, value: Option<&str>) -> Result<(), String> {
        if self.set_own(name, value)? {
            return Ok(());
        }
        let names: Vec<&str> = Self::SETTINGS.iter().map(|s| s.0).collect();
        Err(format!("There is no setting {name}. There are {}", names.join(", ")))
    }

    fn read(t: &toml::Table) -> Result<Self, String> {
        let mut out = Self::default();
        if !t.contains_key("at") {
            return Err("it needs a place, such as at = { x = 0.5, y = 64.0, z = 0.5 }".into());
        }
        for (key, value) in t {
            match key.as_str() {
                "at" => {
                    let spot: Spot =
                        value.clone().try_into().map_err(|e: toml::de::Error| format!("at: {}", e.message()))?;
                    if !spot.is_possible() {
                        return Err("at is outside of the world".into());
                    }
                    *out.at().0 = spot;
                }
                "dimension" => *out.at().1 = dimension(&plain(key, value)?)?,
                _ if out.read_more(key, value)? => {}
                _ => out.set(key, Some(&plain(key, value)?))?,
            }
        }
        Ok(out)
    }

    fn write(&self) -> Table {
        let mut t = Table::new();
        let (at, dim) = self.place();
        t["at"] = Item::Value(at.to_toml().into());
        if dim != DimensionKind::Overworld {
            t["dimension"] = toml_edit::value(["overworld", "the_nether", "the_end"][dim as usize]);
        }
        for (name, text, _) in Self::SETTINGS {
            // The way it is turned is in the place.
            let Some(v) = self.get(name).filter(|_| !matches!(*name, "yaw" | "pitch")) else { continue };
            t[name] = match (v.as_str(), v.parse::<i64>(), v.parse::<f64>()) {
                ("true", ..) if !*text || *name == "glowing" => toml_edit::value(true),
                ("false", ..) if !*text => toml_edit::value(false),
                (_, Ok(n), _) if !*text => toml_edit::value(n),
                (_, _, Ok(n)) if !*text => toml_edit::value(n),
                _ => toml_edit::value(v),
            };
        }
        self.write_more(&mut t);
        t
    }
}

fn dimension(v: &str) -> Result<DimensionKind, String> {
    Ok(match v {
        "overworld" => DimensionKind::Overworld,
        "the_nether" => DimensionKind::TheNether,
        "the_end" => DimensionKind::TheEnd,
        _ => return Err(format!("dimension is overworld, the_nether or the_end, not {v}")),
    })
}

/// A value as somebody would type it.
fn plain(key: &str, v: &toml::Value) -> Result<String, String> {
    Ok(match v {
        toml::Value::String(s) => s.clone(),
        toml::Value::Integer(n) => n.to_string(),
        toml::Value::Float(n) => n.to_string(),
        toml::Value::Boolean(b) => b.to_string(),
        _ => return Err(format!("{key} is a single value")),
    })
}

fn list<'a>(key: &str, v: &'a toml::Value) -> Result<&'a [toml::Value], String> {
    v.as_array().map(Vec::as_slice).ok_or_else(|| format!("{key} is a list in [ ]"))
}

fn read_actions(v: &toml::Value) -> Result<Vec<Action>, String> {
    let one = |v: &toml::Value| {
        Action::read(v.as_table().ok_or("an action is a table, such as { click = \"right\", command = \"help\" }")?)
    };
    list("actions", v)?.iter().map(one).collect()
}

/// Every value on a line of its own.
fn tall(values: impl Iterator<Item = Value>) -> Item {
    let mut a = Array::new();
    for mut v in values {
        v.decor_mut().set_prefix("\n    ");
        a.push_formatted(v);
    }
    if !a.is_empty() {
        a.set_trailing("\n");
        a.set_trailing_comma(true);
    }
    Item::Value(a.into())
}

fn write_actions(t: &mut Table, l: &[Action]) {
    if !l.is_empty() {
        t["actions"] = tall(l.iter().map(|a| a.write().into()));
    }
}

fn check_words(text: &str) -> Result<Words, String> {
    if text.len() > LENGTH || text.contains('\n') {
        return Err(format!("A line has up to {LENGTH} letters"));
    }
    Words::parse(text)
}

impl Entry for Npc {
    const FILE: &'static str = NPCS;
    const SETTINGS: &'static [Setting] = &NPC_SETTINGS;

    fn at(&mut self) -> (&mut Spot, &mut DimensionKind) {
        (&mut self.at, &mut self.dim)
    }

    fn common(&self) -> &Common {
        &self.common
    }

    fn actions(&self) -> impl Iterator<Item = &Action> {
        self.actions.iter()
    }

    fn set_own(&mut self, name: &str, value: Option<&str>) -> Known {
        let d = Self::default();
        match name {
            "type" => self.kind = value.map_or(Ok(d.kind), kind)?,
            "skin" => self.skin = value.filter(|v| *v != "none").map(super::skins::check).transpose()?,
            "slim" => self.slim = value.map_or(Ok(false), |v| yes_or_no(name, v))?,
            "look" => {
                self.look = match value {
                    None | Some("true" | "on") => d.look,
                    Some("false" | "off") => None,
                    Some(v) => Some(number(name, v, 1.0, 64.0)?),
                }
            }
            "look_at" => self.look_at = value.map_or(Ok(0), |v| one_of(name, v, &LOOKS))?,
            "pose" => self.pose = value.map_or(Ok(0), |v| one_of(name, v, &POSES.map(|p| p.0)))?,
            "glowing" => self.glowing = value.map_or(Ok(None), glow)?,
            "scale" => self.scale = value.map_or(Ok(1.0), |v| number(name, v, 0.0625, 16.0))?,
            "baby" => self.baby = value.map_or(Ok(false), |v| yes_or_no(name, v))?,
            "invisible" => self.invisible = value.map_or(Ok(false), |v| yes_or_no(name, v))?,
            "data" => {
                if let Some(v) = value {
                    parse_snbt_compound(v).map_err(|e| format!("data is NBT such as {{Size:2}}. {e}"))?;
                }
                self.data = value.map(Into::into);
            }
            "name_height" => self.name_height = value.map_or(Ok(0.0), |v| number(name, v, -16.0, 16.0))?,
            _ => return self.common.set(name, value),
        }
        Ok(true)
    }

    fn get(&self, name: &str) -> Option<String> {
        let yes = |on: bool| on.then(|| "true".to_string());
        match name {
            "type" => Some(self.kind.clone()),
            "skin" => self.skin.clone(),
            "slim" => yes(self.slim),
            "look" => match self.look {
                None => Some("false".into()),
                Some(r) => unless(r, 8.0),
            },
            "look_at" => (self.look_at != 0).then(|| LOOKS[self.look_at].into()),
            "pose" => (self.pose != 0).then(|| POSES[self.pose].0.into()),
            "glowing" => self.glowing.map(|c| if c == 15 { "true".into() } else { FORMATS[usize::from(c)].into() }),
            "scale" => unless(self.scale, 1.0),
            "baby" => yes(self.baby),
            "invisible" => yes(self.invisible),
            "data" => self.data.clone(),
            "name_height" => unless(self.name_height, 0.0),
            _ => self.common.get(name),
        }
    }

    fn read_more(&mut self, key: &str, value: &toml::Value) -> Known {
        match key {
            "name" => {
                let lines = match value {
                    toml::Value::String(s) => s.lines().map(String::from).collect(),
                    _ => list(key, value)?.iter().map(|v| plain(key, v)).collect::<Result<Vec<_>, _>>()?,
                };
                self.set_name(lines)?;
            }
            "equipment" => {
                for (slot, item) in
                    value.as_table().ok_or("equipment is a table, such as { head = \"diamond_helmet\" }")?
                {
                    self.equip(slot, Some(&plain(slot, item)?))?;
                }
            }
            "actions" => self.actions = read_actions(value)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn write_more(&self, t: &mut Table) {
        match self.name.as_slice() {
            [] => {}
            [one] => t["name"] = toml_edit::value(one.as_str()),
            more => t["name"] = tall(more.iter().map(|l| l.as_str().into())),
        }
        if !self.equipment.is_empty() {
            let mut all = InlineTable::new();
            for (slot, item) in &self.equipment {
                all.insert(SLOTS[*slot], item.as_str().into());
            }
            t["equipment"] = Item::Value(all.into());
        }
        write_actions(t, &self.actions);
    }
}

impl Npc {
    pub fn set_name(&mut self, lines: Vec<String>) -> Result<(), String> {
        if lines.len() > LINES {
            return Err(format!("A name has up to {LINES} lines"));
        }
        // Items and heads work here, too.
        lines.iter().try_for_each(|l| Line::new(l).map(drop))?;
        self.name = lines;
        Ok(())
    }

    pub fn equip(&mut self, slot: &str, item: Option<&str>) -> Result<(), String> {
        let slot = one_of("The slot", slot, &SLOTS)?;
        match item.filter(|i| *i != "none") {
            Some(item) => {
                parse_item_arg(item).map_err(|e| format!("{item}: {}", english(&e)))?;
                self.equipment.insert(slot, item.into());
            }
            None => drop(self.equipment.remove(&slot)),
        }
        Ok(())
    }
}

impl Entry for Hologram {
    const FILE: &'static str = HOLOGRAMS;
    const SETTINGS: &'static [Setting] = &HOLOGRAM_SETTINGS;

    fn at(&mut self) -> (&mut Spot, &mut DimensionKind) {
        (&mut self.at, &mut self.dim)
    }

    fn common(&self) -> &Common {
        &self.common
    }

    fn actions(&self) -> impl Iterator<Item = &Action> {
        self.pages.iter().flat_map(|p| &p.actions)
    }

    fn set_own(&mut self, name: &str, value: Option<&str>) -> Known {
        let (d, s) = (Style::default(), &mut self.style);
        match name {
            "billboard" => s.billboard = value.map_or(Ok(d.billboard), |v| one_of(name, v, &BILLBOARDS))?,
            "yaw" => self.at.yaw = value.map_or(Ok(0.0), |v| number(name, v, -360.0, 360.0))? as f32,
            "pitch" => self.at.pitch = value.map_or(Ok(0.0), |v| number(name, v, -90.0, 90.0))? as f32,
            "background" => {
                s.background = match value {
                    None | Some("none" | "transparent" | "false") => 0,
                    Some("default" | "true") => DEFAULT_BACKGROUND,
                    Some(v) => background(v)
                        .ok_or_else(|| format!("background is none, default, #rrggbb or #aarrggbb, not {v}"))?,
                }
            }
            "shadow" => s.shadow = value.map_or(Ok(d.shadow), |v| yes_or_no(name, v))?,
            "see_through" => s.see_through = value.map_or(Ok(d.see_through), |v| yes_or_no(name, v))?,
            "alignment" => s.alignment = value.map_or(Ok(d.alignment), |v| one_of(name, v, &ALIGNMENTS))?,
            "scale" => s.scale = value.map_or(Ok(d.scale), |v| number(name, v, 0.1, 20.0))?,
            "opacity" => {
                s.opacity = value.map_or(Ok(100.0), |v| number(name, v.trim_end_matches('%'), 10.0, 100.0))? as u8
            }
            "brightness" => {
                s.brightness = match value {
                    None => d.brightness,
                    Some("world") => None,
                    Some(v) => Some(number(name, v, 0.0, 15.0)? as u8),
                }
            }
            "line_width" => s.line_width = value.map_or(Ok(0.0), |v| number(name, v, 0.0, 100_000.0))? as u32,
            "origin" => self.from_bottom = value.map_or(Ok(0), |v| one_of(name, v, &["top", "bottom"]))? == 1,
            "update_interval" => {
                self.update_interval = value.map_or(Ok(20.0), |v| number(name, v, 1.0, 72_000.0))? as u32
            }
            _ => return self.common.set(name, value),
        }
        Ok(true)
    }

    fn get(&self, name: &str) -> Option<String> {
        let (s, d) = (&self.style, Style::default());
        let differs = |on: bool, usual: bool| (on != usual).then(|| on.to_string());
        match name {
            "billboard" => (s.billboard != d.billboard).then(|| BILLBOARDS[s.billboard].into()),
            "yaw" => (self.at.yaw != 0.0).then(|| self.at.yaw.to_string()),
            "pitch" => (self.at.pitch != 0.0).then(|| self.at.pitch.to_string()),
            "background" => match s.background {
                0 => None,
                DEFAULT_BACKGROUND => Some("default".into()),
                b if b >> 24 == 0xFF => Some(format!("#{:06x}", b & 0xFF_FFFF)),
                b => Some(format!("#{b:08x}")),
            },
            "shadow" => differs(s.shadow, d.shadow),
            "see_through" => differs(s.see_through, d.see_through),
            "alignment" => (s.alignment != 0).then(|| ALIGNMENTS[s.alignment].into()),
            "scale" => unless(s.scale, 1.0),
            "opacity" => (s.opacity != 100).then(|| s.opacity.to_string()),
            "brightness" => {
                (s.brightness != d.brightness).then(|| s.brightness.map_or("world".into(), |b| b.to_string()))
            }
            "line_width" => (s.line_width != 0).then(|| s.line_width.to_string()),
            "origin" => self.from_bottom.then(|| "bottom".into()),
            "update_interval" => (self.update_interval != 20).then(|| self.update_interval.to_string()),
            _ => self.common.get(name),
        }
    }

    fn read_more(&mut self, key: &str, value: &toml::Value) -> Known {
        match key {
            "lines" => self.pages[0].lines = read_lines(value)?,
            "actions" => self.pages[0].actions = read_actions(value)?,
            "pages" => {
                let mut pages = Vec::new();
                for (i, page) in list(key, value)?.iter().enumerate() {
                    let bad = |e: String| format!("page {}: {e}", i + 1);
                    let mut new = Page::default();
                    for (key, value) in page.as_table().ok_or_else(|| bad("it is a table with lines".into()))? {
                        match key.as_str() {
                            "lines" => new.lines = read_lines(value).map_err(bad)?,
                            "actions" => new.actions = read_actions(value).map_err(bad)?,
                            _ => return Err(bad(format!("there is no {key}, only lines and actions"))),
                        }
                    }
                    pages.push(new);
                }
                if self.pages != [Page::default()] {
                    return Err("it has lines or pages, not both".into());
                }
                if !pages.is_empty() {
                    self.pages = pages;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn write_more(&self, t: &mut Table) {
        let page = |t: &mut Table, p: &Page| {
            t["lines"] = tall(p.lines.iter().map(Line::write));
            write_actions(t, &p.actions);
        };
        if let [one] = self.pages.as_slice() {
            return page(t, one);
        }
        let mut all = ArrayOfTables::new();
        for p in &self.pages {
            let mut one = Table::new();
            page(&mut one, p);
            all.push(one);
        }
        t["pages"] = Item::ArrayOfTables(all);
    }
}

fn background(v: &str) -> Option<u32> {
    match v.len() {
        7 => hex(v).map(|c| c | 0xFF00_0000),
        9 => v.strip_prefix('#').and_then(|h| u32::from_str_radix(h, 16).ok()),
        _ => None,
    }
}

impl Line {
    pub fn new(text: &str) -> Result<Self, String> {
        let line = Self { text: text.into(), ..Self::default() };
        line.content()?;
        Ok(line)
    }

    pub fn content(&self) -> Result<Content, String> {
        Content::parse(&self.text)
    }

    /// Change `height`, `x` or `z`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "height" => {
                self.height = Some(value).filter(|v| *v != "none").map(|v| number(name, v, 0.0, 16.0)).transpose()?
            }
            "x" => self.x = number(name, value, -16.0, 16.0)?,
            "z" => self.z = number(name, value, -16.0, 16.0)?,
            _ => return Err(format!("a line has text, height, x and z, but no {name}")),
        }
        Ok(())
    }

    fn read(v: &toml::Value) -> Result<Self, String> {
        let Some(t) = v.as_table() else { return Self::new(&plain("a line", v)?) };
        let mut line = Self::new(&plain("text", t.get("text").ok_or("a line needs text")?)?)?;
        for (k, v) in t.iter().filter(|(k, _)| *k != "text") {
            line.set(k, &plain(k, v)?)?;
        }
        Ok(line)
    }

    fn write(&self) -> Value {
        if self.height.is_none() && self.x == 0.0 && self.z == 0.0 {
            return self.text.as_str().into();
        }
        let mut t = InlineTable::new();
        t.insert("text", self.text.as_str().into());
        let some = |v: f64| Some(v).filter(|v| *v != 0.0);
        for (name, value) in [("height", self.height), ("x", some(self.x)), ("z", some(self.z))] {
            if let Some(v) = value {
                t.insert(name, v.into());
            }
        }
        t.into()
    }
}

fn read_lines(v: &toml::Value) -> Result<Vec<Line>, String> {
    let l = list("lines", v)?;
    if l.len() > LINES {
        return Err(format!("a page has up to {LINES} lines"));
    }
    l.iter().enumerate().map(|(i, v)| Line::read(v).map_err(|e| format!("line {}: {e}", i + 1))).collect()
}

/// `player_head (Notch)` as well as everything `/give` understands.
fn item(s: &str) -> Result<ItemStack, String> {
    let s = s.trim();
    let bad = |e: atomic_protocol::text::Text| format!("{s}: {}", english(&e));
    let Some((name, who)) = s.strip_suffix(')').and_then(|s| s.split_once('(')) else {
        let (name, more) = s.split_at(s.find(['[', ' ']).unwrap_or(s.len()));
        return parse_item_arg(&format!("{}{}", name.to_ascii_lowercase(), more.trim())).map_err(bad);
    };
    // The client finds out by itself what somebody looks like.
    let who = who.trim();
    let profile = if who.len() > 16 {
        format!("{{properties:[{{name:\"textures\",value:{who:?}}}]}}")
    } else {
        format!("{who:?}")
    };
    parse_item_arg(&format!("{}[profile={profile}]", name.trim().to_ascii_lowercase())).map_err(bad)
}

impl Content {
    pub fn parse(s: &str) -> Result<Self, String> {
        let begun = s.trim_start();
        let kind = |name: &str| {
            let rest = begun.strip_prefix('#').unwrap_or(begun);
            rest.get(..name.len()).filter(|n| n.eq_ignore_ascii_case(name))?;
            // HolographicDisplays writes `ICON:` without a # in front of it.
            rest[name.len()..]
                .strip_prefix(':')
                .filter(|_| begun.starts_with('#') || begun.starts_with("ICON"))
                .map(str::trim)
        };
        if let Some(i) = kind("ICON") {
            return Ok(Content::Icon(item(i)?));
        }
        if let Some(i) = kind("HEAD") {
            return Ok(Content::Head(item(i)?, 1.0));
        }
        if let Some(i) = kind("SMALLHEAD") {
            return Ok(Content::Head(item(i)?, 0.7));
        }
        if let Some(e) = kind("ENTITY") {
            let (name, data) = e.split_at(e.find(['{', ' ']).unwrap_or(e.len()));
            let data = data.trim();
            let nbt = if data.is_empty() { Ok(Compound::new()) } else { parse_snbt_compound(data) };
            return match self::kind(name)? {
                k if k == "player" => Err("A player cannot be a line. Make an NPC with /npc".into()),
                k => Ok(Content::Entity(k, nbt.map_err(|e| format!("{data}: {e}"))?)),
            };
        }
        check_words(if s == "{empty}" { "" } else { s }).map(Content::Text)
    }
}

/// Names of NPCs and holograms.
pub fn valid_name(name: &str) -> bool {
    !name.starts_with('/') && crate::commands::typed::valid_name(name)
}

/// Everything in a file, by name.
pub fn read<T: Entry>(text: &str) -> Result<BTreeMap<String, T>, String> {
    let all: toml::Table = text.trim_start_matches('\u{feff}').parse().map_err(|e: toml::de::Error| e.to_string())?;
    let mut out = BTreeMap::new();
    for (name, value) in &all {
        if !valid_name(name) {
            return Err(format!("{name:?} cannot be a name. Use up to 32 lower case letters, digits, - and _"));
        }
        let table = value.as_table().ok_or_else(|| format!("{name} has to be a table: [{name}]"))?;
        out.insert(name.clone(), T::read(table).map_err(|e| format!("[{name}] {e}"))?);
    }
    Ok(out)
}

/// The text of a file with one entry changed, added or taken out. Everything else stays as somebody wrote it.
pub fn write<T: Entry>(text: &str, name: &str, entry: Option<&T>) -> Result<String, String> {
    let mut doc: DocumentMut =
        text.trim_start_matches('\u{feff}').parse().map_err(|e: toml_edit::TomlError| e.to_string())?;
    match entry {
        Some(e) => {
            let mut new = e.write();
            match doc.get(name).and_then(Item::as_table) {
                Some(old) => {
                    *new.decor_mut() = old.decor().clone();
                    if let Some(at) = old.position() {
                        new.set_position(at);
                    }
                }
                None if !doc.is_empty() => new.decor_mut().set_prefix("\n"),
                None => {}
            }
            doc[name] = Item::Table(new);
        }
        None => drop(doc.remove(name)),
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NPC: &str = r##"# People of the lobby

# Knows the way
[guide]
at = { x = 1.5, y = 64.0, z = -3.0, yaw = 90.0 }
type = "player"
skin = "123"
look = 12
glowing = "gold"
name = ["&6Guide", "&7Click me"]
equipment = { mainhand = "stick", head = "leather_helmet[dyed_color=255]" }
actions = [{ click = "right", command = "/world tp farms" }, { message = "&aHi {NAME}", delay = 20, permission = "a.b" }]

[pig]
at = { x = 0.0, y = 64.0, z = 0.0 }
type = "pig"
look = false
baby = true
"##;

    #[test]
    fn npcs_come_back_from_their_file() {
        let all: BTreeMap<String, Npc> = read(NPC).unwrap();
        let guide = &all["guide"];
        assert_eq!(
            (guide.at.x, guide.at.yaw, guide.look, guide.glowing, guide.skin.as_deref()),
            (1.5, 90.0, Some(12.0), Some(6), Some("123"))
        );
        assert_eq!(
            guide.actions[0],
            Action { click: 2, verb: 0, value: "world tp farms".into(), permission: None, delay: 0 }
        );
        assert_eq!(guide.actions[1].permission.as_deref(), Some("a.b"));
        assert_eq!((all["pig"].look, all["pig"].baby), (None, true));
        let mut changed = guide.clone();
        changed.set("scale", Some("1.5")).unwrap();
        let text = write(NPC, "guide", Some(&changed)).unwrap();
        // Comments and others stay.
        assert!(
            text.starts_with("# People of the lobby\n\n# Knows the way\n[guide]\n")
                && text.contains("[pig]\nat = { x = 0.0"),
            "{text}"
        );
        let again: BTreeMap<String, Npc> = read(&text).unwrap();
        assert_eq!((&again["guide"], &again["pig"]), (&changed, &all["pig"]));
        let text = write::<Npc>(&text, "guide", None).unwrap();
        assert_eq!(read::<Npc>(&text).unwrap().len(), 1);
    }

    #[test]
    fn holograms_come_back_from_their_file() {
        let mut h = Hologram::default();
        for (k, v) in [
            ("billboard", "fixed"),
            ("yaw", "90"),
            ("background", "#80112233"),
            ("shadow", "false"),
            ("alignment", "left"),
            ("scale", "2"),
            ("opacity", "50%"),
            ("brightness", "world"),
            ("line_width", "300"),
            ("origin", "bottom"),
            ("view_distance", "100"),
            ("update_interval", "5"),
            ("permission", "a.b"),
            ("cooldown", "1.5"),
            ("order", "random"),
            ("shown", "false"),
            ("pitch", "-90"),
            ("see_through", "on"),
            ("clickable", "yes"),
            ("plugin", "shop"),
        ] {
            h.set(k, Some(v)).unwrap();
        }
        assert!(HOLOGRAM_SETTINGS.iter().all(|s| h.get(s.0).is_some()));
        h.pages[0].lines = vec![
            Line::new("&aHi").unwrap(),
            Line { height: Some(0.5), x: 1.0, ..Line::new("#ICON: DIAMOND").unwrap() },
        ];
        h.pages[0].actions.push(Action::new("any", "next_page", "").unwrap());
        let text = write("", "a", Some(&h)).unwrap();
        assert!(!text.contains("pages") && read::<Hologram>(&text).unwrap()["a"] == h, "{text}");
        h.pages.push(Page { lines: vec![Line::new("").unwrap()], ..Page::default() });
        let text = write(&text, "a", Some(&h)).unwrap();
        assert!(text.contains("[[a.pages]]") && read::<Hologram>(&text).unwrap()["a"] == h, "{text}");
        let text = write(&text, "b", Some(&Hologram::default())).unwrap();
        assert!(text.contains("\n\n[b]\n") && read::<Hologram>(&text).unwrap()["a"] == h, "{text}");
        // Back to what is usual
        HOLOGRAM_SETTINGS.iter().for_each(|s| h.set(s.0, None).unwrap());
        assert!(HOLOGRAM_SETTINGS.iter().all(|s| h.get(s.0).is_none()));
    }

    #[test]
    fn mistakes_are_named() {
        let npc = |s: &str| read::<Npc>(&format!("[a]\nat = {{ x = 0, y = 0, z = 0 }}\n{s}")).unwrap_err();
        assert_eq!(npc("colour = 1").split('.').next(), Some("[a] There is no setting colour"));
        assert!(npc("type = \"text_display\"").contains("nothing like text_display"));
        assert!(npc("actions = [{ click = \"right\" }]").contains("exactly one of command"));
        assert!(npc("actions = [{ command = \"a\", console = \"b\" }]").contains("exactly one of command"));
        assert!(npc("actions = [{ sound = \"nope\" }]").contains("no sound nope"));
        assert!(npc("name = \"{NOPE}\"").contains("no {NOPE}"));
        assert!(read::<Npc>("[a]\n").unwrap_err().contains("needs a place"));
        assert!(read::<Npc>("[A]\n").unwrap_err().contains("cannot be a name"));
        let e = read::<Hologram>("[a]\nat = { x = 0, y = 0, z = 0 }\nlines = [\"a\", \"#ICON: nope\"]").unwrap_err();
        assert!(e.starts_with("[a] line 2: nope"), "{e}");
    }

    #[test]
    fn lines_can_be_things() {
        let head = |s: &str| match Content::parse(s) {
            Ok(Content::Head(i, size)) => (atomic_protocol::items::item_name(i.item_id), size),
            _ => panic!("{s}"),
        };
        assert_eq!(head("#HEAD: PLAYER_HEAD (Notch)"), ("player_head", 1.0));
        assert_eq!(head("#smallhead: grass_block"), ("grass_block", 0.7));
        assert!(matches!(Content::parse("ICON: leather_chestplate[dyed_color=255]"), Ok(Content::Icon(_))));
        assert!(
            matches!(Content::parse("#ENTITY: PIG {Age:-1}"), Ok(Content::Entity(k, n)) if k == "pig" && n.len() == 1)
        );
        assert!(matches!(Content::parse("HEAD: not one"), Ok(Content::Text(_))));
        assert!(matches!(Content::parse("ICONS"), Ok(Content::Text(_))));
        assert!(Content::parse("#ENTITY: player").is_err());
        assert_eq!(place("1 2 3 farms").unwrap().1, Some("farms"));
        assert_eq!(place("1 2 3 90 0 farms").map(|t| (t.0.yaw, t.1)), Some((90.0, Some("farms"))));
        assert!(place("1 2").is_none() && place("1 b 3").is_none() && place("1e9 0 0").is_none());
    }
}
