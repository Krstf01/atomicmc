//! `/npc` and `/holo`, in the game and in the console.

use super::config::{
    Action, CLICKS, Entry, HOLOGRAM_SETTINGS, Hologram, LINES, Line, NPC_SETTINGS, Npc, Page, SLOTS, VERBS, kinds,
};
use super::{Kept, image};
use crate::commands::builtin::{Do, unquoted};
use crate::commands::typed::{self, Arg, Kind, Needs, Owner, Spec, Value};
use crate::permissions::{CONSOLE_ACTIONS, HOLOGRAMS, NPCS};
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::english::english;
use crate::vanilla::entity_nbt::item_nbt;
use crate::vanilla::nbt::{Tag, to_snbt};
use crate::worlds::commands::ConsoleAt;
pub use crate::worlds::commands::Who as By;
use crate::worlds::config::Spot;
use crate::worlds::make::{Say, below};
use crate::worlds::places::{SpawnPlace, describe};
use atomic_plugin_api::{ArgKind, ArgValue};
use atomic_protocol::items::ItemStack;
use atomic_world::{Dimension, World};
use std::sync::{OnceLock, Weak};

/// Texts and pictures for holograms.
pub const FILES: &str = "holograms";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneDo {
    Npc(NpcDo),
    Hologram(HologramDo),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NpcDo {
    Create,
    Remove,
    Select,
    List,
    Info,
    Copy,
    Id,
    Rename,
    Line(LineDo),
    Skin,
    /// A setting with a command of its own.
    Short(&'static str),
    Set,
    Unset,
    Equip,
    Tp,
    Here,
    Move,
    Face,
    Action(ActionDo),
    Reload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HologramDo {
    Create,
    Delete,
    Rename,
    Clone,
    List,
    Near,
    Info,
    Tp,
    Here,
    Move,
    Center,
    Align,
    Face,
    Line(LineDo),
    PageAdd,
    PageRemove,
    PageSwap,
    PageShow,
    Set,
    Unset,
    Action(ActionDo),
    ReadText,
    ReadImage,
    Reload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineDo {
    Add,
    Insert,
    Set,
    Remove,
    Swap,
    Height,
    Offset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionDo {
    Add,
    Remove,
    Clear,
    List,
    Needs,
    Delay,
}

type Said = Result<Vec<String>, String>;

/// What can stand at the end of a line: `--id guide --world farms`.
#[derive(Default)]
pub struct Pick {
    id: Option<String>,
    world: Option<String>,
}

/// Take what is picked off a line.
pub fn split_pick(line: &str) -> (String, Pick) {
    let mut pick = Pick::default();
    let mut words: Vec<&str> = line.split(' ').collect();
    while let [.., flag, value] = words.as_slice() {
        let to = match *flag {
            "--id" => &mut pick.id,
            "--world" => &mut pick.world,
            _ => break,
        };
        *to = Some(value.to_string());
        words.truncate(words.len() - 2);
    }
    (words.join(" "), pick)
}

pub fn is_one(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or("");
    specs().iter().any(|s| s.name == first)
}

pub fn specs() -> &'static [Spec] {
    static L: OnceLock<Vec<Spec>> = OnceLock::new();
    L.get_or_init(|| {
        let arg = |name: &str, kind: Kind| Arg { name: name.into(), kind, optional: false };
        let maybe = |a: Arg| Arg { optional: true, ..a };
        let choice =
            |values: Vec<&str>| Kind::Api(ArgKind::Choice { values: values.into_iter().map(Into::into).collect() });
        let word = |name: &str| arg(name, Kind::Api(ArgKind::Word));
        let text = |name: &str| arg(name, Kind::Api(ArgKind::Text));
        let count = |name: &str| arg(name, Kind::Api(ArgKind::Integer { min: Some(1), max: Some(1000) }));
        let click = || arg("click", choice(CLICKS.to_vec()));
        let verb = || arg("what", choice(VERBS.iter().map(|v| v.0).collect()));
        let spec = |name: &str, about: &str, needs: &str, run: Option<SceneDo>, args: Vec<Arg>, subs: Vec<Spec>| Spec {
            name: name.into(),
            about: about.into(),
            needs: Needs::Permission(needs.into()),
            args,
            run: run.map(|r| Owner::Server(Do::Scene(r))),
            subs,
        };

        let run = |name: &str, about: &str, what: NpcDo, args: Vec<Arg>| {
            spec(name, about, NPCS, Some(SceneDo::Npc(what)), args, vec![])
        };
        let group = |name: &str, about: &str, subs: Vec<Spec>| spec(name, about, NPCS, None, vec![], subs);
        let npc = || maybe(arg("npc", Kind::Npc));
        let setting = |l: &[super::config::Setting]| arg("setting", choice(l.iter().map(|s| s.0).collect()));
        let short = |name: &str, setting: &'static str, about: &str, kind: Kind| {
            run(name, about, NpcDo::Short(setting), vec![maybe(arg("value", kind))])
        };
        let value = || Kind::Api(ArgKind::Text);
        let yes = || Kind::Api(ArgKind::Boolean);
        let npc_subs = vec![
            run(
                "create",
                "Make an NPC where you are",
                NpcDo::Create,
                vec![word("name"), maybe(arg("type", choice(kinds().collect())))],
            ),
            run("remove", "Take an NPC away", NpcDo::Remove, vec![npc()]),
            run("select", "Work on this one, or on the closest", NpcDo::Select, vec![npc()]),
            run("list", "All NPCs of this Instance", NpcDo::List, vec![]),
            run("info", "What is set for an NPC", NpcDo::Info, vec![npc()]),
            run("copy", "One like it where you are", NpcDo::Copy, vec![maybe(word("name"))]),
            run("id", "Another name for commands", NpcDo::Id, vec![word("name")]),
            run(
                "rename",
                "What stands above its head. \\n begins another line",
                NpcDo::Rename,
                vec![maybe(text("name"))],
            ),
            group(
                "line",
                "Lines above its head",
                vec![
                    run("add", "Below the others", NpcDo::Line(LineDo::Add), vec![text("text")]),
                    run("insert", "Above this line", NpcDo::Line(LineDo::Insert), vec![count("line"), text("text")]),
                    run("set", "Something else in a line", NpcDo::Line(LineDo::Set), vec![count("line"), text("text")]),
                    run("remove", "Take a line away", NpcDo::Line(LineDo::Remove), vec![count("line")]),
                ],
            ),
            short("type", "type", "Another kind of entity", choice(kinds().collect())),
            run(
                "skin",
                "Of a player, or from the address of an image. Add slim for slim arms",
                NpcDo::Skin,
                vec![text("skin")],
            ),
            short("look", "look", "Follow the closest player with the head", value()),
            short("lookclose", "look", "The same as look", value()),
            short("glowing", "glowing", "Shine through walls, in a color", value()),
            short("pose", "pose", "Sit, sneak, sleep", choice(super::config::POSES.iter().map(|p| p.0).collect())),
            short("scale", "scale", "How large it is", value()),
            short("baby", "baby", "Small ones of mobs", yes()),
            short("data", "data", "NBT as in /summon, for everything else", value()),
            run(
                "equip",
                "Give it an item, or the one in your hand",
                NpcDo::Equip,
                vec![arg("slot", choice(SLOTS.to_vec())), maybe(text("item"))],
            ),
            run("set", "Change a setting", NpcDo::Set, vec![setting(&NPC_SETTINGS), arg("value", value())]),
            run("unset", "Put a setting back", NpcDo::Unset, vec![setting(&NPC_SETTINGS)]),
            run("tp", "Go to an NPC", NpcDo::Tp, vec![npc()]),
            run("here", "Bring it to where you are", NpcDo::Here, vec![]),
            run("move", "x y z [yaw pitch]", NpcDo::Move, vec![text("place")]),
            run("face", "Let it look at you when nobody else is near", NpcDo::Face, vec![]),
            group(
                "action",
                "What happens when somebody clicks it",
                vec![
                    run(
                        "add",
                        "Such as: right command world tp farms",
                        NpcDo::Action(ActionDo::Add),
                        vec![click(), verb(), maybe(text("value"))],
                    ),
                    run("remove", "By its number in the list", NpcDo::Action(ActionDo::Remove), vec![count("number")]),
                    run("clear", "Take all of them away", NpcDo::Action(ActionDo::Clear), vec![]),
                    run("list", "All of them", NpcDo::Action(ActionDo::List), vec![]),
                    run(
                        "permission",
                        "Only for those who have it. none for everybody",
                        NpcDo::Action(ActionDo::Needs),
                        vec![count("number"), arg("permission", Kind::Permission)],
                    ),
                    run(
                        "delay",
                        "Ticks to wait",
                        NpcDo::Action(ActionDo::Delay),
                        vec![
                            count("number"),
                            arg("ticks", Kind::Api(ArgKind::Integer { min: Some(0), max: Some(72_000) })),
                        ],
                    ),
                ],
            ),
            run("reload", "Read the files again", NpcDo::Reload, vec![]),
        ];

        let run = |name: &str, about: &str, what: HologramDo, args: Vec<Arg>| {
            spec(name, about, HOLOGRAMS, Some(SceneDo::Hologram(what)), args, vec![])
        };
        let group = |name: &str, about: &str, subs: Vec<Spec>| spec(name, about, HOLOGRAMS, None, vec![], subs);
        let holo = || arg("hologram", Kind::Hologram { page: false });
        let page = || arg("hologram", Kind::Hologram { page: true });
        let lines = |name: &str, about: &str, what: LineDo, mut args: Vec<Arg>| {
            args.insert(0, page());
            run(name, about, HologramDo::Line(what), args)
        };
        let acts = |name: &str, about: &str, what: ActionDo, mut args: Vec<Arg>| {
            args.insert(0, page());
            run(name, about, HologramDo::Action(what), args)
        };
        let number = |name: &str| arg(name, Kind::Api(ArgKind::Decimal { min: Some(-16.0), max: Some(16.0) }));
        let holo_subs = vec![
            run("create", "Make a hologram where you are", HologramDo::Create, vec![word("name"), maybe(text("text"))]),
            run("delete", "Take a hologram away", HologramDo::Delete, vec![holo()]),
            run("rename", "Another name for commands", HologramDo::Rename, vec![holo(), word("name")]),
            run("clone", "One like it where you are", HologramDo::Clone, vec![holo(), word("name")]),
            run("list", "All holograms of this Instance", HologramDo::List, vec![]),
            run("near", "Those around you", HologramDo::Near, vec![maybe(count("blocks"))]),
            run("info", "Lines, actions and settings", HologramDo::Info, vec![page()]),
            run("tp", "Go to a hologram", HologramDo::Tp, vec![holo()]),
            run("here", "Bring it to where you are", HologramDo::Here, vec![holo()]),
            run("movehere", "The same as here", HologramDo::Here, vec![holo()]),
            run("move", "x y z [yaw pitch]", HologramDo::Move, vec![holo(), text("place")]),
            run("center", "Into the middle of its block", HologramDo::Center, vec![holo()]),
            run(
                "align",
                "To the same x, y or z as another one",
                HologramDo::Align,
                vec![
                    holo(),
                    arg("axis", choice(vec!["x", "y", "z", "xz", "xy", "yz"])),
                    arg("other", Kind::Hologram { page: false }),
                ],
            ),
            run("face", "Let it stand still and face you", HologramDo::Face, vec![holo()]),
            group(
                "line",
                "Lines of a page",
                vec![
                    lines("add", "Below the others", LineDo::Add, vec![maybe(text("text"))]),
                    lines("insert", "Above this line", LineDo::Insert, vec![count("line"), maybe(text("text"))]),
                    lines("set", "Something else in a line", LineDo::Set, vec![count("line"), maybe(text("text"))]),
                    lines("remove", "Take a line away", LineDo::Remove, vec![count("line")]),
                    lines("swap", "Let two lines change places", LineDo::Swap, vec![count("line"), count("other")]),
                    lines(
                        "height",
                        "Blocks it takes up, or none for the usual",
                        LineDo::Height,
                        vec![count("line"), word("height")],
                    ),
                    lines(
                        "offset",
                        "Blocks beside the middle",
                        LineDo::Offset,
                        vec![count("line"), number("x"), number("z")],
                    ),
                ],
            ),
            lines("addline", "The same as line add", LineDo::Add, vec![maybe(text("text"))]),
            lines("insertline", "The same as line insert", LineDo::Insert, vec![count("line"), maybe(text("text"))]),
            lines("setline", "The same as line set", LineDo::Set, vec![count("line"), maybe(text("text"))]),
            lines("removeline", "The same as line remove", LineDo::Remove, vec![count("line")]),
            group(
                "page",
                "Pages, which clicks can turn",
                vec![
                    run("add", "Behind the others", HologramDo::PageAdd, vec![holo(), maybe(text("text"))]),
                    run("remove", "Such as shop:2", HologramDo::PageRemove, vec![page()]),
                    run(
                        "swap",
                        "Let two pages change places",
                        HologramDo::PageSwap,
                        vec![holo(), count("page"), count("other")],
                    ),
                    run("show", "Turn to a page yourself, such as shop:2", HologramDo::PageShow, vec![page()]),
                ],
            ),
            run(
                "set",
                "Change a setting",
                HologramDo::Set,
                vec![holo(), setting(&HOLOGRAM_SETTINGS), arg("value", value())],
            ),
            run("unset", "Put a setting back", HologramDo::Unset, vec![holo(), setting(&HOLOGRAM_SETTINGS)]),
            group(
                "action",
                "What happens when somebody clicks a page",
                vec![
                    acts(
                        "add",
                        "Such as: shop any next_page",
                        ActionDo::Add,
                        vec![click(), verb(), maybe(text("value"))],
                    ),
                    acts("remove", "By its number in the list", ActionDo::Remove, vec![count("number")]),
                    acts("clear", "Take all of them away", ActionDo::Clear, vec![]),
                    acts("list", "All of them", ActionDo::List, vec![]),
                    acts(
                        "permission",
                        "Only for those who have it. none for everybody",
                        ActionDo::Needs,
                        vec![count("number"), arg("permission", Kind::Permission)],
                    ),
                    acts(
                        "delay",
                        "Ticks to wait",
                        ActionDo::Delay,
                        vec![
                            count("number"),
                            arg("ticks", Kind::Api(ArgKind::Integer { min: Some(0), max: Some(72_000) })),
                        ],
                    ),
                ],
            ),
            run(
                "readtext",
                "Lines from a file in holograms/",
                HologramDo::ReadText,
                vec![page(), arg("file", Kind::File(FILES))],
            ),
            run(
                "readimage",
                "A PNG picture from holograms/ or an address",
                HologramDo::ReadImage,
                vec![
                    page(),
                    arg("width", Kind::Api(ArgKind::Integer { min: Some(1), max: Some(image::SIDE as i64) })),
                    arg("file", Kind::File(FILES)),
                ],
            ),
            run("reload", "Read the files again", HologramDo::Reload, vec![]),
        ];
        vec![
            spec("npc", "NPCs", NPCS, None, vec![], npc_subs),
            spec("holo", "Holograms", HOLOGRAMS, None, vec![], holo_subs.clone()),
            spec("hologram", "The same as /holo", HOLOGRAMS, None, vec![], holo_subs),
        ]
    })
}

/// An item as somebody would type it.
pub fn item_text(i: &ItemStack) -> String {
    let id = atomic_protocol::items::item_name(i.item_id);
    let nbt = item_nbt(i);
    let own = match nbt.get("components") {
        Some(Tag::Compound(c)) if !c.is_empty() => c
            .java_order()
            .into_iter()
            .map(|(k, v)| format!("{}={}", k.trim_start_matches("minecraft:"), to_snbt(v)))
            .collect::<Vec<_>>(),
        _ => return id.into(),
    };
    format!("{id}[{}]", own.join(","))
}

/// `x y z [yaw pitch]`, with `~` for where it is now.
fn moved(text: &str, was: Spot) -> Result<Spot, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let old = [was.x, was.y, was.z, f64::from(was.yaw), f64::from(was.pitch)];
    let one = |(w, old): (&&str, f64)| match w.strip_prefix('~') {
        Some("") => Some(old),
        Some(more) => more.parse::<f64>().ok().map(|v| old + v),
        None => w.parse().ok(),
    };
    let l: Option<Vec<f64>> = words.iter().zip(old).map(one).collect();
    let l = l
        .filter(|l| words.len() == l.len() && matches!(l.len(), 3 | 5))
        .ok_or_else(|| format!("A place is x y z [yaw pitch], not {text}"))?;
    let turn = |i: usize| l.get(i).map_or(old[i], |v| *v) as f32;
    let new = Spot { x: l[0], y: l[1], z: l[2], yaw: turn(3), pitch: turn(4) }.rounded();
    if new.is_possible() { Ok(new) } else { Err("That is outside of the world".into()) }
}

fn numbered<T>(l: &[T], i: usize, what: &str) -> Result<(), String> {
    match (i < l.len(), l.len()) {
        (true, _) => Ok(()),
        (_, 0) => Err(format!("There is no {what} yet")),
        (_, n) => Err(format!("There is no {what} {}. The last one is {n}", i + 1)),
    }
}

/// `shop:2` as a name and the number of a page, counted from zero.
fn paged(target: &str) -> Result<(&str, Option<usize>), String> {
    let Some((name, page)) = target.split_once(':') else { return Ok((target, None)) };
    let page: usize =
        page.parse().ok().filter(|p| *p > 0).ok_or_else(|| format!("{page} is no page. Say it like {name}:2"))?;
    Ok((name, Some(page - 1)))
}

fn change_actions(l: &mut Vec<Action>, what: ActionDo, v: &Values) -> Said {
    let i = v.number(0).saturating_sub(1);
    let one = |s: String| Ok(vec![s]);
    match what {
        ActionDo::Add => {
            if l.len() >= LINES {
                return Err(format!("{LINES} is the most"));
            }
            l.push(Action::new(&v.text(0), &v.text(1), &v.text(2))?);
            return one(format!("Action {}: {}", l.len(), l[l.len() - 1]));
        }
        ActionDo::Clear => {
            l.clear();
            return one("Nothing happens any more".into());
        }
        ActionDo::List => {
            if l.is_empty() {
                return one("Nothing happens when somebody clicks".into());
            }
            return Ok(l.iter().enumerate().map(|(i, a)| format!("{}. {a}", i + 1)).collect());
        }
        _ => numbered(l, i, "action")?,
    }
    match what {
        ActionDo::Needs => {
            l[i].permission =
                Some(v.text(1)).filter(|p| p != "none").map(|p| super::config::permission(&p)).transpose()?
        }
        ActionDo::Delay => l[i].delay = v.number(1) as u32,
        _ => return one(format!("Gone: {}", l.remove(i))),
    }
    one(format!("Action {}: {}", i + 1, l[i]))
}

fn change_lines(l: &mut Vec<Line>, what: LineDo, v: &Values) -> Result<String, String> {
    let i = v.number(0).saturating_sub(1);
    if matches!(what, LineDo::Add | LineDo::Insert) && l.len() >= LINES {
        return Err(format!("{LINES} lines are the most"));
    }
    if what != LineDo::Add {
        numbered(l, i, "line")?;
    }
    match what {
        LineDo::Add => {
            l.push(Line::new(&v.words(0).unwrap_or_default())?);
            return Ok(format!("Line {} is there", l.len()));
        }
        LineDo::Insert => l.insert(i, Line::new(&v.words(1).unwrap_or_default())?),
        LineDo::Set => l[i].text = Line::new(&v.words(1).unwrap_or_default())?.text,
        LineDo::Remove => {
            l.remove(i);
            return Ok(format!("Line {} is gone", i + 1));
        }
        LineDo::Swap => {
            let other = v.number(1).saturating_sub(1);
            numbered(l, other, "line")?;
            l.swap(i, other);
        }
        LineDo::Height => l[i].set("height", &v.text(1))?,
        LineDo::Offset => {
            l[i].set("x", &v.text(1))?;
            l[i].set("z", &v.text(2))?;
        }
    }
    Ok(format!("Line {} is changed", i + 1))
}

/// Settings that are not as usual.
fn settings<T: Entry>(e: &T) -> Option<String> {
    let l: Vec<String> = T::SETTINGS.iter().filter_map(|s| Some(format!("{} {}", s.0, e.get(s.0)?))).collect();
    (!l.is_empty()).then(|| l.join(", "))
}

/// Arguments behind the first ones.
struct Values<'a>(&'a [Option<Value>]);

impl Values<'_> {
    fn some(&self, i: usize) -> Option<String> {
        match self.0.get(i)?.as_ref()? {
            Value::Api(ArgValue::Integer(n)) => Some(n.to_string()),
            Value::Api(ArgValue::Decimal(n)) => Some(n.to_string()),
            Value::Api(ArgValue::Boolean(b)) => Some(b.to_string()),
            v => Some(v.text().to_string()),
        }
    }

    fn text(&self, i: usize) -> String {
        self.some(i).unwrap_or_default()
    }

    /// What people read. Quotes around it only keep its spaces.
    fn words(&self, i: usize) -> Option<String> {
        self.some(i).map(|s| unquoted(&s))
    }

    fn number(&self, i: usize) -> usize {
        self.text(i).parse().unwrap_or(0)
    }

    fn behind(&self, n: usize) -> Values<'_> {
        Values(self.0.get(n..).unwrap_or_default())
    }
}

