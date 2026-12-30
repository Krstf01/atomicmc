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
    Some(TestServer::new().instance("survival/main").plugin(Plugin::file(file).named(name)).start())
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
}
