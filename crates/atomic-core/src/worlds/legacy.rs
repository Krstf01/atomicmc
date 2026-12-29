//! Files of older versions: what their blocks are called today, and where their data went. Vanilla has its data fixer for
//! this; here is the part of it that buildings need.

use crate::vanilla::nbt::{Compound, Tag, parse_snbt};
use atomic_data::block_state::with_property;
use rustc_hash::FxHashMap;
use std::sync::OnceLock;

/// The data version of 1.21.8.
pub const NOW: i32 = 4440;
/// 1.13, the first one with names for all blocks.
pub const FLATTENED: i32 = 1519;
/// 1.18, whose chunks have the form of today.
pub const CHUNKS_OF_TODAY: i32 = 2844;
const COMPONENTS: i32 = 3818;
const SIGNS_WITH_TWO_SIDES: i32 = 3442;
const PLAIN_TEXT: i32 = 4290;

struct Old {
    /// By number * 16 + data.
    numbers: Vec<u16>,
    /// Name, the last data version that had it, and the name today.
    names: FxHashMap<&'static str, Vec<(i32, &'static str)>>,
}

fn old() -> &'static Old {
    static O: OnceLock<Old> = OnceLock::new();
    O.get_or_init(|| {
        let mut o = Old { numbers: vec![0; 4096], names: FxHashMap::default() };
        for line in include_str!("old_blocks.txt").lines().filter(|l| !l.starts_with('#')) {
            let mut words = line.split(' ');
            let (Some(a), Some(b), Some(c)) = (words.next(), words.next(), words.next()) else { continue };
            if let (Ok(id), Ok(data)) = (a.parse::<usize>(), b.parse::<usize>()) {
                let state = atomic_data::block_state::parse_block_state(c).unwrap_or(0);
                match data {
                    0 => o.numbers[id * 16..id * 16 + 16].fill(state),
                    _ => o.numbers[id * 16 + data] = state,
                }
            } else if let Ok(last) = b.parse() {
                o.names.entry(a).or_default().push((last, c));
            }
        }
        o
    })
}

/// A block of 1.12 and before.
pub fn numbered(id: u16, data: u8) -> u16 {
    old().numbers.get(usize::from(id) << 4 | usize::from(data & 15)).copied().unwrap_or(0)
}

/// What a block that had this name in `version` is called today.
pub fn name_today(name: &str, version: i32) -> &str {
    let renamed = old().names.get(name).and_then(|l| l.iter().find(|(last, _)| version <= *last));
    renamed.map_or(name, |r| r.1)
}

/// A block by name and properties. Properties there are none of any more do not matter.
pub fn named<'a>(name: &str, properties: impl Iterator<Item = (&'a str, &'a str)>, version: i32) -> Option<u16> {
    let name = name.trim_start_matches("minecraft:");
    let mut name = name_today(name, version);
    let properties: Vec<(&str, &str)> = properties.collect();
    let value = |k: &str| properties.iter().find(|p| p.0 == k).map(|p| p.1);
    // 1.17: what is in a cauldron became part of its name.
    if name == "cauldron" && value("level").is_some_and(|l| l != "0") {
        name = "water_cauldron";
    }
    let mut state = atomic_data::default_state_by_name(name)?;
    for (k, v) in &properties {
        // 1.16: walls are low or tall.
        let v = match (*v, name.ends_with("_wall") && matches!(*k, "north" | "east" | "south" | "west")) {
            ("true", true) => "low",
            ("false", true) => "none",
            (v, _) => v,
        };
        state = with_property(state, k, v).unwrap_or(state);
    }
    Some(state)
}

/// `minecraft:oak_log[axis=y]`
pub fn written(text: &str, version: i32) -> Option<u16> {
    let (name, properties) = text.split_once('[').unwrap_or((text, ""));
    named(name, properties.trim_end_matches(']').split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim(), v.trim())), version)
}

/// An entry of a palette: `{Name: ..., Properties: {...}}`
pub fn from_palette(entry: &Tag, version: i32) -> Result<u16, String> {
    let c = entry.as_compound();
    let name = c.and_then(|c| c.get("Name")).and_then(Tag::as_str).unwrap_or("air");
    let properties = c.and_then(|c| c.get("Properties")).and_then(Tag::as_compound);
    let list = properties.into_iter().flat_map(|p| &p.0).filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)));
    named(name, list, version).ok_or_else(|| name.to_string())
}