/// Whoever gives a command, and where.
#[derive(Clone, Copy)]
struct Giver {
    by: By,
    /// Whether they may let a click run something as the console.
    may_all: bool,
    id: Option<uuid::Uuid>,
    /// Where new things go.
    dim: Dimension,
    at: Spot,
    /// Whether that is somebody and not the spawn.
    is_there: bool,
    eyes: f64,
}

impl TenantRuntime {
    /// Run a line of the console.
    pub fn console_scene(&self, line: &str, say: Say) -> Vec<String> {
        self.scene_line(&mut self.inner.lock(), By::Console, line, say)
    }

    pub(crate) fn scene_line(&self, g: &mut TenantInner, by: By, line: &str, say: Say) -> Vec<String> {
        let Some(home) = self.home.clone() else { return vec!["This needs server.toml or network.toml".into()] };
        let (line, pick) = split_pick(line);
        let parsed = typed::parse(specs(), &ConsoleAt { home: &home, g }, &line).map(|p| (p.spec.run, p.values));
        match parsed {
            Ok((Some(Owner::Server(Do::Scene(what))), values)) => {
                self.scene_command(g, by, what, &values, pick, say).unwrap_or_else(|why| vec![why])
            }
            Ok(_) => Vec::new(),
            Err(wrong) => vec![english(&wrong.message)],
        }
    }

