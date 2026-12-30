//! The terrain of Templates as Instances get it: one copy for each version of a file, in `state/maps/`.
//!
//! All Instances of a Template have the same file and share its chunks in memory. That cannot be the one in `templates/`,
//! because its owner may write another map into it, which would then be in all of them. Nobody but the server knows of
//! these copies, and nothing ever writes into one.

use crate::instances::TEMPLATES;
use crate::worlds::load::MAPS;
use crate::worlds::make::{link, rename};
use atomic_world::world_map::{WorldMap, links, version};
use parking_lot::Mutex;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

const FOLDER: &str = "state/maps";

/// One at a time, so that nobody makes a copy twice or takes one away that somebody is about to use.
static ONE: Mutex<()> = Mutex::new(());

/// What the names of all copies of a map begin with. None of the parts can have a dot in it.
fn stem(template: &str, world: &str, map: &str) -> String {
    format!("{template}.{world}.{}.", map.trim_end_matches(".map"))
}

/// Give an Instance the map of a Template as it is now, if it has one.
pub(crate) fn give(root: &Path, template: &str, world: &str, map: &str, to: &Path) -> Result<(), String> {
    let from = root.join(TEMPLATES).join(template).join("worlds").join(world).join(map);
    let said = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let _one = ONE.lock();
    let mut source = match File::open(&from) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(said(&from, e)),
    };
    let now = version(&source).map_err(|e| said(&from, e))?;
    let (folder, stem) = (root.join(FOLDER), stem(template, world, map));
    let name = format!("{stem}{now}.map");
    let copy = folder.join(&name);
    if !copy.is_file() {
        std::fs::create_dir_all(&folder).map_err(|e| said(&folder, e))?;
        let temp = folder.join(format!("{stem}new"));
        let mut write = || -> std::io::Result<()> {
            let mut out = BufWriter::with_capacity(1 << 20, File::create(&temp)?);
            std::io::copy(&mut source, &mut out)?;
            out.flush()?;
            out.get_ref().sync_all()
        };
        let made = write().map_err(|e| said(&temp, e)).and_then(|()| {
            // Somebody may be copying a new one there right now.
            let same = File::open(&from).and_then(|f| version(&f)).is_ok_and(|v| v == now);
            if !same || WorldMap::open(&temp).is_err() {
                return Err(format!("{} is not complete, broken, or from another version", from.display()));
            }
            rename(&temp, &copy)
        });
        if let Err(why) = made {
            let _ = std::fs::remove_file(&temp);
            return Err(why);
        }
        // Nobody asks for the versions before this one any more.
        remove_unused(&folder, |n| n.starts_with(&stem) && n != name);
    }
    link(&copy, to)
}

/// Take copies away that no Instance has.
fn remove_unused(folder: &Path, which: impl Fn(&str) -> bool) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_name().to_str().is_some_and(&which) && links(&path).is_none_or(|n| n <= 1) {
            if let Err(e) = std::fs::remove_file(&path) {
                tracing::warn!("{} is not needed any more, but still there: {e}", path.display());
            }
        }
    }
}

/// Before the server starts: only keep what an Instance has or the next one will get.
pub(crate) fn tidy(root: &Path) {
    let folder = root.join(FOLDER);
    if !folder.is_dir() {
        return;
    }
    let inside = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut next = BTreeSet::new();
    for template in inside(root.join(TEMPLATES)) {
        for world in inside(template.path().join("worlds")) {
            for map in MAPS {
                if let Ok(now) = File::open(world.path().join(map)).and_then(|f| version(&f)) {
                    let (template, world) = (template.file_name(), world.file_name());
                    next.insert(format!(
                        "{}{now}.map",
                        stem(&template.to_string_lossy(), &world.to_string_lossy(), map)
                    ));
                }
            }
        }
    }
    let _one = ONE.lock();
    remove_unused(&folder, |name| !next.contains(name));
}

#[cfg(test)]
mod tests {
    use super::*;
    use atomic_world::world_map::MapWriter;

    #[test]
    fn every_version_of_a_map_is_copied_once() {
        let root = std::env::temp_dir().join(format!("atomic-template-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let world = root.join("templates/pit/worlds/arena");
        std::fs::create_dir_all(&world).unwrap();
        let from = world.join(MAPS[0]);
        let write = |chunks: i32| {
            // As somebody does who copies a file over it: it stays the same file.
            let temp = root.join("made.map");
            let mut w = MapWriter::create(&temp).unwrap();
            (0..chunks).for_each(|x| w.add(atomic_world::ChunkPos::new(x, 0), b"chunk").unwrap());
            w.finish().unwrap();
            std::fs::write(&from, std::fs::read(temp).unwrap()).unwrap();
        };
        let give = |to: &str| give(&root, "pit", "arena", MAPS[0], &root.join(to));
        let remove = |what: &str| std::fs::remove_file(root.join(what)).unwrap();
        let copies = || std::fs::read_dir(root.join(FOLDER)).map_or(0, |all| all.count());
        let chunks = |of: &str| WorldMap::open(&root.join(of)).unwrap().len();
        give("a").unwrap();
        assert!(!root.join("a").exists(), "a Template without a map");
        write(1);
        give("a").unwrap();
        give("b").unwrap();
        assert_eq!((copies(), chunks("a"), chunks("b")), (1, 1, 1));
        write(2);
        give("c").unwrap();
        assert_eq!((copies(), chunks("a"), chunks("c")), (2, 1, 2));
        // The first one goes with the last Instance that has it.
        remove("a");
        remove("b");
        write(3);
        give("d").unwrap();
        assert_eq!((copies(), chunks("c"), chunks("d")), (2, 2, 3));
        // Half of a file is no map, and leaves nothing behind.
        std::fs::write(&from, &std::fs::read(&from).unwrap()[..40]).unwrap();
        assert!(give("e").unwrap_err().contains("not complete") && !root.join("e").exists());
        assert_eq!(copies(), 2);
        remove("d");
        tidy(&root);
        assert_eq!((copies(), chunks("c")), (1, 2));
        write(4);
        give("f").unwrap();
        remove("f");
        tidy(&root);
        assert_eq!(copies(), 2, "the next Instance needs it");
        let _ = std::fs::remove_dir_all(root);
    }
}
