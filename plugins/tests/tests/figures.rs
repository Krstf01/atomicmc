//! NPCs and holograms of plugins, on the real server.

use atomic_test::{Click, FigureKind, Player, Plugin, Server, TestServer};
use serde_json::json;

fn probe() -> Plugin {
    Plugin::build(concat!(env!("CARGO_MANIFEST_DIR"), "/probe"))
}

fn network() -> TestServer {
    TestServer::new().instance("lobby/main").instance("survival/main")
}

#[track_caller]
fn said(p: &Player, line: &str) -> Vec<String> {
    p.messages();
    p.command(line);
    p.messages().into_iter().map(|m| m.text).collect()
}

#[track_caller]
fn answers(p: &Player, line: &str, expected: &str) {
    let said = said(p, line);
    assert!(said.iter().any(|l| l.contains(expected)), "{line}: {said:#?} instead of {expected:?}");
}

/// Run a command of the probe that has to work, and let the clients see what came of it.
#[track_caller]
fn does(server: &Server, p: &Player, line: &str) {
    answers(p, line, "ok");
    server.tick(6);
}

fn lines(p: &Player) -> Vec<Vec<String>> {
    p.figures().into_iter().map(|f| f.lines).collect()
}

/// Clients send one click in several packets, so the server takes what comes at once for one.
fn pause() {
    std::thread::sleep(std::time::Duration::from_millis(130));
}

#[test]
fn what_a_plugin_shows_can_change_without_a_flicker() {
    let server = network().plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    alice.command("probe figures");
    server.tick(6);
    assert_eq!(lines(&alice), [vec!["Moo 0"], vec!["Board", "none of Alice"]]);
    assert_eq!(lines(&bob)[1], ["Board", "none of Bob"]);
    assert_eq!((alice.figure("Moo").kind, alice.figure("Board").kind), (FigureKind::Npc, FigureKind::Hologram));
    assert!(alice.figure("Board").name.is_none());

    // Values, for everybody and for one of them. They are there in the next tick.
    answers(&alice, "probe coins", "ok");
    server.tick(1);
    assert_eq!((lines(&alice)[1][1].as_str(), lines(&bob)[1][1].as_str()), ("some of Alice", "some of Bob"));
    does(&server, &alice, "probe coins 5");
    assert_eq!((lines(&alice)[1][1].as_str(), lines(&bob)[1][1].as_str()), ("5 of Alice", "some of Bob"));

    // Other words, and places near and far.
    let before = alice.figure("Board");
    does(&server, &alice, "probe change New & <old>");
    assert_eq!(lines(&alice)[1], ["New & <old>", "5 of Alice"]);
    for dx in ["2.3", "2.55", "20", "-0.4"] {
        does(&server, &alice, &format!("probe walk {dx}"));
        let x = alice.state().position.x;
        assert!((alice.figure("Moo").position.x - x - dx.parse::<f64>().unwrap()).abs() < 1e-6);
    }
    does(&server, &alice, "probe change Again");
    let after = alice.figure("Again");
    assert_eq!((after.entity, after.spawned, before.spawned), (before.entity, 1, 1));

    // Whoever comes now sees it where it is.
    let carl = server.join("Carl");
    server.tick(6);
    assert_eq!(carl.figure("Again").position, after.position);

    // Another page is where the first one went.
    alice.click_figure(&after, Click::Right);
    server.tick(2);
    assert_eq!(alice.figure("Second").position, after.position);
    pause();
    alice.click_figure(&alice.figure("Second"), Click::Right);
    server.tick(2);

    // Something else has to be made anew. What was set stays.
    does(&server, &alice, "probe become pig");
    assert_eq!((alice.figure("Now").lines, alice.figure("Now").spawned), (vec!["Now 0".to_string()], 2));
    answers(&alice, "probe become nobody", "error Invalid: There is nothing like nobody");
}

#[test]
fn a_figure_has_64_values() {
    let server = network().plugin(probe()).start();
    let alice = server.join("Alice");
    alice.command("probe figures");
    server.tick(6);
    does(&server, &alice, "probe coins 5");
    // There is no room for all of them, and those that are there go on.
    does(&server, &alice, "probe flood");
    does(&server, &alice, "probe coins 7");
    assert_eq!(lines(&alice)[1][1], "7 of Alice");
    answers(&alice, "probe change New", "ok");
    server.tick(1);
    assert_eq!(lines(&alice)[1], ["New", "7 of Alice"]);
}