    pub(crate) fn scene_command(
        &self,
        g: &mut TenantInner,
        by: By,
        what: SceneDo,
        values: &[Option<Value>],
        pick: Pick,
        say: Say,
    ) -> Said {
        let here = match &pick.world {
            Some(name) if World::valid_name(name) && g.worlds.has(World::named(name)) => Some(World::named(name)),
            Some(name) => return Err(format!("There is no World {name}, or it is not loaded")),
            None => None,
        };
        let (someone, may_all) = match by {
            By::Player(eid) => (g.players.get(&eid), g.allows_everywhere(eid, CONSOLE_ACTIONS)),
            By::Console => (None, true),
        };
        let giver = match (someone, here) {
            (Some(p), None) => {
                let at = Spot { x: p.x, y: p.y, z: p.z, yaw: p.yaw, pitch: p.pitch }.rounded();
                Giver {
                    by,
                    may_all,
                    id: Some(p.uuid),
                    dim: p.dimension,
                    at,
                    is_there: true,
                    eyes: crate::vanilla::player_move::dims(p).2,
                }
            }
            (p, here) => {
                let to = g.arrival(here.unwrap_or(World::FIRST));
                Giver { by, may_all, id: p.map(|p| p.uuid), dim: to.dim, at: to.at, is_there: false, eyes: 1.62 }
            }
        };
        let v = Values(values);
        if !matches!(what, SceneDo::Npc(NpcDo::Reload) | SceneDo::Hologram(HologramDo::Reload)) {
            self.catch_up(g);
        }
        match what {
            SceneDo::Npc(what) => self.npc_command(g, &giver, what, &v, pick.id, say),
            SceneDo::Hologram(what) => self.hologram_command(g, &giver, what, &v, say),
        }
    }