const COLORS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green",
    "red", "black",
];

/// In 1.12 the color of beds and banners, what sort of a head it is and what a flower pot holds stood next to the block.
pub fn with_data(state: u16, nbt: &Compound) -> u16 {
    let name = atomic_data::block_def_for_state(state).name;
    let number = |k: &str| nbt.get(k).and_then(Tag::as_f64).map(|v| v as i32);
    let other = |new: &str| {
        let properties = atomic_data::block_state::state_properties(state);
        atomic_data::default_state_by_name(new).map(|s| properties.iter().fold(s, |s, (k, v)| with_property(s, k, v).unwrap_or(s)))
    };
    let color = |k: &str, turned: bool| number(k).map(|c| COLORS[(if turned { 15 - c } else { c }) as usize & 15]);
    let new = match name {
        "red_bed" => color("color", false).and_then(|c| other(&format!("{c}_bed"))),
        n if n.ends_with("_wall_banner") => color("Base", true).and_then(|c| other(&format!("{c}_wall_banner"))),
        n if n.ends_with("_banner") => color("Base", true).and_then(|c| other(&format!("{c}_banner"))),
        "skeleton_skull" | "skeleton_wall_skull" => {
            let wall = name.contains("_wall_");
            let kind = ["skeleton", "wither_skeleton", "zombie", "player", "creeper", "dragon"][number("SkullType").unwrap_or(0).clamp(0, 5) as usize];
            let end = if kind.ends_with("skeleton") { "skull" } else { "head" };
            let new = other(&if wall { format!("{kind}_wall_{end}") } else { format!("{kind}_{end}") });
            new.map(|s| if wall { s } else { with_property(s, "rotation", &(number("Rot").unwrap_or(0) & 15).to_string()).unwrap_or(s) })
        }
        "flower_pot" => {
            let item = nbt.get("Item").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:");
            let data = number("Data").unwrap_or(0) as usize;
            let wood = ["oak", "spruce", "birch", "jungle", "acacia", "dark_oak"];
            let flowers = [
                "poppy", "blue_orchid", "allium", "azure_bluet", "red_tulip", "orange_tulip", "white_tulip", "pink_tulip", "oxeye_daisy",
            ];
            let what = match item {
                "sapling" => format!("{}_sapling", wood.get(data).unwrap_or(&"oak")),
                "red_flower" => flowers.get(data).unwrap_or(&"poppy").to_string(),
                "yellow_flower" => "dandelion".into(),
                "tallgrass" => "fern".into(),
                "deadbush" => "dead_bush".into(),
                other => other.into(),
            };
            atomic_data::default_state_by_name(&format!("potted_{what}"))
        }
        "note_block" => number("note").and_then(|n| with_property(state, "note", &(n % 25).to_string())),
        _ => None,
    };
    new.unwrap_or(state)
}

/// Doors of 1.12 have the hinge only above and the rest only below.
pub fn whole_door(lower: u16, upper: u16) -> (u16, u16) {
    let value = |s: u16, k: &str| atomic_data::block_state::get_property(s, k).unwrap_or("");
    let take = |to: u16, from: u16, keys: &[&str]| keys.iter().fold(to, |s, k| with_property(s, k, value(from, k)).unwrap_or(s));
    (take(lower, upper, &["hinge", "powered"]), take(upper, lower, &["facing", "open"]))
}

pub fn is_door(state: u16) -> bool {
    atomic_data::is_instance(state, atomic_data::BlockClass::DoorBlock)
}

// ---- data of block entities, items and entities ----

/// Text that was JSON in a string until 1.21.5.
fn text(old: &Tag) -> Tag {
    let Some(s) = old.as_str() else { return old.clone() };
    let json = s.trim_start().starts_with(['{', '[', '"']);
    match json.then(|| parse_snbt(s)) {
        Some(Ok(t)) => t,
        _ => Tag::String(s.trim_matches('"').to_string()),
    }
}

fn texts(l: &Tag) -> Tag {
    match l {
        Tag::List(l) => Tag::List(l.iter().map(text).collect()),
        other => other.clone(),
    }
}

