//! `feature_...`: what docs/features.md promises about parts of the game that are switched off.

use atomic_test::{BlockPos, Player, Plugin, Server, TestServer, World};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

fn probe() -> Plugin {
    Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/probe"))
}

/// A folder for the server that stays while it stops and starts.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("atomic-features-{}-{count}", std::process::id())))
    }

    fn edit(&self, from: &str, to: &str) {
        let path = self.0.join("services/lobby/instances/main/instance.toml");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{text}");
        std::fs::write(path, text.replace(from, to)).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LOBBY: &str = "lobby/main";

fn lobby(settings: Value) -> TestServer {
    TestServer::new().instance(LOBBY).gameplay(LOBBY, settings)
}

/// Whether a command worked, and its number.
fn run(server: &Server, line: &str) -> (bool, i64) {
    let said = server.ask(json!({ "do": "run", "instance": LOBBY, "line": line })).unwrap();
    (said["success"].as_bool().unwrap(), said["result"].as_i64().unwrap())
}

#[track_caller]
fn answers(server: &Server, p: &Player, line: &str, expected: &str) {
    p.messages();
    p.command(line);
    server.settle();
    let said: Vec<_> = p.messages().into_iter().map(|m| m.text).collect();
    assert!(said.iter().any(|l| l.contains(expected)), "{line}: {said:#?} instead of {expected:?}");
}

#[test]
fn without_generation_a_new_world_is_empty() {
    let off = json!({ "level_type": "normal", "feature_world_generation": false });
    let server = lobby(off).plugin(probe()).start();
    let alice = server.join("Alice");
    // The platform of an empty World is all there is.
    let at = alice.state().position.block();
    assert!(at.y == 64 && at.x.abs() <= 2 && at.z.abs() <= 2, "{at}");
    let first = |x: i32, y: i32| server.block(LOBBY, BlockPos::new(x, y, 0));
    assert!(first(0, 63).is("stone") && first(9, 63).is_air() && first(900, -64).is_air());

    // Nothing that would need terrain, and everything else.
    let why = "feature_world_generation is off";
    answers(&server, &alice, "probe make land normal", why);
    answers(&server, &alice, "probe make deep nether", why);
    assert!(server.console("op Alice").join("").contains("Alice"));
    answers(&server, &alice, "world create land normal", why);
    answers(&server, &alice, "world create land flat", "land is ready");
    let land = World::named("land").unwrap();
    assert!(server.block_in(LOBBY, land, BlockPos::new(500, -61, 0)).is("grass_block"));
    answers(&server, &alice, "world clone land again", "again is ready");
}

#[test]
fn land_that_was_there_stays_when_generation_ends() {
    let folder = Folder::new();
    let server = lobby(json!({ "level_type": "normal", "seed": 77 })).root(&folder.0).start();
    let alice = server.join("Alice");
    server.tick(40);
    server.wait_until("everything has arrived", || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        server.stats(LOBBY).tick > 200
    });
    let spawn = alice.state().position.block();
    // What is below the feet and at some other places in view, from the bottom to the top.
    let column = |server: &Server, x: i32, z: i32| -> Vec<String> {
        (-64..100).step_by(4).map(|y| server.block(LOBBY, BlockPos::new(x, y, z)).to_string()).collect()
    };
    let places = [(spawn.x, spawn.z), (spawn.x + 30, spawn.z), (spawn.x - 20, spawn.z + 20)];
    let before = places.map(|(x, z)| column(&server, x, z));
    assert!(server.run(LOBBY, &format!("setblock {} 200 {} gold_block", spawn.x, spawn.z)));
    alice.leave();
    server.settle();
    folder.edit("[gameplay]", "[gameplay]\nfeature_world_generation = false");
    for _ in 0..2 {
        server.restart();
        let alice = server.join("Alice");
        assert_eq!(alice.state().position.block(), spawn);
        assert!(places.map(|(x, z)| column(&server, x, z)) == before);
        assert!(server.block(LOBBY, BlockPos::new(spawn.x, 200, spawn.z)).is("gold_block"));
        let far = |y: i32| server.block(LOBBY, BlockPos::new(spawn.x + 5000, y, spawn.z));
        assert!(far(-64).is("bedrock") && far(-61).is("grass_block") && far(-60).is_air());
        alice.leave();
        server.settle();
    }
}

