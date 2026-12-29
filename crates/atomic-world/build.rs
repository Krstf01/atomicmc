//! Names the terrain generator, so that chunks on disk outlive an update of the server that does
//! not change what is generated.
//!
//! Decorating a chunk runs the block engine, so nearly everything in this crate can change a block.
//! The name is a hash of all of it and of the block data: better to generate once too often than to
//! keep terrain that a new world would not have.

use std::fs;
use std::path::{Path, PathBuf};
use xxhash_rust::xxh3::Xxh3;

/// Files that only read finished chunks.
const HARMLESS: [&str; 1] = ["mca.rs"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files(&p, out);
        } else if !HARMLESS.iter().any(|h| p.ends_with(h)) {
            out.push(p);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let mut h = Xxh3::new();
    for root in ["src", "../atomic-data/src"] {
        println!("cargo:rerun-if-changed={root}");
        let mut l = Vec::new();
        files(Path::new(root), &mut l);
        // The same on every system: neither the order of a folder nor its separators count.
        let mut l: Vec<(String, PathBuf)> =
            l.into_iter().map(|p| (p.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join("/"), p)).collect();
        l.sort();
        for (name, path) in l {
            let mut b = fs::read(&path).unwrap();
            if name.ends_with(".rs") {
                // Git may check sources out with other line ends.
                b.retain(|c| *c != b'\r');
            }
            h.update(&(name.len() as u64).to_le_bytes());
            h.update(name.as_bytes());
            h.update(&(b.len() as u64).to_le_bytes());
            h.update(&b);
        }
    }
    println!("cargo:rustc-env=ATOMIC_TERRAIN={:016x}", h.digest());
}