#[test]
fn lines_stay_together_when_somebody_leaves() {
    let server = network().plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    does(&server, &alice, "probe own");
    assert_eq!(lines(&alice), [["Up", "mine", "Down"]]);
    let before = bob.figure("Up");
    assert_eq!((before.lines.len(), before.lines[2].as_str()), (3, "Down"));
    // The only one with a value of their own goes, and what comes after that is the same for everybody else.
    alice.leave();
    does(&server, &bob, "probe own 2");
    let carl = server.join("Carl");
    server.tick(6);
    does(&server, &bob, "probe own 3");
    let after = bob.figure("Up");
    assert_eq!((&after.lines, after.entity, after.spawned), (&before.lines, before.entity, 1));
    assert_eq!((carl.figure("Up").lines, carl.figure("Up").position), (after.lines, after.position));
}

/// Let an NPC that is shown and one that is saved run a line of the console, and click both.
fn runs(server: &Server, p: &Player, line: &str) {
    does(server, p, &format!("probe runs {line}"));
    for name in ["Shown", "Kept"] {
        pause();
        p.click_figure(&p.figure(name), Click::Right);
        server.tick(2);
    }
    // Takes away the first one.
    server.console("plugins reload");
    server.tick(6);
}

#[test]
fn a_plugin_is_not_the_console() {
    let server = network().plugin(probe()).start();
    let alice = server.join("Alice");
    runs(&server, &alice, "give {NAME} minecraft:emerald 2");
    assert_eq!(alice.state().count("emerald"), 4);
    for line in ["rank grant Alice admin", "perm user allow Alice *", "op Alice", "npc create mine --instance lobby/main"] {
        runs(&server, &alice, line);
    }
    let why = server.console("perm why Alice atomicmc.permissions.manage --instance lobby/main").join(" ");
    assert!(why.contains("denied"), "{why}");
    let all = server.console("npc list --instance lobby/main").join(" ");
    assert!(all.contains("runs") && !all.contains("mine"), "{all}");
}

#[test]
fn a_glide_goes_on_for_who_comes_later() {
    let server = network().plugin(probe()).start();
    let alice = server.join("Alice");
    // It is shown and sent away in the same moment.
    answers(&alice, "probe rise", "error Invalid: It can glide for up to 59 ticks");
    server.tick(2);
    let first = alice.figure("Rises");
    assert_eq!(first.position.y, alice.state().position.y + 2.0);
    assert!((35..=40).contains(&first.glide), "{first:?}");
    server.tick(10);
    let bob = server.join("Bob");
    server.tick(6);
    let later = bob.figure("Rises");
    assert!((5..=30).contains(&later.glide), "{later:?}");
    server.tick(40);
    let carl = server.join("Carl");
    server.tick(6);
    assert_eq!(carl.figure("Rises").position, first.position);
}

#[test]
fn clicks_reach_the_plugin() {
    let server = network().plugin(probe()).start();
    let alice = server.join("Alice");
    alice.command("probe figures");
    server.tick(6);
    alice.messages();
    alice.click_figure(&alice.figure("Moo"), Click::ShiftRight);
    alice.expect("cow ShiftRight 1");
    server.tick(1);
    assert_eq!(lines(&alice)[0], ["Moo 1"]);
    // It rests for half a second.
    pause();
    alice.click_figure(&alice.figure("Moo"), Click::Left);
    alice.expect("Wait 1 s");
    // The plugin turns the page, only for who clicked.
    let bob = server.join("Bob");
    server.tick(6);
    alice.click_figure(&alice.figure("Board"), Click::Right);
    alice.expect("board 1");
    assert_eq!((alice.figure("Second").page, bob.figure("Board").page), (2, 1));
    pause();
    alice.click_figure(&alice.figure("Second"), Click::Left);
    alice.expect("board 2");
    assert_eq!(alice.figure("Board").page, 1);
}

#[test]
fn some_see_it_and_some_do_not() {
    let server = network().plugin(probe()).start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    alice.command("probe figures");
    server.tick(6);
    does(&server, &alice, "probe unsee Bob");
    assert_eq!((lines(&alice).len(), lines(&bob).len()), (2, 1));
    // For one player, and gone with them.
    let said = said(&bob, "probe private");
    assert!(said[0].contains("Invalid") && said[0].contains("{NOPE}") && said[1].contains("nobody"), "{said:?}");
    server.tick(6);
    assert_eq!((lines(&alice).len(), lines(&bob)[1][0].as_str()), (2, "Only Bob"));
    bob.leave();
    let bob = server.join("Bob");
    server.tick(6);
    // Who comes back is somebody like everybody else.
    assert_eq!(lines(&bob).len(), 2);

    answers(&alice, "probe unsee Nobody", "error Failed: nobody");
    does(&server, &alice, "probe over 10");
    assert_eq!(lines(&alice).len(), 1);
    server.tick(6);
    assert!(lines(&alice).is_empty());
    answers(&alice, "probe change x", "error Gone: It is not there any more");
}

