//! Instances that plugins make, Services they route, and going to somebody wherever they are.

use atomic_test::{BlockPos, Player, Plugin, Server, TestServer, World};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

fn probe() -> Plugin {
    Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/probe"))
}

const ROUTED: &str = "routing = \"plugin\"\nhandler = \"probe/pit\"\n";
const PIT: &str = "# The pit\nprivate = false\n\n[gameplay]\nmax_players = 5\nfeature_world_generation = false\nfeature_mob_ai = false\nview_distance = 2\nspawn = { world = \"pit\", x = 0.5, y = 64.0, z = 0.5 }\n";

/// A lobby and a Service without Instances of its own, with a Template for them.
fn network() -> TestServer {
    TestServer::new()
        .instance("lobby/main")
        .instance("survival/main")
        .gameplay("survival/main", json!({ "max_players": 2 }))
        .write("services/arena/service.toml", ROUTED)
        .write("templates/pit/instance.toml", PIT)
        .write("templates/pit/worlds/pit/world.toml", "type = \"empty\"\nspawn = { x = 0.5, y = 64.0, z = 0.5 }\n")
}

/// A folder for the server that stays while it stops and starts.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("atomic-instances-{}-{count}", std::process::id())))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[track_caller]
fn said(server: &Server, p: &Player, line: &str) -> String {
    p.messages();
    p.command(line);
    server.settle();
    p.messages().into_iter().map(|m| m.text).collect::<Vec<_>>().join("\n")
}

#[track_caller]
fn answers(server: &Server, p: &Player, line: &str, expected: &str) -> String {
    let said = said(server, p, line);
    assert!(said.contains(expected), "{line}: {said} instead of {expected}");
    said
}

/// The address in `InstanceInfo { service: "arena", instance: "pit-1", ..`.
fn address(said: &str) -> String {
    let after =
        |key: &str| said.split(key).nth(1).unwrap_or_else(|| panic!("{said}")).split('"').next().unwrap().to_string();
    format!("{}/{}", after("service: \""), after("instance: \""))
}

#[test]
fn an_instance_is_made_reset_and_retired() {
    let folder = Folder::new();
    let server = network().root(&folder.0).plugin(probe()).start();
    let root = &folder.0;
    let files = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let before = [files("network.toml"), files("services/arena/service.toml")];
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    let made = answers(&server, &alice, "probe new arena pit", "template: Some(\"pit\")");
    let pit = address(&made);
    assert!(made.contains("max_players: 5") && made.contains("awake: false"), "{made}");
    let own = root.join("runtime").join(&pit);
    assert!(own.join("instance.toml").is_file());

    // It has what the Template has: its settings, its World and its spawn.
    answers(&server, &bob, "instance arena", "");
    alice.command(&format!("instance {pit}"));
    server.settle();
    assert_eq!(alice.instance(), pit);
    let arena = World::named("pit").unwrap();
    let at = alice.state().position;
    assert_eq!((at.world, at.block()), (arena, BlockPos::new(0, 64, 0)));
    assert!(server.block_in(&pit, arena, BlockPos::new(0, 63, 0)).is("stone"));
    assert!(
        server.run(&pit, "execute in atomicmc:pit run setblock 1 64 1 gold_block")
            || server.run(&pit, "setblock 1 64 1 gold_block")
    );
    alice.command("probe mark");
    server.tick(2);
    assert!(server.block_in(&pit, arena, BlockPos::new(0, 63, 0)).is("gold_block"));
    let id = files(&format!("runtime/{pit}/instance.toml"));

    // As it was in the beginning, with the same address and another identity. Whoever was there is in the lobby.
    bob.command("instance lobby/main");
    server.settle();
    answers(&server, &bob, &format!("probe anew {pit}"), "anew ok");
    assert_eq!(alice.instance(), "lobby/main");
    assert_ne!(files(&format!("runtime/{pit}/instance.toml")), id);
    alice.command(&format!("instance {pit}"));
    server.settle();
    assert_eq!(alice.instance(), pit);
    assert!(server.block_in(&pit, arena, BlockPos::new(0, 63, 0)).is("stone"));

    answers(&server, &bob, &format!("probe retire {pit}"), "retired ok");
    assert_eq!(alice.instance(), "lobby/main");
    assert!(!own.exists());
    assert!(!alice.suggest("/instance ").contains(&pit));
    answers(&server, &bob, &format!("probe retire {pit}"), "Gone: There is no Instance");
    assert_eq!(before, [files("network.toml"), files("services/arena/service.toml")]);
}