#[test]
fn without_combat_nobody_is_hurt() {
    let server = lobby(json!({ "feature_combat": false, "difficulty": "normal" })).plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    assert!(server.run(LOBBY, "summon pig 1 -60 1 {NoAI:1b}"));
    server.tick(70);
    alice.command("probe log");
    alice.messages();
    for e in server
        .entities(LOBBY)
        .iter()
        .filter(|e| e.kind.ends_with("pig") || e.player.as_ref().is_some_and(|p| p.name == "Bob"))
    {
        alice.attack(e);
    }
    server.tick(3);
    assert_eq!((alice.state().health, bob.state().health), (20.0, 20.0));
    assert!(run(&server, "execute if entity @e[type=pig,nbt={Health:10.0f}]").0);
    // Not even plugins hear of a blow, because there was none.
    alice.command("probe log");
    assert!(!alice.messages().iter().any(|m| m.text.contains("Attack") || m.text.contains("Damage")));
    for line in ["damage Bob 5", "damage Bob 5 minecraft:lava", "damage @e[type=pig,limit=1] 5"] {
        assert!(!run(&server, line).0, "{line}");
    }
    // An explosion takes blocks and nothing else.
    assert!(server.run(LOBBY, "summon tnt 0 -60 0 {fuse:1}"));
    server.tick(5);
    assert!(server.block(LOBBY, BlockPos::new(0, -61, 0)).is_air());
    assert_eq!((alice.state().health, bob.state().health), (20.0, 20.0));
    assert!(run(&server, "execute if entity @e[type=pig]").0);
    // The way out that is always there.
    assert!(server.run(LOBBY, "kill Bob") && server.run(LOBBY, "kill @e[type=pig]"));
    server.tick(2);
    assert_eq!(bob.state().health, 0.0);
    assert!(!run(&server, "execute if entity @e[type=pig]").0);
}

#[test]
fn without_combat_builders_still_take_things_away() {
    let server = lobby(json!({ "feature_combat": false, "level_type": "flat" })).plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    assert!(server.run(LOBBY, "gamemode creative Alice"));
    assert!(server.run(LOBBY, "fill 0 -60 3 3 -58 3 stone"));
    for line in [
        "summon armor_stand 1 -60 1",
        "summon oak_boat -1 -60 1",
        "summon minecart -1 -60 -1",
        "summon chest_minecart 0 -60 -1",
        "summon item_frame 1 -59 2 {Facing:2b,Item:{id:\"minecraft:diamond\",count:1}}",
        "summon painting 2 -59 2 {facing:2b}",
        "summon pig 1 -60 -1 {NoAI:1b}",
    ] {
        assert!(server.run(LOBBY, line), "{line}");
    }
    server.tick(70);
    let things = || {
        let all = server.entities(LOBBY).into_iter();
        all.filter(|e| e.player.is_none() && !e.is("item")).collect::<Vec<_>>()
    };
    let all = things();
    assert_eq!(all.len(), 7, "{all:?}");
    let hit = |p: &Player, name: &str| {
        assert!(server.run(LOBBY, &format!("tp {name} 0.5 -60 0.5")));
        for _ in 0..3 {
            things().iter().for_each(|e| p.attack(e));
            server.tick(15);
        }
        things().into_iter().map(|e| e.kind).collect::<Vec<_>>()
    };
    assert_eq!(hit(&bob, "Bob").len(), 7, "only in creative");
    assert!(server.run(LOBBY, "summon tnt 1 -60 -4 {fuse:1}"));
    server.tick(5);
    assert_eq!(things().len(), 7, "an explosion is no builder");
    let mut left = hit(&alice, "Alice");
    left.sort();
    // Plugins that protect what is built are still asked.
    assert_eq!(left, ["minecraft:chest_minecart", "minecraft:pig"]);
    assert!(alice.heard("Leave the chest_minecart alone"));
    assert!(run(&server, "execute if entity @e[type=pig,nbt={Health:10.0f}]").0);
}

#[test]
fn combat_comes_back_with_a_reload() {
    let folder = Folder::new();
    let server = lobby(json!({ "feature_combat": false, "difficulty": "normal" })).root(&folder.0).start();
    let bob = server.join("Bob");
    server.tick(70);
    assert!(!run(&server, "damage Bob 5").0);
    folder.edit("feature_combat = false", "feature_combat = true");
    let said = server.console("network reload").join("\n");
    assert!(said.contains("lobby/main: feature_combat off → on"), "{said}");
    server.tick(2);
    assert!(run(&server, "damage Bob 5").0);
    assert_eq!(bob.state().health, 15.0);
}

