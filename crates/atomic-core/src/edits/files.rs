//! Clipboards in files. All that Worlds can be made of can be read; what is written is `.schem`, version 3 of Sponge,
//! which WorldEdit and others read as well.

use crate::vanilla::nbt::{Compound, Tag, encode_root, parse_snbt_compound, to_snbt};
use crate::worlds::legacy::NOW;
use crate::worlds::make::{SCHEMATICS, below};
use crate::worlds::schematic::{ENDINGS, Schematic};
use atomic_edit::Clipboard;
use std::io::Write;
use std::path::{Path, PathBuf};

fn known(path: &Path) -> bool {
    path.extension().is_some_and(|e| ENDINGS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The file somebody means, who may leave the ending out.
fn find(root: &Path, name: &str) -> Result<PathBuf, String> {
    let path = match below(root, SCHEMATICS, name) {
        Ok(p) if p.is_file() => p,
        first => {
            let other = ENDINGS.iter().find_map(|e| below(root, SCHEMATICS, &format!("{name}.{e}")).ok());
            match (other, first) {
                (Some(p), _) => p,
                (None, Err(e)) => return Err(e),
                (None, Ok(_)) => return Err(format!("{name} is a folder")),
            }
        }
    };
    if known(&path) { Ok(path) } else { Err(format!("{name} is no schematic")) }
}

pub(super) fn all(root: &Path) -> Vec<String> {
    fn walk(at: &Path, before: &str, deep: u8, out: &mut Vec<String>) {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let (path, name) = (e.path(), format!("{before}{}", e.file_name().to_string_lossy()));
            if path.is_dir() && deep > 0 {
                walk(&path, &format!("{name}/"), deep - 1, out);
            } else if known(&path) && path.is_file() {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join(SCHEMATICS), "", 4, &mut out);
    out.sort_unstable();
    out
}

pub(super) fn delete(root: &Path, name: &str) -> Result<(), String> {
    std::fs::remove_file(find(root, name)?).map_err(|e| format!("{name}: {e}"))
}

pub(super) fn load(root: &Path, name: &str) -> Result<Clipboard, String> {
    let s = Schematic::with_gaps(&find(root, name)?).map_err(|e| format!("{name}: {e}"))?;
    let size = s.size;
    let n = size.map(|v| (v + 3) >> 2);
    let at = |i: i32| s.biome([i % n[0] * 4, i / n[0] / n[2] * 4, i / n[0] % n[2] * 4]);
    Ok(Clipboard {
        size,
        offset: s.offset.unwrap_or_default(),
        origin: [0; 3],
        sections: Clipboard::from_blocks(size, &s.states),
        biomes: (0..n[0] * n[1] * n[2]).map(at).collect(),
        nbt: s.block_entities.iter().map(|(p, c)| (*p, to_snbt(&Tag::Compound(c.clone())).into())).collect(),
        entities: s.entities.iter().map(|(p, c)| (*p, to_snbt(&Tag::Compound(c.clone())).into())).collect(),
        turn: atomic_edit::Turn::SAME,
    })
}

/// Numbers of seven bits each, with a palette of what they mean.
fn numbers<T: Copy + Into<usize>>(all: impl Iterator<Item = T>, most: usize, name: impl Fn(usize) -> String) -> (Compound, Vec<i8>) {
    let (mut known, mut palette, mut data) = (vec![u32::MAX; most], Compound::new(), Vec::new());
    let mut count = 0;
    for v in all {
        let v = v.into();
        if known[v] == u32::MAX {
            known[v] = count;
            // Every name comes once, so there is no need to look for it.
            palette.0.push((name(v), Tag::Int(count as i32)));
            count += 1;
        }
        let mut n = known[v];
        while n >= 0x80 {
            data.push((n as u8 | 0x80) as i8);
            n >>= 7;
        }
        data.push(n as i8);
    }
    (palette, data)
}

fn thing(pos: Tag, snbt: &str) -> Option<Tag> {
    let mut data = parse_snbt_compound(snbt).ok()?;
    ["x", "y", "z", "Pos", "UUID"].iter().for_each(|k| drop(data.remove(k)));
    let mut c = Compound::new();
    c.put("Id", data.remove("id")?);
    c.put("Pos", pos);
    c.put("Data", Tag::Compound(data));
    Some(Tag::Compound(c))
}

fn schematic(clip: &Clipboard) -> Compound {
    let side = |v: i32| Tag::Short(v as u16 as i16);
    let full = |st: usize| {
        let name = atomic_data::block_state::state_to_string(st as u16);
        if name.starts_with("minecraft:") { name } else { format!("minecraft:{name}") }
    };
    let (palette, data) = numbers(clip.blocks().into_iter(), atomic_data::state_count(), full);
    let mut blocks = Compound::new();
    blocks.put("Palette", Tag::Compound(palette)).put("Data", Tag::ByteArray(data));
    blocks.put("BlockEntities", Tag::List(clip.nbt.iter().filter_map(|(p, n)| thing(Tag::IntArray(p.to_vec()), n)).collect()));
    let mut s = Compound::new();
    s.put("Version", Tag::Int(3)).put("DataVersion", Tag::Int(NOW));
    s.put("Width", side(clip.size[0])).put("Height", side(clip.size[1])).put("Length", side(clip.size[2]));
    s.put("Offset", Tag::IntArray(clip.offset.to_vec())).put("Blocks", Tag::Compound(blocks));
    if clip.biomes.is_some() {
        let [w, h, l] = clip.size;
        let all = (0..h).flat_map(|y| (0..l).flat_map(move |z| (0..w).map(move |x| [x, y, z])));
        let name = |b: usize| format!("minecraft:{}", atomic_world::worldgen::biome::biome_name(b as u8).trim_start_matches("minecraft:"));
        let (palette, data) = numbers(all.map(|p| clip.biome(p).unwrap_or(0)), 256, name);
        let mut biomes = Compound::new();
        biomes.put("Palette", Tag::Compound(palette)).put("Data", Tag::ByteArray(data));
        s.put("Biomes", Tag::Compound(biomes));
    }
    let place = |p: &[f64; 3]| Tag::List(p.iter().map(|v| Tag::Double(*v)).collect());
    let entities: Vec<Tag> = clip.entities.iter().filter_map(|(p, n)| thing(place(p), n)).collect();
    if !entities.is_empty() {
        s.put("Entities", Tag::List(entities));
    }
    let mut root = Compound::new();
    root.put("Schematic", Tag::Compound(s));
    root
}

pub(super) fn save(root: &Path, name: &str, clip: &Clipboard, overwrite: bool) -> Result<(), String> {
    let name = if known(Path::new(name)) { name.to_string() } else { format!("{name}.schem") };
    if !name.ends_with(".schem") {
        return Err("Only .schem can be written".into());
    }
    let fits = |part: &str| !part.is_empty() && !part.starts_with('.') && part.chars().all(|c| c.is_alphanumeric() || "_-. +".contains(c));
    if name.len() > 128 || name.split('/').count() > 5 || !name.split('/').all(fits) {
        return Err(format!("{name:?} cannot be the name of a file"));
    }
    if clip.size.iter().any(|s| *s > 65_535) || clip.bounds().volume() > 256 << 20 {
        return Err("That is too large for a file".into());
    }
    let path = root.join(SCHEMATICS).join(&name);
    if path.exists() && !overwrite {
        return Err(format!("There is a {name} already"));
    }
    let said = |e: std::io::Error| format!("{name}: {e}");
    path.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(said)?;
    let bytes = encode_root(&schematic(clip));
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(&bytes).map_err(said)?;
    crate::disk::replace(&path, &z.finish().map_err(said)?).map_err(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipboard_goes_into_a_file_and_back() {
        let size = [19, 7, 33];
        let state = |s: &str| atomic_data::block_state::parse_block_state(s).unwrap();
        let some = [state("stone"), 0, state("oak_stairs[facing=east]"), state("structure_void"), state("chest")];
        let blocks: Vec<u16> = (0..19 * 7 * 33).map(|i| some[(i * i + i / 7) % 5]).collect();
        let chest = blocks.iter().position(|b| *b == some[4]).unwrap() as i32;
        let at = [chest % 19, chest / 19 / 33, chest / 19 % 33];
        let nbt = r#"{id:"minecraft:chest",Items:[{Slot:3b,id:"minecraft:stone",count:5}]}"#;
        let clip = Clipboard {
            size,
            offset: [-3, 2, 9],
            origin: [0; 3],
            sections: Clipboard::from_blocks(size, &blocks),
            nbt: [(at, nbt.into())].into_iter().collect(),
            entities: vec![([1.5, 2.0, 3.25], r#"{id:"minecraft:cow"}"#.into())],
            biomes: Some(vec![atomic_world::world_map::biome_by_name("desert").unwrap(); 5 * 2 * 9]),
            turn: atomic_edit::Turn::SAME,
        };
        let root = std::env::temp_dir().join(format!("atomic-schem-{}", uuid::Uuid::new_v4()));
        save(&root, "a/house", &clip, false).unwrap();
        assert!(save(&root, "a/house", &clip, false).is_err());
        assert!(save(&root, "../house", &clip, false).is_err());
        assert_eq!(all(&root), ["a/house.schem"]);
        let back = load(&root, "a/house").unwrap();
        assert!(back.blocks() == blocks);
        assert_eq!((back.size, back.offset, &back.biomes), (size, clip.offset, &clip.biomes));
        assert!(back.nbt[&at].contains("Items") && back.entities[0].0 == [1.5, 2.0, 3.25]);
        delete(&root, "a/house").unwrap();
        assert!(all(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
