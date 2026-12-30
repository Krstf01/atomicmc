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

/// Everything below a folder that begins with a name.
fn found(folder: PathBuf, begins: &str) -> Vec<String> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(begins)).collect()
}

#[test]
fn a_reset_with_a_mistake_in_the_template_changes_nothing() {
    let folder = Folder::new();
    let root = &folder.0;
    let server = network().root(root).plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    let brief = address(&answers(&server, &bob, "probe new arena pit", "new ok"));
    answers(&server, &bob, "probe new arena pit home", "new ok");
    alice.command("instance arena/home");
    server.settle();
    alice.command("probe mark");
    server.tick(2);
    let pit = World::named("pit").unwrap();
    let marked = |address: &str| server.block_in(address, pit, BlockPos::new(0, 63, 0)).is("gold_block");
    let write = |text: &str| std::fs::write(root.join("templates/pit/instance.toml"), text).unwrap();

    write("[gameplay]\nmax_player = 5\n");
    for address in ["arena/home", &brief] {
        let said = answers(&server, &bob, &format!("probe anew {address}"), "unknown field `max_player`");
        assert!(said.contains("Failed") && said.contains(&format!("{address} stays as it is")), "{said}");
    }
    assert_eq!(alice.instance(), "arena/home", "nobody had to go");
    assert!(marked("arena/home"));
    assert!(bob.suggest("/instance ").contains(&brief));
    // Without the Template there is nothing to make it from.
    std::fs::rename(root.join("templates/pit"), root.join("templates/pot")).unwrap();
    answers(&server, &bob, "probe anew arena/home", "There is no Template");
    std::fs::rename(root.join("templates/pot"), root.join("templates/pit")).unwrap();
    write(PIT);

    // Its folder cannot go where those go that were taken away. It comes back with all that is in it.
    std::fs::write(root.join("state/removed"), "in the way").unwrap();
    let said = answers(&server, &bob, "probe anew arena/home", "arena/home is as it was");
    assert!(said.contains("Failed"), "{said}");
    alice.command("instance arena/home");
    server.settle();
    assert_eq!(alice.instance(), "arena/home");
    assert!(marked("arena/home"));
    std::fs::remove_file(root.join("state/removed")).unwrap();

    answers(&server, &bob, "probe anew arena/home", "anew ok");
    alice.command("instance arena/home");
    server.settle();
    assert!(!marked("arena/home"));
    assert_eq!(found(root.join("state/managed/arena"), "."), [""; 0]);
    assert_eq!(found(root.join("runtime/arena"), "."), [""; 0]);
}

#[test]
fn a_reset_that_the_server_did_not_finish_is_finished() {
    let folder = Folder::new();
    let root = &folder.0;
    let server = network().root(root).plugin(probe()).start();
    let alice = server.join("Alice");
    for name in ["early", "late", "later", "half"] {
        answers(&server, &alice, &format!("probe new arena pit {name}"), "new ok");
    }
    let managed = root.join("state/managed/arena");
    let id = |of: &str| -> String {
        let text = std::fs::read_to_string(managed.join(of).join("instance.toml")).unwrap();
        text.lines().find(|l| l.starts_with("storage_id")).unwrap().into()
    };
    let old = ["early", "late", "later"].map(id);
    alice.leave();
    drop(server);
    // The one that comes instead, complete, beside the old one.
    let next = |name: &str| {
        let to = managed.join(format!(".next-{name}"));
        std::fs::create_dir_all(to.join("worlds/pit")).unwrap();
        for file in ["instance.toml", "worlds/pit/world.toml"] {
            std::fs::copy(managed.join(name).join(file), to.join(file)).unwrap();
        }
        let config = std::fs::read_to_string(to.join("instance.toml")).unwrap();
        std::fs::write(to.join("instance.toml"), config.replace(&format!("arena.{name}."), "arena.next.")).unwrap();
    };
    let config = |name: &str| managed.join(name).join("instance.toml");
    ["early", "late", "later"].iter().for_each(|name| next(name));
    // It ended before the old one was gone, after that, and after its folder was away.
    std::fs::rename(config("late"), managed.join("late/instance.toml.retired")).unwrap();
    std::fs::remove_dir_all(managed.join("later")).unwrap();
    // This one is still being made, so nobody knows of it.
    std::fs::rename(managed.join("half"), managed.join(".new-half")).unwrap();
    std::fs::write(managed.join(".next-later/instance.toml"), {
        let text = std::fs::read_to_string(managed.join(".next-later/instance.toml")).unwrap();
        text.replace("arena.next.", "arena.other.")
    })
    .unwrap();

    let server = network().root(root).plugin(probe()).start();
    let alice = server.join("Alice");
    let all = alice.suggest("/instance arena/");
    assert_eq!(all, ["arena/early", "arena/late", "arena/later"]);
    assert_eq!(id("early"), old[0]);
    assert!(id("late") != old[1] && id("later") != old[2]);
    assert_eq!(found(managed.clone(), "."), [""; 0]);
    assert_eq!(found(root.join("state/removed/instances"), "arena.late-").len(), 1);
    alice.command("instance arena/late");
    server.settle();
    assert_eq!(alice.instance(), "arena/late");
}