    /// Change, add or remove something for somebody. What runs commands as the console is not theirs to change if they
    /// may not: they could take away what somebody has to have for it, or bring it to where others cannot go.
    fn keep_for<T: Kept>(
        &self,
        g: &mut TenantInner,
        w: &Giver,
        world: World,
        name: &str,
        entry: Option<T>,
    ) -> Result<(), String> {
        let was = g.scene.get::<T>(world, name);
        if !w.may_all && entry.as_ref().is_some_and(|e| e.runs_console() || was.is_some_and(T::runs_console)) {
            return Err(format!(
                "Only those with {CONSOLE_ACTIONS} for the whole Network can change what runs commands as the console"
            ));
        }
        self.keep(g, world, name, entry)
    }

    /// Give something another name or World. Who has to wait goes on waiting.
    fn rename<T: Kept>(
        &self,
        g: &mut TenantInner,
        w: &Giver,
        (world, name): (World, &str),
        (to, new): (World, &str),
        e: T,
    ) -> Result<(), String> {
        self.keep_for(g, w, to, new, Some(e))?;
        g.scene.clicks.carry(&(world, T::SORT, name.into()), (to, T::SORT, new.into()));
        self.keep_for::<T>(g, w, world, name, None)
    }

    /// Change something that is there already.
    fn edit<T: Kept>(
        &self,
        g: &mut TenantInner,
        w: &Giver,
        (world, name): &(World, String),
        f: impl FnOnce(&mut T) -> Said,
    ) -> Said {
        let mut e =
            g.scene.get::<T>(*world, name).cloned().ok_or_else(|| format!("There is no {} {name}", T::TITLE))?;
        let was = e.clone();
        let said = f(&mut e)?;
        if e != was {
            self.keep_for(g, w, *world, name, Some(e))?;
        }
        Ok(said)
    }

    /// A name for something new.
    fn free<T: Kept>(g: &TenantInner, world: World, name: &str) -> Result<String, String> {
        let name = name.to_ascii_lowercase();
        if !super::config::valid_name(&name) {
            return Err(format!("{name:?} cannot be a name. Use up to 32 letters, digits, - and _"));
        }
        if g.scene.get::<T>(world, &name).is_some() {
            return Err(format!("There is a {} {name} already", T::TITLE));
        }
        Ok(name)
    }

