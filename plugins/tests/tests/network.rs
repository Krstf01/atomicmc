//! Plays through `examples/network` the way `docs/example-network.md` describes it.

use atomic_test::{BlockPos, Player, Plugin, Server, TestServer};
use std::path::{Path, PathBuf};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The example as it comes, with the plugins in its folder. Only the world is a flat one, which is quicker.
fn example(change: impl Fn(&Path)) -> (Server, Folder) {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("atomic-example-{}-{count}", std::process::id()));
    copy(&repository().join("examples/network"), &root);
    std::fs::create_dir_all(root.join("plugins")).unwrap();
    // The build of the workspace has all plugins in one folder.
    let _ = Plugin::build(repository().join("plugins/economy"));
    let built = repository().join("plugins/target/wasm32-unknown-unknown/release");
    for name in ["economy", "scoreboard", "shop", "spawn-protection", "lobby-compass"] {
        let _ = Plugin::build(repository().join("plugins").join(name));
        std::fs::copy(built.join(format!("{}.wasm", name.replace('-', "_"))), root.join(format!("plugins/{name}.wasm"))).unwrap();
    }
    let survival = root.join("services/survival/instances/main/instance.toml");
    let text = std::fs::read_to_string(&survival).unwrap();
    std::fs::write(&survival, text.replace("[gameplay]", "[gameplay]\nlevel_type = \"flat\"\nspawn_monsters = false")).unwrap();
    change(&root);
    (TestServer::new().root(&root).start(), Folder(root))
}

/// Through the lobby with the compass.
fn to_survival(server: &Server, player: &Player) {
    player.hold(4);
    player.use_item();
    let menu = player.state().menu.expect("the compass opens a menu");
    assert_eq!(menu.title, "Where to?");
    player.click(menu.find("Survival").expect("Survival is a destination"));
    server.settle();
    assert_eq!(player.instance(), "survival/main");
}

fn under(player: &Player) -> BlockPos {
    player.state().position.block().offset(0, -1, 0)
}

#[test]
fn from_the_lobby_to_the_shop_and_back_after_a_restart() {
    let (server, _folder) = example(|_| ());
    let alice = server.join("Alice");
    server.tick(25);
    server.settle();
    let state = alice.state();
    assert_eq!(state.instance, "lobby/main");
    assert!(state.inventory[4].as_ref().is_some_and(|i| i.is("compass")));
    assert_eq!(state.sidebar.unwrap().lines, ["Welcome, Alice", "", "Online: 1", "", "Use the compass"]);

    // The lobby is protected, and the compass stays.
    let ground = under(&alice);
    alice.break_block(ground);
    alice.hold(4);
    alice.drop_item();
    alice.expect("You will need that");
    assert_eq!(alice.state().count("compass"), 1);
    assert!(server.block("lobby/main", ground).is("grass_block"));

    to_survival(&server, &alice);
    server.tick(25);
    server.settle();
    let state = alice.state();
    assert_eq!(state.count("compass"), 0, "each Instance has an inventory of its own");
    let sidebar = state.sidebar.unwrap();
    assert_eq!((sidebar.title.as_str(), &sidebar.lines[..2]), ("Survival", &["Money: $100".to_string(), "Rank: default".into()][..]));

    // The spawn is protected, with a word about it.
    let ground = under(&alice);
    alice.messages();
    alice.break_block(ground);
    alice.expect("The spawn is protected");
    assert!(server.block("survival/main", ground).is("grass_block"));

    alice.command("shop");
    let menu = alice.state().menu.expect("/shop opens a menu");
    assert_eq!(menu.title, "Shop");
    assert_eq!(menu.find("You have $100"), Some(8));
    alice.click(menu.find("diamond").unwrap());
    server.tick(21);
    server.settle();
    let state = alice.state();
    assert_eq!(state.count("diamond"), 1);
    assert_eq!(state.menu.unwrap().find("You have $20"), Some(8));
    assert_eq!(state.sidebar.unwrap().lines[0], "Money: $20");

    server.restart();
    let alice = server.join("Alice");
    // The wallet follows the player, and lasts.
    alice.command("balance");
    alice.expect("Alice has $20");
    to_survival(&server, &alice);
    assert_eq!(alice.state().count("diamond"), 1);
}

