//! An ordinary Paper plugin, compiled ahead of time to a program, on the real server. An experiment.
//!
//! `ATOMIC_JAVA_DEMO` is the path of that program, with a name that ends in `.program`. Without it, nothing is tested.
#![cfg(unix)]

use atomic_test::{BlockPos, Plugin, Server, TestServer};
use std::path::PathBuf;
use std::time::Instant;

/// Every test names it differently, to tell the programs apart.
fn demo(name: &str) -> Option<Plugin> {
    let file = PathBuf::from(std::env::var_os("ATOMIC_JAVA_DEMO")?);
    Some(Plugin::file(file).named(name))
}

fn start(name: &str) -> Option<Server> {
    let Some(demo) = demo(name) else {
        eprintln!("ATOMIC_JAVA_DEMO is not set, so nothing was tested");
        return None;
    };
    Some(TestServer::new().instance("survival/main").plugin(demo).start())
}

/// Programs that run the plugin of this name: their ids and KiB of memory: resident, private,
/// and resident with shared pages split between those that use them.
fn programs(name: &str) -> Vec<(u32, u64, u64, u64)> {
    let me = std::process::id();
    let status = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |text: &str, name: &str| -> u64 {
        text.lines().find_map(|l| l.strip_prefix(name)?.split_whitespace().next()?.parse().ok()).unwrap_or(0)
    };
    let ids = std::fs::read_dir("/proc").unwrap().filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok());
    ids.map(|pid| (pid, status(pid)))
        .filter(|(_, s)| s.starts_with(&format!("Name:\t{name}.program\n")) && field(&status(field(s, "PPid:") as u32), "PPid:") == me as u64)
        .map(|(pid, s)| {
            let pages = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
            let private = field(&pages, "Private_Clean:") + field(&pages, "Private_Dirty:");
            (pid, field(&s, "VmRSS:"), private, field(&pages, "Pss:"))
        })
        .collect()
}

#[test]
fn a_paper_plugin_plays() {
    let Some(server) = start("plays") else { return };
    let alice = server.join("Alice");
    alice.expect("Welcome Alice");
    alice.command("hello one two");
    alice.expect("Hello from Java, Alice! 2 words");
    alice.command("hi");
    alice.expect("Alice! 0 words");

    alice.command("later");
    server.tick(10);
    assert!(!alice.heard("One second later"));
    server.tick(15);
    alice.expect("One second later");

    server.run("survival/main", "gamemode creative Alice");
    let on = alice.state().position.block();
    let (at, above) = (BlockPos::new(on.x + 1, on.y + 1, on.z), BlockPos::new(on.x + 1, on.y + 6, on.z));
    let set = |block: &str| assert!(server.run("survival/main", &format!("setblock {} {} {} {block}", at.x, at.y, at.z)));
    set("minecraft:oak_log");
    alice.break_block(at);
    alice.expect("OAK_LOG is number 1");
    assert!(server.block("survival/main", at).is("air"));
    assert!(server.block("survival/main", above).is("gold_block"));

    set("minecraft:diamond_block");
    alice.break_block(at);
    alice.expect("Not the diamonds");
    assert!(server.block("survival/main", at).is("diamond_block"));
}

#[test]
fn the_server_survives_its_death() {
    let Some(server) = start("dies") else { return };
    let alice = server.join("Alice");
    alice.expect("Welcome Alice");
    let before = programs("dies");
    assert_eq!(before.len(), 1, "{before:?}");
    assert!(std::process::Command::new("kill").args(["-9", &before[0].0.to_string()]).status().unwrap().success());
    server.tick(5);
    alice.command("hello");
    alice.expect("Hello from Java, Alice! 0 words");
    let after = programs("dies");
    assert!(after.len() == 1 && after[0].0 != before[0].0, "{before:?} {after:?}");
}

/// Prints what it costs. `--ignored --nocapture`, and another command than /hello in `ATOMIC_JAVA_COMMAND`.
#[test]
#[ignore = "measures"]
fn costs() {
    let Some(plugin) = demo("costs") else { return };
    let command = std::env::var("ATOMIC_JAVA_COMMAND").unwrap_or_else(|_| "hello".into());
    for copies in [1, 5] {
        let begun = Instant::now();
        let mut setup = TestServer::new().plugin(plugin.clone());
        for i in 0..copies {
            setup = setup.instance(&format!("survival/w{i}"));
        }
        let server = setup.start();
        println!("{copies} Instances: ready after {} ms", begun.elapsed().as_millis());
        let alice = server.join("Alice");
        // Instances sleep while nobody is there.
        let others: Vec<_> = (1..copies).map(|i| (i, server.join(&format!("Bob{i}")))).collect();
        for (i, bob) in &others {
            bob.command(&format!("instance survival/w{i}"));
            server.settle();
            assert_eq!(bob.instance(), format!("survival/w{i}"));
        }
        server.tick(100);
        println!("  id, resident, private, share of the total, in KiB: {:?}", programs("costs"));
        if copies == 1 {
            let on = alice.state().position.block();
            let at = BlockPos::new(on.x + 1, on.y + 1, on.z);
            server.run("survival/w0", "gamemode creative Alice");
            server.trace();
            for _ in 0..300 {
                server.run("survival/w0", &format!("setblock {} {} {} minecraft:oak_log", at.x, at.y, at.z));
                alice.break_block(at);
                alice.command(&command);
                server.tick(1);
            }
            let mut by = std::collections::BTreeMap::<String, Vec<u64>>::new();
            for t in server.trace() {
                by.entry(t.what.clone()).or_default().push(t.us);
            }
            for (what, mut all) in by {
                all.sort_unstable();
                println!("  {what}: {} calls, median {} us, 99% {} us, longest {} us", all.len(), all[all.len() / 2], all[all.len() * 99 / 100], all[all.len() - 1]);
            }
            println!("  the same afterwards: {:?}", programs("costs"));
        }
    }
}