#[test]
fn without_weather_the_sun_shines() {
    let folder = Folder::new();
    let server = lobby(json!({ "feature_weather": true })).root(&folder.0).start();
    let alice = server.join("Alice");
    server.console("op Alice");
    let rains = || run(&server, "execute if predicate {condition:\"minecraft:weather_check\",raining:true}").0;
    assert!(run(&server, "weather thunder 5000").0);
    server.tick(120);
    assert!(rains());
    folder.edit("feature_weather = true", "feature_weather = false");
    let said = server.console("network reload").join("\n");
    assert!(said.contains("feature_weather on → off"), "{said}");
    server.tick(2);
    assert!(!rains());
    answers(&server, &alice, "weather rain", "feature_weather is off");
    server.tick(200);
    assert!(!rains());
}

#[test]
fn without_a_cycle_the_sun_stands_where_somebody_put_it() {
    let folder = Folder::new();
    let server = lobby(json!({ "feature_time_cycle": false })).root(&folder.0).start();
    let time = |server: &Server| run(server, "time query daytime").1;
    let alice = server.join("Alice");
    assert_eq!(time(&server), 6000);
    server.tick(100);
    assert_eq!(time(&server), 6000);
    assert!(server.run(LOBBY, "time set midnight"));
    server.tick(100);
    assert_eq!(time(&server), 18000);
    // The game itself goes on.
    assert!(run(&server, "time query gametime").1 >= 200);
    alice.leave();
    server.settle();
    server.restart();
    let _alice = server.join("Alice");
    assert_eq!(time(&server), 18000);

    // The sun goes on from there, and stands at noon of that day when it stops again.
    folder.edit("feature_time_cycle = false", "feature_time_cycle = true");
    server.console("network reload");
    server.tick(50);
    assert!((18040..18100).contains(&time(&server)), "{}", time(&server));
    folder.edit("feature_time_cycle = true", "feature_time_cycle = false");
    server.console("network reload");
    server.tick(50);
    assert_eq!(time(&server), 6000);
}

#[test]
fn without_advancements_nothing_is_earned() {
    let folder = Folder::new();
    let server = lobby(json!({ "feature_advancements": false })).root(&folder.0).start();
    let _alice = server.join("Alice");
    let has = |name: &str| run(&server, &format!("execute if entity @a[advancements={{{name}=true}}]")).0;
    let (table, stone) = ("minecraft:recipes/decorations/crafting_table", "minecraft:story/mine_stone");
    assert!(server.run(LOBBY, "give Alice cobblestone 64"));
    server.tick(25);
    assert!(!has(table) && !has(stone));
    assert!(!run(&server, "recipe take Alice *").0, "there are no recipes to take");

    // Somebody else can still hand them out.
    assert!(run(&server, "advancement grant Alice only story/root").0 && has("minecraft:story/root"));
    assert_eq!(run(&server, "recipe give Alice minecraft:furnace"), (true, 1));

    folder.edit("feature_advancements = false", "feature_advancements = true");
    let said = server.console("network reload").join("\n");
    assert!(said.contains("feature_advancements off → on"), "{said}");
    server.tick(25);
    assert!(has(table) && has(stone));
}

#[test]
fn without_ai_mobs_stay_where_they_are() {
    let server = lobby(json!({ "feature_mob_ai": false, "difficulty": "hard" })).start();
    let alice = server.join("Alice");
    for line in [
        "summon pig 2.5 -50 2.5",
        "summon zombie 3.5 -60 0.5 {IsBaby:0b}",
        "summon oak_boat 6.5 -50 6.5",
        "summon armor_stand 8.5 -50 8.5",
    ] {
        assert!(server.run(LOBBY, line), "{line}");
    }
    server.tick(200);
    let at =
        |kind: &str| server.entities(LOBBY).into_iter().find(|e| e.kind.ends_with(kind)).map(|e| e.position).unwrap();
    assert_eq!((at("pig").x, at("pig").y, at("pig").z), (2.5, -50.0, 2.5));
    assert_eq!((at("zombie").x, at("zombie").y, at("zombie").z), (3.5, -60.0, 0.5));
    assert_eq!(alice.state().health, 20.0);
    // What has no mind falls like everything else.
    assert!(at("oak_boat").y < -59.0 && at("armor_stand").y < -59.0, "{:?} {:?}", at("oak_boat"), at("armor_stand"));
    // They can still die.
    let zombie = server.entities(LOBBY).into_iter().find(|e| e.kind.ends_with("zombie")).unwrap();
    assert!(
        server
            .run(LOBBY, "item replace entity Alice weapon.mainhand with netherite_sword[enchantments={sharpness:255}]")
    );
    assert!(server.run(LOBBY, "tp Alice 1.5 -60 0.5"));
    server.tick(20);
    alice.attack(&zombie);
    server.tick(30);
    assert!(!server.entities(LOBBY).iter().any(|e| e.kind.ends_with("zombie")));
}
