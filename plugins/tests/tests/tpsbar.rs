//! The `tpsbar` plugin on the real server.

use atomic_test::{Plugin, Server, TestServer};
use serde_json::json;

const HERE: &str = "survival/main";
/// Of Alice on a server in offline mode.
const BAR: &str = "tpsbar:10920508-d5d8-3eed-93d2-92f193afe7d7";

fn tpsbar() -> Plugin {
    Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/../tpsbar"))
}

fn has_bar(server: &Server) -> bool {
    server.run(HERE, &format!("bossbar get {BAR} players"))
}

#[test]
fn it_is_toggled_and_remembered() {
    let server = TestServer::new().instance(HERE).plugin(tpsbar()).start();
    let alice = server.join("Alice");
    alice.command("tpsbar");
    server.tick(2);
    assert!(!has_bar(&server), "not without the permission");

    server.console("rank grant Alice admin");
    alice.command("tpsbar");
    alice.expect("for Alice");
    server.tick(25);
    assert!(has_bar(&server));

    alice.leave();
    server.restart();
    let alice = server.join("Alice");
    server.tick(3);
    assert!(has_bar(&server), "it comes back");
    alice.command("tpsbar");
    server.tick(2);
    assert!(!has_bar(&server), "and goes away");
}

#[test]
fn others_need_a_permission() {
    let server = TestServer::new().instance(HERE).plugin(tpsbar()).start();
    let alice = server.join("Alice");
    let bob = server.join("Bob");
    server.console("rank grant Bob admin");
    bob.command("tpsbar Alice");
    bob.expect("for Alice");
    server.tick(2);
    assert!(has_bar(&server));
    alice.leave();
    server.tick(3);
    assert!(!has_bar(&server), "nothing stays behind");
}

#[test]
fn an_interval_of_nothing_is_refused() {
    let why = TestServer::new()
        .plugin(tpsbar().config(json!({ "interval": 0 })))
        .try_start()
        .err()
        .expect("it must not start");
    assert!(why.contains("interval"), "{why}");
}