#[test]
fn what_cannot_be_made_or_taken_away_says_why() {
    let folder = Folder::new();
    let server = network()
        .root(&folder.0)
        .plugin(probe())
        .write("templates/own/instance.toml", "plugins = [\"probe\"]\n")
        .write("templates/typo/instance.toml", "[gameplay]\nmax_player = 3\n")
        .start();
    let alice = server.join("Alice");
    for (line, why) in [
        ("probe new nowhere pit", "Gone: There is no Service nowhere"),
        ("probe new arena tip", "Gone: There is no Template \"tip\""),
        ("probe new arena ../lobby", "Gone: There is no Template"),
        ("probe new arena pit Pit", "Invalid: \"Pit\" cannot be the name"),
        ("probe new lobby pit main", "Invalid: There is an Instance lobby/main already"),
        ("probe new arena own", "a Template cannot have plugins of its own"),
        ("probe new arena typo", "unknown field `max_player`"),
        ("probe retire survival/main", "Forbidden: survival/main is in the configuration"),
        ("probe anew lobby/main", "Forbidden: lobby/main is in the configuration"),
    ] {
        answers(&server, &alice, line, why);
    }
    let left = |p: &str| std::fs::read_dir(folder.0.join(p)).map_or(0, |all| all.count());
    assert_eq!(left("runtime/arena"), 0);
    // The game does not wait, and the background does not have to.
    answers(&server, &alice, "probe brief arena", "brief ok \"arena/brief Some(\\\"pit\\\")\"");
}

#[test]
fn persistent_ones_outlive_the_server_and_others_do_not() {
    let folder = Folder::new();
    let server = network().root(&folder.0).plugin(probe()).start();
    let alice = server.join("Alice");
    let brief = address(&answers(&server, &alice, "probe new arena pit", "new ok"));
    answers(&server, &alice, "probe new arena pit home", "new ok");
    alice.command("instance arena/home");
    server.settle();
    alice.command("probe mark");
    server.tick(2);
    let old = &folder.0;
    alice.leave();
    server.restart();
    let alice = server.join("Alice");
    assert!(!old.join("runtime").join(&brief).exists());
    let all = alice.suggest("/instance ");
    assert!(all.contains(&"arena/home".into()) && !all.contains(&brief), "{all:?}");
    alice.command("instance arena/home");
    server.settle();
    assert_eq!(alice.instance(), "arena/home");
    assert!(server.block_in("arena/home", World::named("pit").unwrap(), BlockPos::new(0, 63, 0)).is("gold_block"));

    // `network reload` finds the same.
    assert_eq!(server.console("network reload"), ["Nothing has changed in the files"]);
    // Its folder stays for whoever misses it.
    alice.command("probe retire arena/home");
    server.settle();
    assert_eq!(alice.instance(), "lobby/main");
    assert!(!old.join("state/managed/arena/home").exists());
    assert_eq!(std::fs::read_dir(old.join("state/removed/instances")).unwrap().count(), 1);
    server.restart();
    assert!(!server.join("Bob").suggest("/instance ").contains(&"arena/home".into()));
}

#[test]
fn a_plugin_routes_a_service() {
    let server = network().plugin(probe()).start();
    let people: Vec<Player> = ["Alice", "Bob", "Carol"].map(|n| server.join(n)).into();
    assert!(people[0].suggest("/instance ").contains(&"arena".into()));
    // The first one gets a new pit, the second one the same, and the third one another.
    let pits: Vec<String> = people
        .iter()
        .map(|p| {
            p.command("instance arena");
            server.settle();
            p.instance()
        })
        .collect();
    assert!(pits[0].starts_with("arena/pit-") && pits[0] == pits[1] && pits[1] != pits[2], "{pits:?}");
    answers(&server, &people[2], "probe asked", "Carol from Some(\\\"lobby/main\\\")");
    people[2].command("instance lobby");
    server.settle();
    people[2].command("probe close true");
    answers(&server, &people[2], "instance arena", "The destination is not available right now");
    assert_eq!(people[2].instance(), "lobby/main");
}