#[test]
fn figures_go_with_their_plugin_and_their_world() {
    let server = network().plugin(probe().config(json!({ "greeter": 2.0 }))).start();
    let alice = server.join("Alice");
    server.tick(6);
    assert_eq!(lines(&alice), [["Greeter"]]);
    alice.click_figure(&alice.figure("Greeter"), Click::Left);
    alice.expect("greeted Left");
    alice.command("probe figures");
    server.tick(6);
    assert_eq!(lines(&alice).len(), 3);
    // It crashes and starts again.
    alice.command("probe crash");
    server.tick(6);
    assert_eq!(lines(&alice), [["Greeter"]]);
    server.console("plugins reload");
    server.tick(6);
    assert_eq!(lines(&alice), [["Greeter"]]);

    // A World that is made again keeps them, one that is deleted takes them along.
    alice.command("probe figures");
    alice.command("probe make arena empty");
    server.settle();
    answers(&alice, "probe away arena", "ok");
    server.tick(6);
    assert_eq!(lines(&alice).len(), 2);
    answers(&alice, "probe reset arena", "ok");
    alice.messages();
    alice.command("world tp arena");
    server.console("rank grant Alice admin");
    alice.command("world tp arena");
    server.tick(10);
    assert_eq!(lines(&alice).len(), 2, "{:?}", alice.state().position);
    answers(&alice, "probe unmake arena", "ok");
    server.tick(6);
    answers(&alice, "probe change x", "error Gone");

    // A mistake in the setup is named at the start.
    let why = network().plugin(probe().config(json!({ "greeter": 99.0 }))).try_start().err().unwrap();
    assert!(why.contains("scale is a number from 0.0625 to 16, not 99"), "{why}");
}

#[test]
fn saved_ones_are_those_of_the_world() {
    let server = network().plugin(probe()).start();
    server.console("npc create guide --instance lobby/main");
    let alice = server.join("Alice");
    let first = said(&alice, "probe save shop");
    assert_eq!(first, ["ok ()", "ok ()"]);
    // The file follows in a moment, and what it had before does not come back.
    let again = server.console("network reload").join(" ");
    assert!(again.contains("Nothing has changed"), "{again}");
    server.tick(6);
    assert_eq!(alice.figure("shop").lines, ["Saved"]);
    answers(&alice, "probe saved", "shop Some(\"probe\") villager Some(\"&6Saved\")");

    // Its own actions, and the events. Those of a plugin can stop them.
    let click = |name: &str, click| {
        alice.messages();
        pause();
        let kind = if name == "Sign" { FigureKind::Hologram } else { FigureKind::Npc };
        let one = alice.figures().into_iter().find(|f| f.kind == kind && (f.name.as_deref() == Some(name) || name == "Sign"));
        alice.click_figure(&one.unwrap(), click);
        server.tick(2);
    };
    click("shop", Click::Right);
    alice.expect("bought");
    click("Sign", Click::Left);
    let log = said(&alice, "probe log").join("\n");
    assert!(log.contains("NpcClick {") && log.contains("name: \"shop\", click: Right"), "{log}");
    assert!(log.contains("HologramClick {") && log.contains("page: 1, click: Left"), "{log}");
    answers(&alice, "probe save closed", "ok");
    server.tick(6);
    click("closed", Click::Right);
    let heard: Vec<String> = alice.messages().into_iter().map(|m| m.text).collect();
    assert!(heard.contains(&"Closed".into()) && !heard.contains(&"bought".into()), "{heard:?}");
    assert!(!said(&alice, "probe log").join("\n").contains("closed"));

    // What belongs to people stays theirs, until they give it away.
    answers(&alice, "probe save guide", "error Forbidden: The NPC guide is not one of this plugin");
    answers(&alice, "probe unsave guide", "`/npc set plugin probe --id guide` gives it to it");
    server.console("npc set plugin probe --id guide --instance lobby/main");
    answers(&alice, "probe unsave guide", "ok");
    answers(&alice, "probe unsave guide", "error Gone: There is no NPC guide");
    answers(&alice, "probe save Not", "error Invalid");

    // They are there after a restart, also without the plugin.
    server.restart();
    let alice = server.join("Alice");
    server.tick(6);
    assert_eq!(alice.figures().len(), 4);
    answers(&alice, "probe saved", "2 holograms");
    answers(&alice, "probe saved nowhere", "There is no World nowhere");
}
