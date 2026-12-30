//! Real Paper plugins, compiled ahead of time to programs, on the real server. An experiment, like `java.rs`.
//!
//! `ATOMIC_JAVA_ESSENTIALS` and `ATOMIC_JAVA_WORLDGUARD` are the paths of programs whose names end in `.program`.
//! Nothing is tested without them.
#![cfg(unix)]

use atomic_test::{BlockPos, Player, Plugin, Server, TestServer};

fn start(variable: &str, name: &str) -> Option<Server> {
    let Some(file) = std::env::var_os(variable) else {
        eprintln!("{variable} is not set, so nothing was tested");
        return None;
    };
    // WorldGuard only looks at liquids and fire when told to.
    let config = "regions:\n    high-frequency-flags: true\n    protect-against-liquid-flow: true\n";
    let server = TestServer::new().write("state/plugins/programs/survival.main/worldguard/WorldGuard/config.yml", config);
    Some(server.instance("survival/main").plugin(Plugin::file(file).named(name)).start())
}

/// Run a command and give what is needed for work on other threads the time of some ticks.
#[track_caller]
fn said(server: &Server, p: &Player, line: &str) -> Vec<String> {
    p.messages();
    p.command(line);
    for _ in 0..10 {
        server.tick(2);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let said: Vec<String> = p.messages().into_iter().map(|m| m.text).collect();
    println!("/{line} -> {said:?}");
    said
}

#[track_caller]
fn answers(server: &Server, p: &Player, line: &str, expected: &str) {
    let said = said(server, p, line);
    assert!(said.iter().any(|l| l.contains(expected)), "{line}: {said:#?} instead of {expected:?}");
}

#[test]
fn essentials() {
    let Some(server) = start("ATOMIC_JAVA_ESSENTIALS", "essentials") else { return };
    let alice = server.join("Alice");
    server.console("op Alice");
    let home = alice.state().position.block();
    answers(&server, &alice, "sethome base", "Home set");
    answers(&server, &alice, "tppos 40 90 40", "Teleporting");
    let there = alice.state().position.block();
    // It looks for a safe place nearby.
    assert!((there.x - 40).abs() <= 3 && (there.z - 40).abs() <= 3, "{there:?}");
    answers(&server, &alice, "home base", "Teleporting to base");
    assert_eq!(alice.state().position.block(), home);
    answers(&server, &alice, "setwarp shop", "Warp shop set");
    answers(&server, &alice, "balance", "$0");
    answers(&server, &alice, "eco give Alice 100", "$100");
    answers(&server, &alice, "balance", "$100");
    answers(&server, &alice, "kit tools", "Received kit tools");
    assert_eq!(alice.state().count("minecraft:stone_pickaxe"), 1);
    answers(&server, &alice, "nick Bobby", "Bobby");

    // What players may do without being operators is up to the permissions of the server.
    let bob = server.join("Bob");
    let refused = said(&server, &bob, "eco give Bob 100");
    assert!(!refused.iter().any(|l| l.contains("$100")), "{refused:?}");

    // Homes and money are files of the plugin, so they outlast a restart.
    server.restart();
    let alice = server.join("Alice");
    answers(&server, &alice, "balance", "$100");
    answers(&server, &alice, "home base", "Teleporting to base");
}

#[test]
fn worldguard() {
    let Some(server) = start("ATOMIC_JAVA_WORLDGUARD", "worldguard") else { return };
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    server.console("op Alice");
    let on = alice.state().position.block();
    let (inside, outside) = (BlockPos::new(on.x + 1, on.y + 1, on.z), BlockPos::new(on.x + 1, on.y + 1, on.z + 3));
    said(&server, &alice, &format!("//pos1 {},{},{}", on.x - 2, on.y - 5, on.z - 2));
    said(&server, &alice, &format!("//pos2 {},{},{}", on.x + 2, on.y + 5, on.z + 2));
    answers(&server, &alice, "region define house", "house");
    for p in [inside, outside] {
        assert!(server.run("survival/main", &format!("setblock {} {} {} minecraft:oak_log", p.x, p.y, p.z)));
    }
    for name in ["Alice", "Bob"] {
        server.run("survival/main", &format!("gamemode creative {name}"));
    }
    server.run("survival/main", &format!("tp Bob {} {} {}", on.x, on.y, on.z + 1));
    bob.break_block(outside);
    assert!(server.block("survival/main", outside).is("air"));
    bob.break_block(inside);
    println!("Bob heard {:?}", bob.messages());
    assert!(server.block("survival/main", inside).is("oak_log"), "Bob broke a block of a region");
    answers(&server, &alice, "region addmember house Bob", "house");
    bob.break_block(inside);
    assert!(server.block("survival/main", inside).is("air"), "a member may build");

    // What nobody does by hand: pistons, liquids, fire and walking in.
    let run = |line: String| assert!(server.run("survival/main", &line), "{line}");
    let at = |x: i32, y: i32, z: i32| server.block("survival/main", BlockPos::new(on.x + x, on.y + y, on.z + z)).name().to_string();
    answers(&server, &alice, "region removemember house Bob", "house");
    run("tp Bob ~ ~ ~20".replace("~ ~ ~20", &format!("{}.5 {} {}.5", on.x + 3, on.y, on.z)));
    run(format!("setblock {} {} {} minecraft:piston[facing=west]", on.x + 4, on.y, on.z - 1));
    run(format!("setblock {} {} {} minecraft:stone", on.x + 3, on.y, on.z - 1));
    run(format!("setblock {} {} {} minecraft:redstone_block", on.x + 5, on.y, on.z - 1));
    server.tick(6);
    assert_eq!([at(3, 0, -1), at(2, 0, -1)], ["minecraft:stone", "minecraft:air"], "a piston pushed into a region");
    for (flag, block) in [("water-flow", "water"), ("lava-flow", "lava")] {
        run(format!("setblock {} {} {} minecraft:{block}", on.x + 3, on.y, on.z + 1));
        server.tick(80);
        assert_eq!([at(2, 0, 1), at(4, 0, 1)], ["minecraft:air".to_string(), format!("minecraft:{block}")], "{block} flowed into a region");
        run(format!("fill {} {} {} {} {} {} minecraft:air", on.x + 3, on.y, on.z - 6, on.x + 9, on.y, on.z + 8));
        server.tick(5);
        answers(&server, &alice, &format!("region flag house {flag} deny"), "set");
        run(format!("setblock {} {} {} minecraft:{block}", on.x, on.y, on.z));
        server.tick(80);
        assert_eq!(at(1, 0, 0), "minecraft:air", "{block} flowed in spite of its flag");
        run(format!("setblock {} {} {} minecraft:air", on.x, on.y, on.z));
    }
    answers(&server, &alice, "region flag house fire-spread deny", "set");
    run("gamerule doFireTick true".into());
    run(format!("fill {} {} {} {} {} {} minecraft:white_wool", on.x - 1, on.y, on.z - 1, on.x + 1, on.y + 1, on.z + 1));
    run(format!("fill {} {} {} {} {} {} minecraft:fire", on.x - 1, on.y + 2, on.z - 1, on.x + 1, on.y + 2, on.z + 1));
    server.tick(1500);
    let wool = (0..18).filter(|i| at(i % 3 - 1, i / 9, i / 3 % 3 - 1) == "minecraft:white_wool").count();
    assert_eq!(wool, 18, "a region burned");
    run(format!("fill {} {} {} {} {} {} minecraft:air", on.x - 1, on.y, on.z - 1, on.x + 1, on.y + 3, on.z + 1));

    answers(&server, &alice, "region flag house greeting Welcome home", "set");
    let (x, y, z) = (f64::from(on.x) + 0.5, f64::from(on.y), f64::from(on.z) + 0.5);
    run(format!("tp Bob {} {y} {z}", x + 4.0));
    server.tick(2);
    bob.messages();
    bob.move_to(x + 3.0, y, z);
    bob.move_to(x + 2.0, y, z);
    server.tick(2);
    let heard = bob.messages();
    assert!(heard.iter().any(|m| m.text.contains("Welcome home")), "{heard:?}");
    assert_eq!(bob.state().position.x, x + 2.0);
    bob.move_to(x + 3.0, y, z);
    answers(&server, &alice, "region flag house entry deny", "set");
    server.tick(2);
    bob.move_to(x + 2.0, y, z);
    server.tick(2);
    println!("Bob heard {:?}", bob.messages());
    assert_eq!(bob.state().position.x, x + 3.0, "Bob got into a region");
    // A handler that fails keeps things from happening, too.
    let failed: Vec<_> = server.trace().into_iter().filter(|t| t.what.starts_with("before") && t.outcome.starts_with(['e', 'c'])).collect();
    assert!(failed.is_empty(), "{:?}", failed.iter().map(|t| (&t.what, &t.outcome)).next());
}