/// Take a value out and put it back as something else.
fn turn(c: &mut Compound, key: &str, f: impl FnOnce(Tag) -> Tag) {
    if let Some(old) = c.remove(key) {
        c.put(key, f(old));
    }
}

fn each(l: Tag, f: impl Fn(&mut Compound)) -> Tag {
    match l {
        Tag::List(l) => Tag::List(
            l.into_iter()
                .map(|t| match t {
                    Tag::Compound(mut c) => {
                        f(&mut c);
                        Tag::Compound(c)
                    }
                    other => other,
                })
                .collect(),
        ),
        Tag::Compound(mut c) => {
            f(&mut c);
            Tag::Compound(c)
        }
        other => other,
    }
}

fn enchantments(l: &Tag) -> Compound {
    let mut out = Compound::new();
    if let Tag::List(l) = l {
        for e in l.iter().filter_map(Tag::as_compound) {
            if let (Some(id), Some(level)) = (e.get("id").and_then(Tag::as_str), e.get("lvl").and_then(Tag::as_f64)) {
                out.put(id, Tag::Int(level as i32));
            }
        }
    }
    out
}

/// An item from before 1.20.5, whose `tag` became components. What has no place among them stays as custom data.
pub fn item(c: &mut Compound, version: i32) {
    if version >= COMPONENTS {
        return;
    }
    if let Some(n) = c.remove("Count").and_then(|n| n.as_f64()) {
        c.put("count", Tag::Int(n as i32));
    }
    let id = c.get("id").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:").to_string();
    let today = name_today(&id, version);
    if today != id {
        c.put("id", Tag::String(format!("minecraft:{today}")));
    }
    let Some(Tag::Compound(mut tag)) = c.remove("tag") else { return };
    let mut new = Compound::new();
    let mut put = |name: &str, v: Tag| {
        new.put(format!("minecraft:{name}"), v);
    };
    if let Some(d) = tag.remove("Damage").and_then(|d| d.as_f64()).filter(|d| *d > 0.0) {
        put("damage", Tag::Int(d as i32));
    }
    if tag.remove("Unbreakable").and_then(|v| v.as_f64()).is_some_and(|v| v != 0.0) {
        put("unbreakable", Tag::Compound(Compound::new()));
    }
    for (old, name) in [("Enchantments", "enchantments"), ("StoredEnchantments", "stored_enchantments")] {
        if let Some(l) = tag.remove(old).map(|l| enchantments(&l)).filter(|l| !l.is_empty()) {
            put(name, Tag::Compound(l));
        }
    }
    if let Some(Tag::Compound(mut d)) = tag.remove("display") {
        if let Some(n) = d.remove("Name") {
            put("custom_name", text(&n));
        }
        if let Some(l) = d.remove("Lore") {
            put("lore", texts(&l));
        }
        if let Some(rgb) = d.remove("color").and_then(|v| v.as_f64()) {
            put("dyed_color", Tag::Int(rgb as i32));
        }
    }
    let mut potion = Compound::new();
    if let Some(p) = tag.remove("Potion") {
        potion.put("potion", p);
    }
    if let Some(rgb) = tag.remove("CustomPotionColor") {
        potion.put("custom_color", rgb);
    }
    if !potion.is_empty() {
        put("potion_contents", Tag::Compound(potion));
    }
    if let Some(owner) = tag.remove("SkullOwner") {
        put("profile", profile(owner));
    }
    if let Some(n) = tag.remove("map") {
        put("map_id", n);
    }
    if let Some(Tag::Compound(mut b)) = tag.remove("BlockEntityTag") {
        if let Some(Tag::List(l)) = b.remove("Items") {
            let slot = |t: Tag| {
                let Tag::Compound(mut i) = t else { return None };
                let mut s = Compound::new();
                s.put("slot", Tag::Int(i.remove("Slot").and_then(|v| v.as_f64()).unwrap_or(0.0) as i32 & 255));
                item(&mut i, version);
                s.put("item", Tag::Compound(i));
                Some(Tag::Compound(s))
            };
            put("container", Tag::List(l.into_iter().filter_map(slot).collect()));
        }
        if let Some(Tag::List(l)) = b.remove("Patterns") {
            put("banner_patterns", Tag::List(patterns(l)));
        }
    }
    tag.remove("HideFlags");
    tag.remove("RepairCost");
    if !tag.is_empty() {
        put("custom_data", Tag::Compound(tag));
    }
    if !new.is_empty() {
        c.put("components", Tag::Compound(new));
    }
}