#[test]
fn nobody_pays_for_nothing_or_gets_something_for_nothing() {
    let (server, _folder) = example(|_| ());
    let alice = server.join("Alice");
    to_survival(&server, &alice);
    alice.command("shop");
    let bread = alice.state().menu.unwrap().find("bread").unwrap();
    // Faster than anybody can click, and in every way.
    (0..6).for_each(|_| alice.click(bread));
    (0..6).for_each(|_| alice.shift_click(bread));
    let state = alice.state();
    assert_eq!(state.count("bread"), 80, "100 money buys 10 times 8 bread");
    assert!(alice.heard("$0 is not enough"));
    alice.close_menu();
    assert_eq!(alice.state().count("bread"), 80, "nothing of the menu stays in the inventory");

    let bob = server.join("Bob");
    to_survival(&server, &bob);
    assert!(server.run("survival/main", "give Bob dirt 2240"), "35 stacks");
    assert!(server.run("survival/main", "give Bob bread 60"));
    assert_eq!(bob.state().inventory[..36].iter().flatten().count(), 36);
    bob.command("shop");
    bob.click(bread);
    bob.expect("Your inventory is full");
    assert_eq!(bob.state().count("bread"), 60);
    bob.command("balance");
    bob.expect("Bob has $100");
    // Four of the eight fit: still nothing happens.
    assert!(server.run("survival/main", "clear Bob bread 4"));
    bob.click(bread);
    assert_eq!(bob.state().count("bread"), 64);
}

#[test]
fn money_moves_between_players_wherever_they_are() {
    let (server, _folder) = example(|_| ());
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    to_survival(&server, &alice);
    alice.command("pay Bob 30");
    alice.expect("You sent $30 to Bob. You have $70 left");
    bob.command("bal");
    bob.expect("Bob has $130");
    for (line, answer) in [
        ("pay Bob 71", "$70 is not enough"),
        ("pay Alice 1", "the same person"),
        ("pay Bob 0", "Expected a number from 1"),
        ("pay Bob -5", "Expected a number from 1"),
        ("pay Nobody 5", "Nobody named Nobody has joined yet"),
        ("balance Bob", "only see your own"),
        ("eco give Alice 5", "command.unknown.command"),
    ] {
        alice.command(line);
        alice.expect(answer);
    }
    server.console("rank grant Alice admin");
    alice.command("eco set Bob 5");
    alice.command("balance Bob");
    alice.expect("Bob has $5");
    alice.command("eco take Bob 6");
    alice.expect("$5 is not enough");
}

#[test]
fn staff_builds_at_the_spawn_and_nobody_else_touches_it() {
    let (server, _folder) = example(|_| ());
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    to_survival(&server, &alice);
    to_survival(&server, &bob);
    server.console("rank create builder");
    server.console("perm rank allow builder spawn_protection.bypass");
    server.console("rank grant Bob builder --service survival");
    assert!(server.run("survival/main", "gamemode creative @a"));

    let place = |p: &Player, item: &str| {
        let at = under(p);
        assert!(server.run("survival/main", &format!("item replace entity {} weapon.mainhand with {item}", p.name)));
        p.use_block(at.offset(1, 0, 0));
        server.block("survival/main", at.offset(1, 1, 0))
    };
    alice.messages();
    assert!(place(&alice, "stone").is_air());
    alice.expect("The spawn is protected");
    assert!(place(&alice, "lava_bucket").is_air(), "buckets do not go around it");
    assert!(place(&bob, "stone").is("stone"));

    // A chest of somebody else.
    let at = under(&alice).offset(-1, 1, 0);
    assert!(server.run("survival/main", &format!("setblock {at} chest")));
    assert!(server.run("survival/main", "tp Bob Alice"));
    server.tick(2);
    alice.use_block(at);
    assert!(alice.state().menu.is_none());
    bob.use_block(at);
    assert!(bob.state().menu.is_some());
    bob.close_menu();

    // Things that stand around, and explosions.
    assert!(server.run("survival/main", &format!("summon armor_stand {at}")));
    let stand = server.entities("survival/main").into_iter().find(|e| e.is("armor_stand")).unwrap();
    alice.attack(&stand);
    alice.attack(&stand);
    assert!(server.entities("survival/main").iter().any(|e| e.is("armor_stand")));
    let ground = under(&alice);
    assert!(server.run("survival/main", "gamerule tntExplodes true"));
    assert!(server.run("survival/main", &format!("summon tnt {ground} {{fuse:1}}")));
    server.tick(5);
    assert!(server.block("survival/main", ground).is("grass_block"));

    // Beyond it, everything is as usual.
    let far = BlockPos::new(40, -61, 40);
    assert!(server.run("survival/main", "tp Alice 40.5 -60 40.5"));
    server.tick(5);
    alice.break_block(far);
    assert!(server.block("survival/main", far).is_air());
    assert!(server.run("survival/main", &format!("summon tnt {} {{fuse:1}}", far.offset(3, 1, 0))));
    server.tick(5);
    assert!(server.block("survival/main", far.offset(3, 0, 0)).is_air());
}