/// Wait for an answer of a plugin that works beside the game.
fn waits(server: &Server, p: &Player, line: &str, answer: &str) {
    p.messages();
    p.command(line);
    let heard = std::cell::RefCell::new(Vec::new());
    server.wait_until(&format!("{line} answers {answer}"), || {
        heard.borrow_mut().extend(p.messages().into_iter().map(|m| m.text));
        heard.borrow().iter().any(|m: &String| m.contains(answer))
    });
}

#[test]
fn a_new_map_in_a_template_leaves_everybody_alone() {
    let folder = Folder::new();
    let root = &folder.0;
    let worldedit = || Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/../worldedit"));
    let start = || {
        let gameplay = json!({ "level_type": "flat", "gamemode": "creative", "view_distance": 2 });
        network().gameplay("lobby/main", gameplay).root(root).plugin(probe()).plugin(worldedit()).start()
    };
    let server = start();
    let boss = server.join("Boss");
    server.console("rank grant Boss admin");
    server.tick(5);
    // Maps that are wider than anybody sees.
    waits(&server, &boss, "//pos1 -80,100,-8", "First position");
    waits(&server, &boss, "//pos2 79,100,7", "Second position");
    let blocks = ["sandstone", "bricks", "glass"];
    for what in blocks {
        waits(&server, &boss, &format!("//set {what}"), "blocks changed");
        waits(&server, &boss, "//copy", "blocks copied");
        waits(&server, &boss, &format!("//schem save {what}"), "is saved");
    }
    let made = |what: &str| {
        boss.command(&format!("probe make {what} {what}.schem"));
        server.settle();
        let map = root.join(format!("services/lobby/instances/main/worlds/{what}/overworld.map"));
        assert!(map.is_file(), "{:?}", boss.messages());
        std::fs::read(map).unwrap()
    };
    let maps = blocks.map(made);
    let template = root.join("templates/pit/worlds/pit/overworld.map");
    std::fs::write(&template, &maps[0]).unwrap();
    std::fs::write(template.with_file_name("world.toml"), "type = \"empty\"\nspawn = { x = 0.5, y = 70.0, z = 0.5 }\n")
        .unwrap();

    let pit = World::named("pit").unwrap();
    // Somewhere nobody has been yet, a bit further each time.
    let ground = |server: &Server, address: &str, x: i32| {
        let found = (0..=20).map(|y| server.block_in(address, pit, BlockPos::new(x, 54 + y, 0))).find(|b| !b.is_air());
        found.map(|b| b.name().trim_start_matches("minecraft:").to_string())
    };
    let new = |server: &Server, p: &Player, name: &str| {
        answers(server, p, &format!("probe new arena pit {name}"), "new ok");
        p.command(&format!("instance arena/{name}"));
        server.settle();
        assert_eq!(p.instance(), format!("arena/{name}"));
    };
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    new(&server, &alice, "one");
    new(&server, &bob, "two");
    let copies = || found(root.join("state/maps"), "pit.pit.overworld.").len();
    assert_eq!(copies(), 1);
    let edge = [78, 70, -78, -62, 62];
    let first = ground(&server, "arena/one", 0);
    assert_eq!(first.as_deref(), Some("sandstone"));

    // Written over, which leaves it the same file.
    std::fs::write(&template, &maps[1]).unwrap();
    assert_eq!(ground(&server, "arena/one", edge[0]), first);
    answers(&server, &boss, "probe anew arena/two", "anew ok");
    bob.command("instance arena/two");
    server.settle();
    assert_eq!(ground(&server, "arena/two", 0).as_deref(), Some("bricks"));
    assert_eq!(ground(&server, "arena/one", edge[1]), first);
    assert_eq!(copies(), 2);

    // Taken away, and another one put there.
    std::fs::remove_file(&template).unwrap();
    std::fs::write(&template, &maps[2]).unwrap();
    answers(&server, &boss, "probe anew arena/two", "anew ok");
    bob.command("instance arena/two");
    server.settle();
    assert_eq!(ground(&server, "arena/two", 0).as_deref(), Some("glass"));
    assert_eq!(ground(&server, "arena/one", edge[2]), first);

    // It is still the same one after a restart.
    server.restart();
    let alice = server.join("Alice");
    alice.command("instance arena/one");
    server.settle();
    for x in edge {
        assert_eq!(ground(&server, "arena/one", x), first);
    }
}