    fn go_to<T: Kept>(&self, g: &mut TenantInner, w: &Giver, (world, name): (World, String)) -> Said {
        let By::Player(eid) = w.by else { return Err("Only somebody in the game can do this".into()) };
        let (at, kind) = g.scene.get::<T>(world, &name).map(Entry::place).ok_or("It is gone")?;
        self.send_to(
            g,
            eid,
            SpawnPlace { dim: world.dimension(kind), at: Spot { yaw: w.at.yaw, pitch: w.at.pitch, ..at } },
        );
        Ok(vec![format!("You are at {name}")])
    }

    /// Give something a new place, in another World as well.
    fn put<T: Kept>(
        &self,
        g: &mut TenantInner,
        w: &Giver,
        (world, name): &(World, String),
        dim: Dimension,
        at: Spot,
    ) -> Said {
        let mut e = g.scene.get::<T>(*world, name).cloned().ok_or("It is gone")?;
        *e.at().0 = at;
        *e.at().1 = dim.kind;
        if dim.world == *world {
            self.keep_for(g, w, *world, name, Some(e))?;
        } else {
            Self::free::<T>(g, dim.world, name)?;
            self.rename(g, w, (*world, name), (dim.world, name), e)?;
        }
        Ok(vec![format!("{name} is at {at} in {} now", describe(dim))])
    }

    fn names<T: Kept>(g: &TenantInner, about: impl Fn(&T) -> String) -> Vec<String> {
        let mut out = Vec::new();
        for (world, folder) in &g.scene.worlds {
            for (name, e) in &T::shelf(folder).all {
                let hidden = if e.common().shown { "" } else { ", hidden" };
                out.push(format!(
                    "{name}: {} at {} in {}{hidden}",
                    about(e),
                    e.place().0,
                    describe(world.dimension(e.place().1))
                ));
            }
            out.extend(T::shelf(folder).broken.iter().map(|why| format!("{}: {why}", world.name())));
        }
        out
    }

    fn reload_all(&self, g: &mut TenantInner) -> Said {
        let worlds: Vec<World> = g.scene.worlds.keys().copied().collect();
        let mut changed = 0;
        for w in worlds {
            changed += self.reload_scene(g, w).map_err(|why| format!("Nothing changed in {}. {why}", w.name()))?;
        }
        Ok(vec![if changed == 0 {
            "The files are as they were".into()
        } else {
            format!("{changed} are different now")
        }])
    }