#[test]
fn a_wrong_handler_keeps_the_server_from_starting() {
    let wrong = |handler: &str| {
        network()
            .plugin(probe())
            .write("services/arena/service.toml", &format!("routing = \"plugin\"\n{handler}"))
            .try_start()
            .err()
            .unwrap()
    };
    for (handler, why) in [
        ("", "needs a handler"),
        ("handler = \"probe\"", "the name of a plugin and that of its router"),
        ("handler = \"other/pit\"", "the plugin other is not enabled for this Service"),
        ("handler = \"probe/tip\"", "the plugin probe has no router tip. It has [\"pit\"]"),
        ("handler = \"probe/pit\"\ninstance = \"main\"", "can only set instance with fixed routing"),
    ] {
        let said = wrong(handler);
        assert!(said.contains(why), "{handler}: {said}");
    }
    let said = network()
        .plugin(probe())
        .write("services/arena/service.toml", "routing = \"random\"")
        .try_start()
        .err()
        .unwrap();
    assert!(said.contains("has no configured Instances"), "{said}");
}

#[test]
fn everybody_joins_where_a_plugin_says() {
    let server = network().plugin(probe()).write("network.toml", "bind = \"127.0.0.1:0\"\nmetrics_bind = \"127.0.0.1:0\"\nentry_service = \"arena\"\nplugins = [\"probe\"]\n").start();
    let alice = server.join("Alice");
    assert!(alice.instance().starts_with("arena/pit-"), "{}", alice.instance());
    answers(&server, &alice, "probe asked", "Alice from None");
}

#[test]
fn somebody_goes_to_somebody_else() {
    let server = network().plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    bob.command("instance survival");
    server.settle();
    bob.move_to(3.5, -60.0, -2.5);
    server.tick(2);
    let there = bob.state().position;
    assert!(alice.suggest("/probe to ").contains(&"Bob".into()));
    alice.command("probe to Bob");
    server.settle();
    let at = alice.state().position;
    assert_eq!((alice.instance().as_str(), at.x, at.y, at.z), ("survival/main", there.x, there.y, there.z));
    answers(&server, &alice, "probe went", "Ok(Moved { to: \\\"survival/main\\\" })");

    // In the same Instance, also in another World.
    bob.command("probe make side empty");
    server.settle();
    answers(&server, &alice, "probe to Bob", "to Ok(Moved { to: \"survival/main\" })");
    assert_eq!(alice.state().position.world, World::named("side").unwrap());

    // There is no place, and nobody there any more. Alice stays where she is.
    let carol = server.join("Carol");
    answers(&server, &carol, "probe to Bob", "to Err(Full)");
    assert_eq!(carol.instance(), "lobby/main");
    bob.leave();
    answers(&server, &carol, "probe to Bob", "Bob is not online");
    // A place is as good as somebody.
    answers(&server, &carol, "probe place survival/main 7 -60 7 nowhere", "place Err(Unavailable)");
    assert_eq!(carol.instance(), "lobby/main");
    carol.command("probe place survival/main 7 -60 7 side");
    server.settle();
    assert_eq!(
        (carol.instance().as_str(), carol.state().position.block()),
        ("survival/main", BlockPos::new(7, -60, 7))
    );
}

#[test]
fn a_group_stays_together() {
    let server = network().plugin(probe()).start();
    let mut people: Vec<Player> = ["Alice", "Bob", "Carol"].map(|n| server.join(n)).into();
    // Two places are not enough for three, so nobody goes.
    people[0].command("probe all survival");
    server.settle();
    answers(&server, &people[0], "probe went", "Alice Err(Full), Bob Err(Full), Carol Err(Full)");
    people.remove(2).leave();
    people[0].command("probe all arena");
    server.settle();
    let pit = people[0].instance();
    assert!(pit.starts_with("arena/pit-") && people[1].instance() == pit);
    answers(&server, &people[0], "probe asked", "from Some(\\\"lobby/main\\\")");
    answers(&server, &people[0], "probe went", &format!("Alice Ok(\\\"{pit}\\\"), Bob Ok(\\\"{pit}\\\")"));
}

#[test]
fn plugins_only_reach_their_own_service() {
    let server =
        network().plugin(probe().on("lobby")).write("services/arena/service.toml", ROUTED).try_start().err().unwrap();
    assert!(server.contains("the plugin probe is not enabled for this Service"), "{server}");
    let fixed = "routing = \"fewest_players\"\n";
    let start = |on: &str| {
        network().instance("arena/main").plugin(probe().on(on)).write("services/arena/service.toml", fixed).start()
    };
    let server = start("lobby");
    let alice = server.join("Alice");
    answers(
        &server,
        &alice,
        "probe new arena pit",
        "Forbidden: A plugin of a Service only makes Instances of that Service",
    );
    answers(&server, &alice, "probe new lobby pit", "new ok");
    drop(alice);
    drop(server);
    let server = start("lobby/main");
    let alice = server.join("Alice");
    answers(&server, &alice, "probe new lobby pit", "Forbidden: A plugin of an Instance cannot make others");
}
