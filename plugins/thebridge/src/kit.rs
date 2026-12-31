//! What everybody fights with, and where they like to have it.

use crate::config::{Config, Team};
use atomic_sdk::prelude::*;
use std::collections::BTreeMap;

/// Marks everything this plugin hands out, with what it is.
pub const MARK: &str = "bridge";

/// Slots by what lies in them. Kept for each player, so that a hotbar only has to be put in order once.
pub type Layout = BTreeMap<String, u8>;

const USUAL: [(&str, u8); 9] = [
    ("sword", 0),
    ("bow", 1),
    ("pickaxe", 2),
    ("blocks", 3),
    ("blocks2", 4),
    ("apples", 5),
    ("blocks3", 6),
    ("blocks4", 7),
    ("arrow", 8),
];

pub fn marked(item: Item, what: &str) -> Item {
    item.with_data(MARK, what)
}

/// What an item of this plugin is for.
pub fn mark(item: &Item) -> Option<&str> {
    item.data(MARK)
}

pub fn load(id: PlayerId) -> Layout {
    storage::get(&format!("layout/{id}")).ok().flatten().unwrap_or_default()
}

pub fn save(id: PlayerId, layout: &Layout) {
    if let Err(e) = storage::set(&format!("layout/{id}"), layout) {
        warn!("The hotbar of {id} was not saved: {e}");
    }
}

/// Where the player has put things meanwhile. What is not there, such as blocks that are used up, stays where it was.
pub fn learn(layout: &mut Layout, inventory: &[Option<Item>]) {
    let mut seen = Layout::new();
    // Not the armor.
    for (slot, item) in inventory.iter().enumerate().filter(|(slot, _)| !(36..=39).contains(slot)) {
        if let Some(what) = item.as_ref().and_then(mark).filter(|w| USUAL.iter().any(|u| u.0 == *w)) {
            seen.entry(what.to_string()).or_insert(slot as u8);
        }
    }
    layout.retain(|_, slot| !seen.values().any(|s| s == slot));
    layout.extend(seen);
}

fn things(config: &Config, team: Team) -> Vec<(&'static str, Item)> {
    // Without a pause between two hits, unless the owner wants that.
    let weapon = |id: &str, damage: u32| {
        let item = Item::new(id).component("unbreakable", "{}");
        if !config.fast_hits {
            return item;
        }
        let one = |what: &str, amount: u32| {
            format!("{{type:\"{what}\",id:\"minecraft:base_{what}\",amount:{amount}.0d,operation:\"add_value\",slot:\"mainhand\"}}")
        };
        item.component("attribute_modifiers", format!("[{},{}]", one("attack_damage", damage), one("attack_speed", 16)))
    };
    // An endless bow keeps the arrow, so that nobody can pick one up; the time between two shots is a cooldown.
    let bow = Item::new("bow")
        .component("unbreakable", "{}")
        .component("enchantments", "{infinity:1}")
        .component("tooltip_display", "{hidden_components:[\"minecraft:enchantments\"]}")
        .glint(false);
    let mut all = vec![
        ("sword", weapon("iron_sword", 5)),
        ("bow", bow),
        ("pickaxe", weapon("diamond_pickaxe", 4).component("enchantments", "{efficiency:2}")),
        ("arrow", Item::new("arrow")),
    ];
    if config.golden_apples > 0 {
        all.push(("apples", Item::new("golden_apple").count(config.golden_apples)));
    }
    let mut left = config.blocks;
    for what in ["blocks", "blocks2", "blocks3", "blocks4"] {
        if left > 0 {
            all.push((what, Item::new(format!("{}_terracotta", team.name())).count(left.min(64))));
            left -= left.min(64);
        }
    }
    all
}

/// All 41 slots, with everything as new.
pub fn full(config: &Config, team: Team, layout: &Layout) -> Vec<Option<Item>> {
    let mut slots: Vec<Option<Item>> = vec![None; 41];
    for (slot, part) in [(36, "boots"), (37, "leggings"), (38, "chestplate")] {
        let piece = Item::new(format!("leather_{part}")).component("unbreakable", "{}").component("dyed_color", team.dye().to_string());
        slots[slot] = Some(piece);
    }
    let mut homeless = Vec::new();
    for (what, item) in things(config, team) {
        let item = marked(item, what);
        match layout.get(what).map(|slot| usize::from(*slot)) {
            Some(slot) if slots.get(slot).is_some_and(Option::is_none) => slots[slot] = Some(item),
            _ => homeless.push((USUAL.iter().find(|u| u.0 == what).map_or(9, |u| u.1), item)),
        }
    }
    for (usual, item) in homeless {
        let free = std::iter::once(usize::from(usual)).chain(0..36).find(|slot| slots[*slot].is_none());
        if let Some(slot) = free {
            slots[slot] = Some(item);
        }
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(slots: &[Option<Item>], what: &str) -> Option<usize> {
        slots.iter().position(|s| s.as_ref().and_then(mark) == Some(what))
    }

    #[test]
    fn a_hotbar_stays_as_somebody_likes_it() {
        let config = Config::default();
        let mut layout = Layout::new();
        let slots = full(&config, Team::Red, &layout);
        let usual = ["sword", "bow", "pickaxe", "blocks", "blocks2", "apples", "arrow"].map(|w| at(&slots, w));
        assert_eq!(usual, [0, 1, 2, 3, 4, 5, 8].map(Some));

        // Blocks go to the first slot, the sword to the second, and the bow into the other hand. The apples are eaten.
        let mut own = slots.clone();
        own.swap(0, 3);
        own.swap(1, 3);
        own.swap(3, 40);
        own[5] = None;
        learn(&mut layout, &own);
        let again = full(&config, Team::Blue, &layout);
        assert_eq!(["blocks", "sword", "bow", "apples"].map(|w| at(&again, w)), [Some(0), Some(1), Some(40), Some(5)]);
        assert_eq!(again.iter().flatten().count(), 10, "nothing is there twice, and nothing is missing");
        assert!(again[0].as_ref().unwrap().is("blue_terracotta"));

        // Something else took the old place of the apples.
        own.swap(8, 5);
        learn(&mut layout, &own);
        let again = full(&config, Team::Red, &layout);
        assert_eq!((at(&again, "arrow"), again.iter().flatten().count()), (Some(5), 10));
        assert!(at(&again, "apples").is_some());
    }
}