fn profile(owner: Tag) -> Tag {
    let Tag::Compound(o) = owner else {
        let mut p = Compound::new();
        p.put("name", owner);
        return Tag::Compound(p);
    };
    let mut p = Compound::new();
    if let Some(n) = o.get("Name").or(o.get("name")) {
        p.put("name", n.clone());
    }
    if let Some(id @ Tag::IntArray(_)) = o.get("Id").or(o.get("id")) {
        p.put("id", id.clone());
    }
    if let Some(Tag::Compound(all)) = o.get("Properties") {
        let one = |(name, l): &(String, Tag)| {
            let Tag::List(l) = l else { return Vec::new() };
            let entry = |t: &Tag| {
                let t = t.as_compound()?;
                let mut e = Compound::new();
                e.put("name", Tag::String(name.clone()));
                e.put("value", t.get("Value")?.clone());
                if let Some(s) = t.get("Signature") {
                    e.put("signature", s.clone());
                }
                Some(Tag::Compound(e))
            };
            l.iter().filter_map(entry).collect::<Vec<_>>()
        };
        p.put("properties", Tag::List(all.0.iter().flat_map(one).collect()));
    }
    Tag::Compound(p)
}

/// Patterns of a banner had codes and numbers for colors.
fn patterns(l: Vec<Tag>) -> Vec<Tag> {
    const CODES: [(&str, &str); 41] = [
        ("b", "base"), ("bl", "square_bottom_left"), ("br", "square_bottom_right"), ("tl", "square_top_left"), ("tr", "square_top_right"),
        ("bs", "stripe_bottom"), ("ts", "stripe_top"), ("ls", "stripe_left"), ("rs", "stripe_right"), ("cs", "stripe_center"),
        ("ms", "stripe_middle"), ("drs", "stripe_downright"), ("dls", "stripe_downleft"), ("ss", "small_stripes"), ("cr", "cross"),
        ("sc", "straight_cross"), ("bt", "triangle_bottom"), ("tt", "triangle_top"), ("bts", "triangles_bottom"), ("tts", "triangles_top"),
        ("ld", "diagonal_left"), ("rd", "diagonal_up_right"), ("lud", "diagonal_up_left"), ("rud", "diagonal_right"), ("mc", "circle"),
        ("mr", "rhombus"), ("vh", "half_vertical"), ("hh", "half_horizontal"), ("vhr", "half_vertical_right"), ("hhb", "half_horizontal_bottom"),
        ("bo", "border"), ("cbo", "curly_border"), ("gra", "gradient"), ("gru", "gradient_up"), ("bri", "bricks"), ("glb", "globe"),
        ("cre", "creeper"), ("sku", "skull"), ("flo", "flower"), ("moj", "mojang"), ("pig", "piglin"),
    ];
    let one = |t: Tag| {
        let c = t.as_compound()?;
        let code = c.get("Pattern")?.as_str()?;
        let name = CODES.iter().find(|p| p.0 == code)?.1;
        let mut n = Compound::new();
        n.put("pattern", Tag::String(format!("minecraft:{name}")));
        n.put("color", Tag::String(COLORS[c.get("Color")?.as_f64()? as usize & 15].into()));
        Some(Tag::Compound(n))
    };
    l.into_iter().filter_map(one).collect()
}