#[test]
fn the_compass_goes_through_the_same_door_as_the_command() {
    let (server, _folder) = example(|root| {
        let path = root.join("services/survival/instances/main/instance.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("max_players = 100", "max_players = 1\nwhitelist = true")).unwrap();
    });
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    let tries = |p: &Player, why: &str| {
        p.messages();
        p.command("instance survival");
        server.settle();
        p.expect(why);
        p.hold(4);
        p.use_item();
        p.click(4);
        server.settle();
        p.expect(&format!("Survival: {why}"));
        assert_eq!(p.instance(), "lobby/main");
    };
    tries(&alice, "You are not whitelisted");
    server.console("perm user allow Alice atomicmc.whitelist.bypass --service survival");
    server.console("perm user allow Bob atomicmc.whitelist.bypass --service survival");
    alice.command("instance survival");
    server.settle();
    assert_eq!(alice.instance(), "survival/main");
    tries(&bob, "Server is full");
    assert!(server.run("survival/main", "say hello"));
}

#[test]
fn a_late_scoreboard_keeps_nobody_waiting() {
    let measure = |delay: u32| {
        let (server, _folder) = example(|root| {
            let path = root.join("network.toml");
            let text = std::fs::read_to_string(&path).unwrap();
            let mark = "[plugin.scoreboard.config.layouts.lobby]";
            std::fs::write(&path, text.replace(mark, &format!("[plugin.scoreboard.config]\ndelay_ms = {delay}\n\n{mark}"))).unwrap();
        });
        let (alice, bob) = (server.join("Alice"), server.join("Bob"));
        to_survival(&server, &alice);
        server.tick(25);
        server.settle();
        let before = (alice.state().sidebar, bob.state().sidebar);
        assert!(before.0.is_some() && before.1.is_some());
        server.trace();
        // The next refresh begins and is late.
        bob.command("pay Alice 1");
        let begun = std::time::Instant::now();
        let mut ticks = Vec::new();
        while begun.elapsed().as_millis() < 1200 {
            let one = std::time::Instant::now();
            server.tick(1);
            ticks.push(one.elapsed().as_micros() as u64);
            if delay > 0 && begun.elapsed().as_millis() < 300 {
                assert_eq!((alice.state().sidebar, bob.state().sidebar), before, "the last sidebar stays");
            }
        }
        server.settle();
        assert_eq!(alice.state().sidebar.unwrap().lines[0], "Money: $101");
        let trace = server.trace();
        let game: Vec<_> = trace.iter().filter(|t| t.plugin == "scoreboard").collect();
        assert!(game.iter().any(|t| t.instance == "lobby/main") && game.iter().any(|t| t.instance == "survival/main"));
        let slowest = game.iter().map(|t| t.us).max().unwrap();
        ticks.sort_unstable();
        let (lobby, survival) = (server.stats("lobby/main").mspt, server.stats("survival/main").mspt);
        println!(
            "delay {delay} ms: {} ticks, median {} µs, slowest {} µs; lobby {lobby} ms, survival {survival} ms per tick; \
             the scoreboard took at most {slowest} µs of the game",
            ticks.len(),
            ticks[ticks.len() / 2],
            ticks[ticks.len() - 1],
        );
        (ticks[ticks.len() / 2], slowest)
    };
    let (usual, _) = measure(0);
    let (late, slowest) = measure(600);
    assert!(slowest < 25_000, "the game waited {slowest} µs for the scoreboard");
    assert!(late < usual * 3 + 3000, "a tick took {late} µs instead of {usual}");
}
