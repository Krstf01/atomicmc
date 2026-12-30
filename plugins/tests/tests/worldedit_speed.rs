//! How fast large edits are, from the command to the last block, as the player reads it. Run it on a release build:
//!
//! ```sh
//! ATOMIC_SERVER=../target/release/atomic-server cargo test --release -p reference-tests --test worldedit_speed -- --ignored --nocapture
//! ```

use atomic_test::{Player, Plugin, Server, TestServer};
use std::time::Instant;

const HERE: &str = "survival/main";

/// The server's own time in milliseconds, how many blocks, and the longest tick meanwhile.
fn run(server: &Server, alice: &Player, line: &str) -> (f64, u64, f64) {
    alice.messages();
    let begun = Instant::now();
    alice.command(line);
    let mut longest: f64 = 0.0;
    loop {
        // A tick every 50 ms, as in the game.
        let tick = Instant::now();
        server.tick(1);
        longest = longest.max(tick.elapsed().as_secs_f64() * 1000.0);
        if let Some(m) = alice
            .messages()
            .into_iter()
            .map(|m| m.text)
            .find(|m| m.contains(" in ") || m.contains("limit") || m.contains("nothing"))
        {
            let number = |t: &str| {
                t.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse::<f64>().unwrap_or(0.0)
            };
            let (what, time) = m.rsplit_once(" in ").unwrap_or_else(|| panic!("{line}: {m}"));
            let unit = if time.contains("ms") { 1.0 } else { 1000.0 };
            let blocks = what.split(" block").next().and_then(|b| b.split(' ').next_back()).map_or(0.0, number);
            return (number(time) * unit, blocks as u64, longest);
        }
        assert!(begun.elapsed().as_secs() < 120, "{line} takes too long");
        std::thread::sleep(std::time::Duration::from_millis(50).saturating_sub(tick.elapsed()));
    }
}

#[test]
#[ignore = "measures"]
fn large_edits() {
    let plugin = Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/../worldedit"));
    let server = TestServer::new().instance(HERE).plugin(plugin).start();
    let alice = server.join("Alice");
    server.console("rank grant Alice admin");
    server.run(HERE, "gamemode spectator Alice");
    server.run(HERE, "tp Alice 0.5 260 0.5 0 0");
    server.tick(100);
    let mut results: Vec<(String, Vec<f64>, u64, f64)> = Vec::new();
    let rounds = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(5);
    for _ in 0..rounds {
        alice.command("//sel cuboid");
        alice.command("//pos1 -128,0,-128");
        alice.command("//pos2 127,127,127");
        for line in [
            "//set stone",
            "//set dirt",
            "//set 50%stone,30%dirt,20%andesite",
            "//replace dirt glass",
            "//replace stone,glass 50%oak_planks,50%bricks",
            "//set #simplex[10][stone,dirt,andesite]",
            "//walls gold_block",
            "//copy",
            "//set air",
            "//paste",
            "//undo",
            "//redo",
            "//smooth 4",
            "//naturalize",
            "//overlay grass_block",
            "//set 0",
            "//sphere stone 60",
            "//hsphere glass 64",
            "//cyl 50%stone,50%dirt 60 100",
            "//generate stone (x*x+y*y+z*z)<0.8",
            "//undo 5",
        ] {
            let (ms, blocks, longest) = run(&server, &alice, line);
            server.settle();
            match results.iter_mut().find(|r| r.0 == line) {
                Some(r) => {
                    r.1.push(ms);
                    r.3 = r.3.max(longest);
                }
                None => results.push((line.into(), vec![ms], blocks, longest)),
            }
        }
        alice.command("//clearhistory");
    }
    println!("| Command | Blocks | Median | Million blocks/s | Longest tick |\n| --- | --- | --- | --- | --- |");
    for (line, mut all, blocks, longest) in results {
        all.sort_by(f64::total_cmp);
        let ms = all[all.len() / 2];
        println!("| `{line}` | {blocks} | {ms:.0} ms | {:.0} | {longest:.0} ms |", blocks as f64 / ms / 1000.0);
    }
}