/// The data of a block entity as 1.21.8 has it.
pub fn block_entity(c: &mut Compound, version: i32) {
    if version >= NOW {
        return;
    }
    if version < SIGNS_WITH_TWO_SIDES && c.get("Text1").is_some() {
        let mut side = Compound::new();
        let lines = ["Text1", "Text2", "Text3", "Text4"].map(|k| c.remove(k).unwrap_or(Tag::String(String::new())));
        side.put("messages", Tag::List(lines.into()));
        side.put("color", c.remove("Color").unwrap_or(Tag::String("black".into())));
        side.put("has_glowing_text", c.remove("GlowingText").unwrap_or(Tag::Byte(0)));
        c.put("front_text", Tag::Compound(side));
    }
    if version < PLAIN_TEXT {
        for side in ["front_text", "back_text"] {
            turn(c, side, |t| each(t, |s| turn(s, "messages", |l| texts(&l))));
        }
        turn(c, "CustomName", |t| text(&t));
    }
    if version < COMPONENTS {
        if let Some(Tag::List(l)) = c.remove("Patterns") {
            c.put("patterns", Tag::List(patterns(l)));
        }
        if let Some(owner) = c.remove("SkullOwner").or_else(|| c.remove("Owner")) {
            c.put("profile", profile(owner));
        }
        for key in ["Items", "Item", "item", "RecordItem", "Book"] {
            turn(c, key, |t| each(t, |i| item(i, version)));
        }
        // Mob spawners before 1.18
        if version < CHUNKS_OF_TODAY {
            turn(c, "SpawnData", |t| match t {
                Tag::Compound(e) if e.get("entity").is_none() => {
                    let mut data = Compound::new();
                    data.put("entity", Tag::Compound(e));
                    Tag::Compound(data)
                }
                other => other,
            });
            c.remove("SpawnPotentials");
        }
    }
}

/// The data of an entity as 1.21.8 has it.
pub fn entity(c: &mut Compound, version: i32) {
    if version >= NOW {
        return;
    }
    let renamed = match c.get("id").and_then(Tag::as_str).unwrap_or("").trim_start_matches("minecraft:") {
        "zombie_pigman" => Some("zombified_piglin"),
        "scute" => Some("turtle_scute"),
        _ => None,
    };
    if let Some(name) = renamed {
        c.put("id", Tag::String(format!("minecraft:{name}")));
    }
    if version < COMPONENTS {
        for key in ["Item", "Items", "Inventory", "ArmorItems", "HandItems", "ArmorItem", "SaddleItem", "ArrowItem", "item", "FireworksItem"] {
            turn(c, key, |t| each(t, |i| if !i.is_empty() { item(i, version) }));
        }
    }
    if version < PLAIN_TEXT {
        turn(c, "CustomName", |t| text(&t));
        turn(c, "text", |t| text(&t));
        // What it wears and holds
        let mut worn = Compound::new();
        for (key, slots) in [("ArmorItems", &["feet", "legs", "chest", "head"][..]), ("HandItems", &["mainhand", "offhand"][..])] {
            if let Some(Tag::List(l)) = c.remove(key) {
                for (slot, i) in slots.iter().zip(l) {
                    if i.as_compound().is_some_and(|i| i.get("id").is_some()) {
                        worn.put(*slot, i);
                    }
                }
            }
        }
        if let Some(i) = c.remove("SaddleItem") {
            worn.put("saddle", i);
        }
        if let Some(i) = c.remove("ArmorItem") {
            worn.put("body", i);
        }
        if !worn.is_empty() && c.get("equipment").is_none() {
            c.put("equipment", Tag::Compound(worn));
        }
        let tile = ["TileX", "TileY", "TileZ"].map(|k| c.remove(k).and_then(|v| v.as_f64()));
        if let [Some(x), Some(y), Some(z)] = tile {
            c.put("block_pos", Tag::IntArray(vec![x as i32, y as i32, z as i32]));
        }
    }
    if let Some(m) = c.remove("Motive") {
        c.put("variant", m);
    }
    if let Some(f) = c.remove("Facing").filter(|_| c.get("facing").is_none() && c.get("variant").is_some()) {
        c.put("facing", f);
    }
    turn(c, "Passengers", |t| each(t, |p| entity(p, version)));
}