    fn npc_command(
        &self,
        g: &mut TenantInner,
        w: &Giver,
        what: NpcDo,
        v: &Values,
        picked: Option<String>,
        say: Say,
    ) -> Said {
        let one = |s: String| Ok(vec![s]);
        let here = w.dim.world;
        let there = || {
            if w.is_there {
                Ok(())
            } else {
                Err("Only somebody in the game can do this. `npc move` works here".to_string())
            }
        };
        // These say which one they mean.
        let named = match what {
            NpcDo::Remove | NpcDo::Select | NpcDo::Info | NpcDo::Tp => v.some(0),
            _ => None,
        };
        let named = named.or(picked);
        let chosen = |g: &TenantInner| match &named {
            Some(name) => g.scene.find::<Npc>(here, name),
            None => self.chosen_npc(g, w.id).ok_or_else(|| match w.by {
                By::Player(_) => {
                    "Choose an NPC first: stand next to it and type /npc select, or click it with a stick".to_string()
                }
                By::Console => "Say which NPC at the end of the line, such as --id guide".into(),
            }),
        };
        match what {
            NpcDo::Create => {
                let shown = v.text(0);
                let plain = super::words::Words::parse(&shown).map(|w| w.plain()).unwrap_or_default();
                let short: String = plain
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                    .take(28)
                    .collect();
                let short = Some(short.trim_matches('_').to_string()).filter(|s| !s.is_empty()).unwrap_or("npc".into());
                let name = (1..)
                    .map(|n| if n == 1 { short.clone() } else { format!("{short}-{n}") })
                    .find(|n| g.scene.get::<Npc>(here, n).is_none());
                let name = name.unwrap_or(short);
                let mut n = Npc { at: Spot { pitch: 0.0, ..w.at }, dim: w.dim.kind, ..Npc::default() };
                n.set_name(shown.split("\\n").map(String::from).collect())?;
                if let Some(kind) = v.some(1) {
                    n.set("type", Some(&kind))?;
                }
                self.keep_for(g, w, here, &name, Some(n))?;
                g.scene.chosen.insert(w.id, (here, name.clone()));
                one(format!("The NPC {name} is there. You are working on it"))
            }
            NpcDo::Remove => {
                let (world, name) = chosen(g)?;
                self.keep_for::<Npc>(g, w, world, &name, None)?;
                g.scene.chosen.retain(|_, c| *c != (world, name.clone()));
                one(format!("The NPC {name} is gone"))
            }
            NpcDo::Select => {
                let near = |g: &TenantInner| {
                    let all = g.scene.worlds.get(&here)?.npcs.all.iter().filter(|(_, n)| n.dim == w.dim.kind);
                    let far =
                        |n: &Npc| (n.at.x - w.at.x).powi(2) + (n.at.y - w.at.y).powi(2) + (n.at.z - w.at.z).powi(2);
                    all.map(|(name, n)| (far(n), name))
                        .filter(|n| n.0 < 225.0)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|n| (here, n.1.clone()))
                };
                let found = match named {
                    Some(name) => g.scene.find::<Npc>(here, &name)?,
                    None => near(g).filter(|_| w.is_there).ok_or("There is no NPC within 15 blocks. Say which one")?,
                };
                g.scene.chosen.insert(w.id, found.clone());
                one(format!("You are working on the NPC {}", found.1))
            }
            NpcDo::List => {
                let l = Self::names::<Npc>(g, |n| n.kind.clone());
                Ok(if l.is_empty() {
                    vec!["There is no NPC yet. /npc create <name> makes one where you are".into()]
                } else {
                    l
                })
            }
            NpcDo::Info => {
                let (world, name) = chosen(g)?;
                let n = g.scene.get::<Npc>(world, &name).ok_or("It is gone")?;
                let mut out = vec![format!("{name}: at {} in {}", n.at, describe(world.dimension(n.dim)))];
                out.extend(n.name.iter().enumerate().map(|(i, l)| format!("Line {}: {l}", i + 1)));
                out.extend(settings(n));
                let worn: Vec<String> = n.equipment.iter().map(|(s, i)| format!("{} {i}", SLOTS[*s])).collect();
                out.extend((!worn.is_empty()).then(|| format!("Equipment: {}", worn.join(", "))));
                out.extend(n.actions.iter().enumerate().map(|(i, a)| format!("Action {}: {a}", i + 1)));
                Ok(out)
            }
            NpcDo::Copy => {
                let (world, name) = chosen(g)?;
                let new = match v.some(0) {
                    Some(new) => Self::free::<Npc>(g, here, &new)?,
                    None => (2..)
                        .map(|n| format!("{}-{n}", name.chars().take(28).collect::<String>()))
                        .find(|n| g.scene.get::<Npc>(here, n).is_none())
                        .unwrap_or_default(),
                };
                let mut n = g.scene.get::<Npc>(world, &name).cloned().ok_or("It is gone")?;
                (n.at, n.dim) = (Spot { pitch: 0.0, ..w.at }, w.dim.kind);
                self.keep_for(g, w, here, &new, Some(n))?;
                g.scene.chosen.insert(w.id, (here, new.clone()));
                one(format!("{new} is like {name}. You are working on it"))
            }
            NpcDo::Id => {
                let (world, name) = chosen(g)?;
                let new = Self::free::<Npc>(g, world, &v.text(0))?;
                let n = g.scene.get::<Npc>(world, &name).cloned().ok_or("It is gone")?;
                self.rename(g, w, (world, &name), (world, &new), n)?;
                g.scene.chosen.values_mut().filter(|c| **c == (world, name.clone())).for_each(|c| c.1.clone_from(&new));
                one(format!("{name} is {new} now"))
            }
            NpcDo::Rename => self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                let lines = v.words(0).map_or(Vec::new(), |t| t.split("\\n").map(String::from).collect());
                let said = if lines.is_empty() { "It has no name any more" } else { "It has another name now" };
                n.set_name(lines)?;
                one(said.into())
            }),
            NpcDo::Line(what) => self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                let mut l: Vec<Line> = n.name.iter().map(|t| Line { text: t.clone(), ..Line::default() }).collect();
                let said = change_lines(&mut l, what, v)?;
                n.set_name(l.into_iter().map(|l| l.text).collect())?;
                one(said)
            }),
            NpcDo::Skin => {
                let typed = v.text(0);
                let (source, slim) = typed.strip_suffix(" slim").map_or((typed.as_str(), false), |s| (s.trim(), true));
                let place = chosen(g)?;
                let mut wrong = false;
                self.edit::<Npc>(g, w, &place, |n| {
                    wrong = n.kind != "player";
                    n.slim = slim;
                    n.set("skin", Some(source))?;
                    Ok(Vec::new())
                })?;
                if wrong {
                    return one("It will have this skin once it is a player: /npc type player".into());
                }
                if matches!(source, "none" | super::skins::VIEWER) {
                    return one(if source == "none" {
                        "It has a plain skin now"
                    } else {
                        "Everybody sees their own skin on it now"
                    }
                    .into());
                }
                self.fetch_skin(source, slim, true, Some(say));
                one(if super::skins::is_address(source) {
                    "Asking mineskin.org to make a skin of this image …".into()
                } else {
                    format!("Looking for the skin of {source} …")
                })
            }
            NpcDo::Short(setting) => {
                let value = v.some(0);
                self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                    let value = match (value, setting) {
                        (Some(value), _) => value,
                        (None, "look") => if n.look.is_some() { "false" } else { "true" }.into(),
                        (None, "glowing") => n.glowing.is_none().to_string(),
                        (None, "baby") => (!n.baby).to_string(),
                        (None, _) => {
                            return one(format!("{setting} is {}", n.get(setting).unwrap_or("as usual".into())));
                        }
                    };
                    n.set(setting, Some(&value))?;
                    one(format!("{setting} is {value} now"))
                })
            }
            NpcDo::Set => {
                let (name, value) = (v.text(0), v.text(1));
                self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                    n.set(&name, Some(&value))?;
                    one(format!("{name} is {value} now"))
                })
            }
            NpcDo::Unset => self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                n.set(&v.text(0), None)?;
                one(format!("{} is as usual now", v.text(0)))
            }),
            NpcDo::Equip => {
                let held = match w.by {
                    By::Player(eid) => {
                        g.players.get(&eid).map(|p| p.inventory.hotbar_slot(p.held_slot)).filter(|i| !i.is_empty())
                    }
                    By::Console => None,
                };
                let item = v
                    .some(1)
                    .or_else(|| held.map(|i| item_text(&i)))
                    .ok_or("Take an item into your hand, or say which one. none takes it away")?;
                self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                    n.equip(&v.text(0), Some(&item))?;
                    one(if item == "none" {
                        format!("Nothing in {} now", v.text(0))
                    } else {
                        format!("{item} in {} now", v.text(0))
                    })
                })
            }
            NpcDo::Tp => {
                let place = chosen(g)?;
                self.go_to::<Npc>(g, w, place)
            }
            NpcDo::Here => {
                there()?;
                let place = chosen(g)?;
                let said = self.put::<Npc>(g, w, &place, w.dim, Spot { pitch: 0.0, ..w.at })?;
                g.scene.chosen.insert(w.id, (here, place.1));
                Ok(said)
            }
            NpcDo::Move => {
                let place = chosen(g)?;
                let (was, kind) = g.scene.get::<Npc>(place.0, &place.1).map(Entry::place).ok_or("It is gone")?;
                self.put::<Npc>(g, w, &place, place.0.dimension(kind), moved(&v.text(0), was)?)
            }
            NpcDo::Face => {
                there()?;
                self.edit::<Npc>(g, w, &chosen(g)?, |n| {
                    let yaw = crate::mob::yaw_to(w.at.x - n.at.x, w.at.z - n.at.z);
                    n.at = Spot { yaw, pitch: 0.0, ..n.at }.rounded();
                    one("It looks at you".into())
                })
            }
            NpcDo::Action(what) => self.edit::<Npc>(g, w, &chosen(g)?, |n| change_actions(&mut n.actions, what, v)),
            NpcDo::Reload => self.reload_all(g),
        }
    }

    fn hologram_command(&self, g: &mut TenantInner, w: &Giver, what: HologramDo, v: &Values, say: Say) -> Said {
        let one = |s: String| Ok(vec![s]);
        let here = w.dim.world;
        let there = || {
            if w.is_there {
                Ok(())
            } else {
                Err("Only somebody in the game can do this. `holo move` works here".to_string())
            }
        };
        let first = v.text(0);
        // So that its first line is where somebody looks.
        let above =
            |up: bool| Spot { y: w.at.y + if up { 0.5 } else { w.eyes + 0.5 }, yaw: 0.0, pitch: 0.0, ..w.at }.rounded();
        match what {
            HologramDo::Create => {
                let name = Self::free::<Hologram>(g, here, &first)?;
                let text = v.words(1).unwrap_or_else(|| format!("&e{name}"));
                let lines = text.split("\\n").map(Line::new).collect::<Result<Vec<_>, _>>()?;
                let h = Hologram {
                    at: above(false),
                    dim: w.dim.kind,
                    pages: vec![Page { lines, ..Page::default() }],
                    ..Hologram::default()
                };
                self.keep_for(g, w, here, &name, Some(h))?;
                return one(format!("The hologram {name} is there. /holo line add {name} <text> goes on"));
            }
            HologramDo::List => {
                let l = Self::names::<Hologram>(g, |h| match h.pages.len() {
                    1 => format!("{} lines", h.pages[0].lines.len()),
                    n => format!("{n} pages"),
                });
                return Ok(if l.is_empty() {
                    vec!["There is no hologram yet. /holo create <name> <text> makes one where you are".into()]
                } else {
                    l
                });
            }
            HologramDo::Near => {
                let range = v.some(0).and_then(|n| n.parse().ok()).unwrap_or(20.0);
                let all = g
                    .scene
                    .worlds
                    .get(&here)
                    .into_iter()
                    .flat_map(|f| &f.holograms.all)
                    .filter(|h| h.1.dim == w.dim.kind);
                let far = |h: &Hologram| {
                    ((h.at.x - w.at.x).powi(2) + (h.at.y - w.at.y).powi(2) + (h.at.z - w.at.z).powi(2)).sqrt()
                };
                let mut l: Vec<(f64, &String)> = all.map(|(n, h)| (far(h), n)).filter(|h| h.0 <= range).collect();
                l.sort_by(|a, b| a.0.total_cmp(&b.0));
                let l: Vec<String> = l.into_iter().map(|(d, n)| format!("{n}: {d:.0} blocks away")).collect();
                return Ok(if l.is_empty() { vec![format!("There is no hologram within {range} blocks")] } else { l });
            }
            HologramDo::Reload => return self.reload_all(g),
            _ => {}
        }
        let (name, page) = paged(&first)?;
        let place = g.scene.find::<Hologram>(here, name)?;
        let name = place.1.clone();
        let count = g.scene.get::<Hologram>(place.0, &name).map_or(0, |h| h.pages.len());
        if let Some(p) = page.filter(|p| *p >= count) {
            return Err(format!("{name} has no page {}. It has {count}", p + 1));
        }
        let page_or_first = page.unwrap_or(0);
        let v = &v.behind(1);
        match what {
            HologramDo::Create | HologramDo::List | HologramDo::Near | HologramDo::Reload => Ok(Vec::new()),
            HologramDo::Delete => {
                self.keep_for::<Hologram>(g, w, place.0, &name, None)?;
                one(format!("The hologram {name} is gone"))
            }
            HologramDo::Rename => {
                let new = Self::free::<Hologram>(g, place.0, &v.text(0))?;
                let h = g.scene.get::<Hologram>(place.0, &name).cloned().ok_or("It is gone")?;
                self.rename(g, w, (place.0, &name), (place.0, &new), h)?;
                one(format!("{name} is {new} now"))
            }
            HologramDo::Clone => {
                let new = Self::free::<Hologram>(g, here, &v.text(0))?;
                let mut h = g.scene.get::<Hologram>(place.0, &name).cloned().ok_or("It is gone")?;
                (h.at, h.dim) = (Spot { yaw: h.at.yaw, pitch: h.at.pitch, ..above(h.from_bottom) }, w.dim.kind);
                self.keep_for(g, w, here, &new, Some(h))?;
                one(format!("{new} is like {name}"))
            }
            HologramDo::Info => {
                let h = g.scene.get::<Hologram>(place.0, &name).ok_or("It is gone")?;
                let mut out = vec![format!("{name}: at {} in {}", h.at, describe(place.0.dimension(h.dim)))];
                out.extend(settings(h));
                for (i, p) in h.pages.iter().enumerate().filter(|(i, _)| page.is_none_or(|p| p == *i)) {
                    if h.pages.len() > 1 {
                        out.push(format!("Page {}", i + 1));
                    }
                    out.extend(p.lines.iter().enumerate().map(|(i, l)| {
                        let height = l.height.map_or_else(String::new, |h| format!(" (height {h})"));
                        let aside =
                            if l.x != 0.0 || l.z != 0.0 { format!(" (offset {} {})", l.x, l.z) } else { String::new() };
                        format!("{}. {}{height}{aside}", i + 1, l.text)
                    }));
                    out.extend(p.actions.iter().enumerate().map(|(i, a)| format!("Action {}: {a}", i + 1)));
                }
                Ok(out)
            }
            HologramDo::Tp => self.go_to::<Hologram>(g, w, place),
            HologramDo::Here => {
                there()?;
                let (at, up) =
                    g.scene.get::<Hologram>(place.0, &name).map(|h| (h.at, h.from_bottom)).ok_or("It is gone")?;
                self.put::<Hologram>(g, w, &place, w.dim, Spot { yaw: at.yaw, pitch: at.pitch, ..above(up) })
            }
            HologramDo::Move => {
                let (was, kind) = g.scene.get::<Hologram>(place.0, &name).map(Entry::place).ok_or("It is gone")?;
                self.put::<Hologram>(g, w, &place, place.0.dimension(kind), moved(&v.text(0), was)?)
            }
            HologramDo::Center => self.edit::<Hologram>(g, w, &place, |h| {
                (h.at.x, h.at.z) = (h.at.x.floor() + 0.5, h.at.z.floor() + 0.5);
                one(format!("{name} is in the middle of its block"))
            }),
            HologramDo::Align => {
                let (axis, other) = (v.text(0), v.text(1));
                let other = g.scene.find::<Hologram>(here, &other)?;
                let to = g.scene.get::<Hologram>(other.0, &other.1).map(|h| h.at).ok_or("It is gone")?;
                self.edit::<Hologram>(g, w, &place, |h| {
                    for (a, at, to) in [('x', &mut h.at.x, to.x), ('y', &mut h.at.y, to.y), ('z', &mut h.at.z, to.z)] {
                        if axis.contains(a) {
                            *at = to;
                        }
                    }
                    one(format!("{name} is in line with {}", other.1))
                })
            }
            HologramDo::Face => {
                there()?;
                self.edit::<Hologram>(g, w, &place, |h| {
                    h.style.billboard = 0;
                    h.at = Spot { yaw: crate::mob::yaw_to(w.at.x - h.at.x, w.at.z - h.at.z), pitch: 0.0, ..h.at }
                        .rounded();
                    one(format!(
                        "{name} faces you and does not turn any more. /holo unset {name} billboard changes that"
                    ))
                })
            }
            HologramDo::Line(what) => {
                self.edit::<Hologram>(g, w, &place, |h| one(change_lines(&mut h.pages[page_or_first].lines, what, v)?))
            }
            HologramDo::PageAdd => self.edit::<Hologram>(g, w, &place, |h| {
                if h.pages.len() >= 100 {
                    return Err("100 pages are the most".into());
                }
                let text = v.words(0).unwrap_or_else(|| format!("&ePage {}", h.pages.len() + 1));
                h.pages.push(Page { lines: vec![Line::new(&text)?], ..Page::default() });
                let n = h.pages.len();
                one(format!("{name}:{n} is there. /holo action add {name} any next_page turns pages with a click"))
            }),
            HologramDo::PageRemove => self.edit::<Hologram>(g, w, &place, |h| {
                let i = page.ok_or_else(|| format!("Say which page, such as {name}:2"))?;
                if h.pages.len() == 1 {
                    return Err(format!("It is the only page. /holo delete {name} takes all of it away"));
                }
                h.pages.remove(i);
                one(format!("Page {} is gone", i + 1))
            }),
            HologramDo::PageSwap => self.edit::<Hologram>(g, w, &place, |h| {
                let (a, b) = (v.number(0).saturating_sub(1), v.number(1).saturating_sub(1));
                numbered(&h.pages, a, "page")?;
                numbered(&h.pages, b, "page")?;
                h.pages.swap(a, b);
                one(format!("Pages {} and {} have changed places", a + 1, b + 1))
            }),
            HologramDo::PageShow => {
                let By::Player(eid) = w.by else { return Err("Only somebody in the game can do this".into()) };
                let key = g
                    .scene
                    .names
                    .get(&(place.0, super::Sort::Hologram, name.clone()))
                    .copied()
                    .ok_or("It is hidden")?;
                self.turn_page(g, eid, key, |_, _| page_or_first);
                one(format!("You see page {} of {name}", page_or_first + 1))
            }
            HologramDo::Set => self.edit::<Hologram>(g, w, &place, |h| {
                h.set(&v.text(0), Some(&v.text(1)))?;
                one(format!("{} is {} now", v.text(0), v.text(1)))
            }),
            HologramDo::Unset => self.edit::<Hologram>(g, w, &place, |h| {
                h.set(&v.text(0), None)?;
                one(format!("{} is as usual now", v.text(0)))
            }),
            HologramDo::Action(what) => {
                self.edit::<Hologram>(g, w, &place, |h| change_actions(&mut h.pages[page_or_first].actions, what, v))
            }
            HologramDo::ReadText => {
                let root = self.home.as_ref().map(|h| h.layout.root.clone()).unwrap_or_default();
                let text = std::fs::read_to_string(below(&root, FILES, &v.text(0))?)
                    .map_err(|e| format!("{}: {e}", v.text(0)))?;
                let lines: Vec<Line> = text
                    .trim_start_matches('\u{feff}')
                    .lines()
                    .take(LINES + 1)
                    .map(Line::new)
                    .collect::<Result<_, _>>()?;
                if lines.len() > LINES {
                    return Err(format!("It has more than {LINES} lines"));
                }
                self.edit::<Hologram>(g, w, &place, |h| {
                    h.pages[page_or_first].lines = lines;
                    one(format!("{name} has the lines of this file"))
                })
            }
            HologramDo::ReadImage => {
                let (width, file) = (v.number(0), v.text(1));
                let Some(home) = &self.home else { return Err("This needs server.toml or network.toml".into()) };
                let path =
                    if super::skins::is_address(&file) { None } else { Some(below(&home.layout.root, FILES, &file)?) };
                let (layout, hash, id) = (home.layout.clone(), self.tenant_hash, self.host.clone());
                let giver = *w;
                let work = move || {
                    let bytes = match path {
                        Some(path) => std::fs::read(&path).map_err(|e| e.to_string()),
                        None => image::download(&file),
                    };
                    let lines = bytes
                        .and_then(|b| image::lines(&b, width))
                        .and_then(|l| l.iter().map(|l| Line::new(l)).collect::<Result<Vec<_>, _>>());
                    let server = layout.server.get().and_then(Weak::upgrade);
                    let tenant = server
                        .and_then(|s| s.active_tenants.get(&hash).map(|t| t.value().clone()))
                        .filter(|t| t.host == id);
                    let done = lines.and_then(|lines| {
                        let t = tenant.ok_or("The Instance fell asleep")?;
                        let g = &mut *t.inner.lock();
                        t.edit::<Hologram>(g, &giver, &place, |h| {
                            h.pages.get_mut(page_or_first).ok_or("The page is gone")?.lines = lines;
                            Ok(vec![format!("The picture is in {}", place.1)])
                        })
                    });
                    done.unwrap_or_else(|why| vec![why]).iter().for_each(|l| say(l));
                };
                std::thread::Builder::new().name("atomic-picture".into()).spawn(work).map_err(|e| e.to_string())?;
                one("Reading the picture …".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::cmd_items::parse_item_arg;

    #[test]
    fn flags_are_taken_off() {
        let (line, pick) = split_pick("npc rename &6Hi there --id guide --world farms");
        assert_eq!(
            (line.as_str(), pick.id.as_deref(), pick.world.as_deref()),
            ("npc rename &6Hi there", Some("guide"), Some("farms"))
        );
        assert_eq!(split_pick("npc rename a --id").0, "npc rename a --id");
    }

    #[test]
    fn items_can_be_typed_again() {
        for s in [
            "diamond_sword",
            "diamond_sword[enchantments={sharpness:5}]",
            "leather_helmet[dyed_color=255,custom_name=\"a,b]\"]",
            "player_head[profile=\"Notch\"]",
        ] {
            let item = parse_item_arg(s).unwrap();
            let text = item_text(&item);
            assert_eq!(item_text(&parse_item_arg(&text).unwrap_or_else(|e| panic!("{text}: {}", e.to_plain()))), text);
            assert_eq!(text.contains('['), s.contains('['));
        }
    }

    #[test]
    fn places_can_be_relative() {
        let was = Spot { x: 1.5, y: 64.0, z: -2.0, yaw: 90.0, pitch: 10.0 };
        assert_eq!(moved("~ ~1.5 7", was).unwrap(), Spot { y: 65.5, z: 7.0, ..was });
        assert_eq!(moved("0 0 0 180 0", was).unwrap(), Spot { yaw: 180.0, ..Spot::default() });
        assert!(moved("1 2", was).is_err() && moved("1 2 x", was).is_err() && moved("1 2 3 4 5 6", was).is_err());
        assert_eq!(paged("shop:2"), Ok(("shop", Some(1))));
        assert!(paged("shop:0").is_err());
    }
}
