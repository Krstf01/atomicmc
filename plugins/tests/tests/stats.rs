//! `/network stats`: what `docs/stats.md` promises.

use atomic_test::{Player, Server, TestServer};

/// Two Services, one of them with an Instance that sleeps. Alice is in the lobby and Bob in Survival.
fn network() -> Server {
    TestServer::new().instance("lobby/main").instance("survival/main").instance("survival/second").start()
}

#[track_caller]
fn has(lines: &[String], parts: &[&str]) {
    assert!(lines.iter().any(|l| parts.iter().all(|p| l.contains(p))), "no {parts:?} in {lines:#?}");
}

/// The answer comes from beside the ticks.
#[track_caller]
fn said(server: &Server, p: &Player, line: &str, first: &str) -> Vec<String> {
    p.messages();
    p.command(line);
    let mut all: Vec<String> = Vec::new();
    for _ in 0..200 {
        server.tick(1);
        let new = p.messages();
        if new.is_empty() && !all.is_empty() {
            break;
        }
        all.extend(new.into_iter().map(|m| m.text));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(all.first().is_some_and(|l| l.starts_with(first)), "{line}: {all:#?}");
    all
}

#[test]
fn it_measures_everything_a_service_and_an_instance() {
    let server = network();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    bob.command("instance survival/main");
    server.settle();
    assert_eq!(bob.instance(), "survival/main");
    server.tick(40);

    let all = server.console("network stats");
    assert_eq!(all[0], "The whole Network in the last 1 second");
    has(&all, &["  TPS: "]);
    has(&all, &["  MSPT: average ", "95% ", "slowest ", "slowest Instance "]);
    has(&all, &["  Load: ticking ", "% of a core"]);
    has(&all, &["  Players: 2 of "]);
    has(&all, &["  Ping: average ", "median ", "highest "]);
    has(&all, &["  RAM: server ", "whole system "]);
    has(&all, &["  lobby: 1 of 1 awake, 1 player, ", " ms per tick, ticking ", "ping "]);
    has(&all, &["  survival: 1 of 2 awake, 1 player, "]);

    let service = server.console("network stats survival");
    has(&service, &["  Players: 1 of "]);
    has(&service, &["(Bob)"]);
    has(&service, &["  main: 1 player, "]);
    has(&service, &["  1 asleep"]);
    assert!(!service.iter().any(|l| l.contains("lobby") || l.contains("RAM")), "{service:#?}");

    let one = server.console("network stats survival/main 300");
    has(&one, &["survival/main in the last "]);
    has(&one, &["  MSPT: average ", "slowest "]);

    has(&server.console("network stats survival/second"), &["survival/second sleeps"]);
    has(&server.console("network stats nowhere"), &["There is no Service or Instance nowhere"]);
    has(&server.console("network reload"), &["Nothing has changed"]);

    // In the game it is the same, for those who may.
    alice.messages();
    alice.command("network stats");
    server.tick(2);
    assert!(!alice.heard("TPS"), "not without the permission");
    server.console("rank grant Alice admin");
    let shown = said(&server, &alice, "network stats", "network › stats › The whole Network in the last ");
    has(&shown, &["  survival: 1 of 2 awake, 1 player, "]);
    said(&server, &alice, "network stats survival/main 2", "network › stats › survival/main in the last ");
    said(&server, &alice, "network stats nowhere", "network › stats › There is no Service or Instance nowhere");
    assert_eq!(alice.suggest("/network stats surv"), ["survival", "survival/main", "survival/second"]);
}

#[test]
fn a_network_where_nobody_is_has_an_answer() {
    let server = network();
    let all = server.console("network stats");
    has(&all, &["  TPS: 20.0"]);
    has(&all, &["  survival: 0 of 2 awake"]);
    has(&server.console("network stats survival"), &["survival sleeps"]);
}