/// Where a hanging entity is attached moves with it.
pub fn attached(c: &mut Compound, by: [i32; 3]) {
    if let Some(Tag::IntArray(p)) = c.get_mut("block_pos") {
        p.iter_mut().zip(by).for_each(|(v, d)| *v += d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::nbt::{parse_snbt_compound, to_snbt};
    use atomic_data::block_state::state_to_string;

    fn show(s: u16) -> String {
        state_to_string(s).trim_start_matches("minecraft:").to_string()
    }

    fn same(c: Compound, snbt: &str) {
        assert_eq!(to_snbt(&Tag::Compound(c)), to_snbt(&Tag::Compound(parse_snbt_compound(snbt).unwrap())));
    }

    #[test]
    fn numbers_and_old_names_are_known() {
        assert_eq!(show(numbered(1, 5)), "andesite");
        assert_eq!(show(numbered(53, 2)), "oak_stairs[facing=south,half=bottom,shape=straight,waterlogged=false]");
        assert_eq!(show(numbered(35, 14)), "red_wool");
        assert_eq!(numbered(253, 3), 0);
        let state = |t: &str, v: i32| written(t, v).map(show);
        assert_eq!(state("minecraft:grass", 2586).as_deref(), Some("short_grass"));
        assert_eq!(state("minecraft:stone_slab[type=top]", 1631).as_deref(), Some("smooth_stone_slab[type=top,waterlogged=false]"));
        assert_eq!(state("minecraft:stone_slab[type=top]", 1976).as_deref(), Some("stone_slab[type=top,waterlogged=false]"));
        assert_eq!(state("cauldron[level=2]", 2586).as_deref(), Some("water_cauldron[level=2]"));
        assert_eq!(state("cobblestone_wall[north=true,up=true]", 2230).as_deref(), Some("cobblestone_wall[east=none,north=low,south=none,up=true,waterlogged=false,west=none]"));
        assert_eq!(state("minecraft:not_yet", NOW), None);
    }

    #[test]
    fn every_line_of_the_table_is_a_block() {
        let fails = |line: &&str| atomic_data::block_state::parse_block_state(line.split(' ').nth(2).unwrap()).is_err();
        let lines = include_str!("old_blocks.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty());
        assert_eq!(lines.filter(fails).collect::<Vec<_>>(), Vec::<&str>::new());
    }

    #[test]
    fn data_next_to_the_block_becomes_the_block() {
        let nbt = |s: &str| parse_snbt_compound(s).unwrap();
        assert!(show(with_data(numbered(26, 8), &nbt("{color:11}"))).starts_with("blue_bed[facing=south"));
        assert!(show(with_data(numbered(176, 4), &nbt("{Base:15}"))).starts_with("white_banner[rotation=4"));
        assert!(show(with_data(numbered(144, 1), &nbt("{SkullType:3b,Rot:6b}"))).starts_with("player_head[powered=false,rotation=6"));
        assert_eq!(show(with_data(numbered(140, 0), &nbt("{Item:\"minecraft:red_flower\",Data:2}"))), "potted_allium");
        let (lower, upper) = whole_door(numbered(64, 5), numbered(64, 9));
        assert_eq!(show(lower), "oak_door[facing=south,half=lower,hinge=right,open=true,powered=false]");
        assert_eq!(show(upper), "oak_door[facing=south,half=upper,hinge=right,open=true,powered=false]");
    }

    #[test]
    fn old_data_finds_its_new_place() {
        let mut c = parse_snbt_compound(
            r#"{Text1:'{"text":"Hi","color":"red"}',Text2:'""',Text3:'"plain"',Text4:'""',Color:"blue"}"#,
        ).unwrap();
        block_entity(&mut c, 2586);
        same(c, r#"{front_text:{messages:[{text:"Hi",color:"red"},"","plain",""],color:"blue",has_glowing_text:0b}}"#);
        let mut c = parse_snbt_compound(
            r#"{Items:[{Slot:3b,id:"minecraft:diamond_sword",Count:1b,tag:{Damage:7,Enchantments:[{id:"minecraft:sharpness",lvl:5s}],display:{Name:'{"text":"Cut"}'},mine:1b}}]}"#,
        ).unwrap();
        block_entity(&mut c, 2586);
        same(
            c,
            r#"{Items:[{Slot:3b,id:"minecraft:diamond_sword",count:1,components:{"minecraft:damage":7,"minecraft:enchantments":{"minecraft:sharpness":5},"minecraft:custom_name":{text:"Cut"},"minecraft:custom_data":{mine:1b}}}]}"#,
        );
        let mut c = parse_snbt_compound(r#"{id:"minecraft:item_frame",TileX:1,TileY:2,TileZ:3,Item:{id:"grass",Count:2b}}"#).unwrap();
        entity(&mut c, 2586);
        attached(&mut c, [10, 0, -3]);
        same(c, r#"{id:"minecraft:item_frame",Item:{id:"minecraft:short_grass",count:2},block_pos:[I;11,2,0]}"#);
    }
}