#[test]
fn plugins_can_be_off_where_plugins_made_something() {
    let folder = Folder::new();
    let root = &folder.0;
    let network_file = |plugins: &str| {
        format!(
            "bind = \"127.0.0.1:0\"\nmetrics_bind = \"127.0.0.1:0\"\nentry_service = \"lobby\"\nplugins = [{plugins}]\n"
        )
    };
    let scoreboard = Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/../scoreboard"));
    let server = network()
        .root(root)
        .plugin(probe())
        .plugin(scoreboard)
        .write("network.toml", &network_file("\"probe\", \"scoreboard\""))
        .start();
    let alice = server.join("Alice");
    let console = |line: &str, says: &str| {
        let said = server.console(line).join("\n");
        assert!(said.contains(says), "{line}: {said} instead of {says}");
    };
    // A Service without Instances is a place, too, and its router has to stay.
    assert!(alice.suggest("/instance ").contains(&"arena".into()));
    console("plugins unload scoreboard --service arena", "Unloaded scoreboard from Service arena");
    console("plugins load scoreboard --service arena", "Loaded scoreboard for Service arena");
    console("plugins unload probe --service arena", "Nothing changed. Service arena: the plugin probe is not enabled");
    for name in ["home", "away"] {
        answers(&server, &alice, &format!("probe new arena pit {name}"), "new ok");
    }
    console("plugins unload scoreboard --instance arena/home", "Unloaded scoreboard from Instance arena/home");
    let config = || std::fs::read_to_string(root.join("state/managed/arena/home/instance.toml")).unwrap();
    assert!(config().contains("plugins_off = [\"scoreboard\"]"));
    assert_eq!(server.console("network reload"), ["Nothing has changed in the files"]);
    server.restart();
    let alice = server.join("Alice");
    console("plugins unload scoreboard --instance arena/home", "scoreboard does not run in Instance arena/home");
    assert_eq!(server.console("network reload"), ["Nothing has changed in the files"]);
    // Nobody remembers it once the Instance is gone.
    answers(&server, &alice, "probe anew arena/home", "anew ok");
    assert!(!config().contains("plugins_off"));
    assert_eq!(server.console("network reload"), ["Nothing has changed in the files"]);
    console("plugins unload scoreboard --instance arena/home", "Unloaded scoreboard");
    answers(&server, &alice, "probe retire arena/home", "retired ok");
    assert_eq!(server.console("network reload"), ["Nothing has changed in the files"]);
    console("plugins unload scoreboard --network", "Unloaded scoreboard from the Network");
    console("plugins load scoreboard --network", "Loaded scoreboard for the Network");
    // One of its own is a matter for the Service.
    std::fs::copy(root.join("plugins/scoreboard.wasm"), root.join("plugins/board.wasm")).unwrap();
    console(
        "plugins load board --instance arena/away",
        "was made from a Template, so it has the plugins of its Service",
    );
}

#[test]
fn a_service_without_instances_has_plugins_like_any_other() {
    let folder = Folder::new();
    let root = &folder.0;
    drop((probe(), Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/../scoreboard"))));
    let built = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/wasm32-unknown-unknown/release"));
    std::fs::create_dir_all(root.join("plugins")).unwrap();
    for (from, to) in [("probe", "probe"), ("scoreboard", "board")] {
        std::fs::copy(built.join(format!("{from}.wasm")), root.join(format!("plugins/{to}.wasm"))).unwrap();
    }
    let service = format!("{ROUTED}plugins = [\"probe\"]\n");
    let server = network().root(root).write("services/arena/service.toml", &service).start();
    let console = |line: &str, says: &str| {
        let said = server.console(line).join("\n");
        assert!(said.contains(says), "{line}: {said} instead of {says}");
    };
    console("plugins reload probe", "Reloaded probe for Service arena");
    console("plugins load probe --service arena", "probe is loaded already");
    console("plugins load board --service arena", "Loaded board for Service arena");
    // Loading it elsewhere leaves the one that waits for its first Instance alone.
    console("plugins load probe --service survival", "Loaded probe for Service survival");
    console("plugins unload probe --service survival", "Unloaded probe from Service survival");
    console("plugins reload board", "Reloaded board for Service arena");
    console("plugins unload board --service arena", "Unloaded board from Service arena");
    console("plugins reload board", "board does not run in the Network");

    // Nobody may do that without the permission, also if there is no Instance to have it in.
    let alice = server.join("Alice");
    let refused = said(&server, &alice, "plugins load board --service arena");
    assert!(!refused.contains("Load"), "{refused}");
    console("plugins unload board --service arena", "board does not run in Service arena");
    server.console("rank grant Alice admin");
    server.tick(2);
    waits(&server, &alice, "plugins load board --service arena", "Loaded board for Service arena");
    let player = server.join("Bob");
    player.command("instance arena");
    server.settle();
    assert!(player.instance().starts_with("arena/pit-"), "{}", player.instance());
}
