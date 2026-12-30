//! Ranks and permissions as players meet them.

use atomic_test::{Player, Server, TestServer};

const MODE: &str = "minecraft.command.gamemode";

fn network() -> TestServer {
    TestServer::new()
        .instance("lobby/main")
        .instance("survival/main")
        .write("services/secret/service.toml", "routing = \"fixed\"\ninstance = \"main\"\nprivate = true\n")
        .write("services/secret/instances/main/instance.toml", "[gameplay]\nlevel_type = \"flat\"\ndifficulty = \"peaceful\"\n")
}

#[track_caller]
fn answers(p: &Player, line: &str, expected: &str) {
    p.messages();
    p.command(line);
    let said: Vec<String> = p.messages().into_iter().map(|m| m.text).collect();
    assert!(said.iter().any(|l| l.contains(expected)), "{line}: {said:#?} instead of {expected:?}");
}

fn go(server: &Server, p: &Player, line: &str, to: &str) {
    p.command(line);
    server.settle();
    assert_eq!(p.instance(), to);
}

fn has(p: &Player, command: &str) -> bool {
    p.state().commands.iter().any(|c| c == command)
}

#[test]
fn everybody_can_switch_and_nobody_can_do_more() {
    let server = network().start();
    let alice = server.join("Alice");
    for command in ["instance", "server", "msg", "list", "help"] {
        assert!(has(&alice, command), "{command}");
    }
    for command in ["gamemode", "op", "rank", "perm", "plugins", "give"] {
        assert!(!has(&alice, command), "{command}");
        // The client says it all the same.
        answers(&alice, &format!("{command} Alice"), "command.unknown.command");
    }
    go(&server, &alice, "instance survival", "survival/main");
    go(&server, &alice, "server lobby/main", "lobby/main");
    answers(&alice, "instance", "Current Instance: lobby/main");
    assert_eq!(alice.suggest("/server "), ["lobby", "lobby/main", "survival", "survival/main"]);

    // A private destination looks like none.
    answers(&alice, "instance secret", "Unknown Instance or Service: secret");
    server.console("perm user allow Alice atomicmc.join.secret.main --instance secret/main");
    assert!(alice.suggest("/instance se").contains(&"secret/main".into()));
    go(&server, &alice, "instance secret", "secret/main");
    // Somebody may lose the right to switch at all.
    server.console("perm user deny Alice atomicmc.instance.use --service secret");
    assert!(!has(&alice, "instance"));
    answers(&alice, "instance lobby", "command.unknown.command");
}

#[test]
fn admins_come_and_go_while_they_play() {
    let server = network().start();
    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    assert_eq!(server.console("op Alice"), ["Alice has the rank admin for the Network now"]);
    assert!(has(&alice, "gamemode") && has(&alice, "rank") && has(&alice, "plugins"));
    answers(&alice, "gamemode creative", "commands.gamemode.success.self");
    go(&server, &alice, "instance survival", "survival/main");
    assert!(has(&alice, "gamemode"), "in every Instance");
    answers(&alice, "op Bob", "commands.op.success(Bob)");
    server.tick(1);
    assert!(has(&bob, "gamemode"));
    answers(&alice, "deop Bob", "commands.deop.success(Bob)");
    // It counts at once, even before the client hears of it.
    answers(&bob, "gamemode creative", "command.unknown.command");
    server.tick(1);
    assert!(!has(&bob, "gamemode"));
    answers(&bob, "gamemode creative", "command.unknown.command");
    answers(&alice, "deop Bob", "commands.deop.failed");
    assert_eq!(server.console("deop Alice"), ["Alice no longer has the rank admin for the Network"]);
    assert!(!has(&alice, "gamemode"));
    go(&server, &alice, "instance lobby", "lobby/main");
    assert!(!has(&alice, "gamemode"));
    answers(&alice, "gamemode survival", "command.unknown.command");
}

#[test]
fn an_operator_of_one_instance_cannot_make_admins() {
    let server = network().start();
    let alice = server.join("Alice");
    server.console("rank create operator");
    server.console("perm rank allow operator minecraft.*");
    server.console("rank grant Alice operator --instance lobby/main");
    assert!(has(&alice, "op"));
    answers(&alice, "op Alice", "You need atomicmc.permissions.manage for the whole Network");
    answers(&alice, "rank grant Alice admin", "command.unknown.command");
    go(&server, &alice, "instance survival", "survival/main");
    assert!(!has(&alice, "op") && !has(&alice, "give"));
}

#[test]
fn the_example_of_the_plan() {
    let server = network().start();
    let (alice, root) = (server.join("Alice"), server.join("Root"));
    server.console("op Root");
    for line in [
        "rank create member",
        "rank create moderator",
        "rank parent add moderator member",
        "rank prefix set moderator \"&2[Mod] \"",
        "perm rank allow moderator minecraft.command.gamemode",
        "rank grant Alice moderator --service survival",
    ] {
        root.command(line);
    }
    answers(&root, "rank parent add member moderator", "member would inherit from itself: member → moderator → member");
    assert!(!has(&alice, "gamemode"));
    assert_eq!(alice.state().shown_name, "Alice");
    go(&server, &alice, "instance survival", "survival/main");
    // The rules of the destination count from the first moment.
    assert!(has(&alice, "gamemode") && !has(&alice, "give"));
    assert_eq!(alice.state().shown_name, "[Mod] Alice");
    alice.messages();
    alice.chat("hi");
    alice.expect("[Mod] Alice: hi");
    answers(&alice, "gamemode creative", "commands.gamemode.success.self");

    root.command(&format!("perm user deny Alice {MODE} --instance survival/main"));
    server.tick(1);
    assert!(!has(&alice, "gamemode"));
    answers(&alice, "gamemode survival", "command.unknown.command");
    answers(&root, &format!("perm why Alice {MODE} --instance survival/main"), "Alice is denied");
    root.messages();
    root.command(&format!("perm why Alice {MODE} --instance survival/main"));
    let why: Vec<String> = root.messages().into_iter().map(|m| m.text).collect();
    assert_eq!(
        why,
        [
            format!("perm › why › Alice is denied {MODE} in survival/main"),
            format!("  Decided by: deny {MODE}, set on Alice for Instance survival/main"),
            "  It takes precedence over:".into(),
            format!("  - allow {MODE}, from the rank moderator for Service survival, granted for Service survival"),
        ]
    );
    assert!(server.console("perm history").iter().any(|l| l.contains("Root: rank create member")));

    // A restriction of the Network beats what is allowed locally.
    root.command(&format!("perm user allow Alice {MODE} --instance survival/main"));
    server.tick(1);
    assert!(has(&alice, "gamemode"));
    root.command(&format!("perm restrict add {MODE} admin"));
    server.tick(1);
    assert!(!has(&alice, "gamemode") && has(&root, "gamemode"));
    answers(&root, &format!("perm why Alice {MODE} --instance survival/main"), "the Network restricts minecraft.command.gamemode");
    root.command(&format!("perm restrict remove {MODE}"));
    server.tick(1);
    assert!(has(&alice, "gamemode"));
}

#[test]
fn a_grant_runs_out_while_somebody_plays() {
    let server = network().start();
    let alice = server.join("Alice");
    server.console("rank create vip");
    server.console("perm rank allow vip minecraft.command.time");
    server.console("rank grant Alice vip --for 2s");
    assert!(has(&alice, "time"));
    std::thread::sleep(std::time::Duration::from_millis(2100));
    server.tick(1);
    assert!(!has(&alice, "time"));
}

#[test]
fn ranks_sleep_with_nobody_and_survive_a_restart() {
    let server = network().start();
    server.console("rank create vip");
    server.console("perm rank allow vip minecraft.command.time --service survival");
    server.console("rank grant Alice vip");
    let alice = server.join("Alice");
    assert!(!has(&alice, "time"));
    go(&server, &alice, "instance survival", "survival/main");
    assert!(has(&alice, "time"));
    alice.leave();
    // Everything falls asleep.
    server.tick(60);
    let alice = server.join("Alice");
    go(&server, &alice, "instance survival", "survival/main");
    assert!(has(&alice, "time"));
    server.restart();
    let alice = server.join("Alice");
    go(&server, &alice, "instance survival", "survival/main");
    assert!(has(&alice, "time"));
}

#[test]
fn moderators_hand_out_what_was_delegated_to_them() {
    let server = network().start();
    let (mia, bob) = (server.join("Mia"), server.join("Bob"));
    for line in [
        "rank create helper",
        "perm rank allow helper minecraft.command.kick",
        "rank create builder",
        "perm rank allow builder minecraft.command.fill",
        "perm delegate add user Mia minecraft.command.kick --service survival",
    ] {
        server.console(line);
    }
    assert!(has(&mia, "rank") && !has(&bob, "rank"));
    answers(&mia, "rank grant Bob helper --service survival", "Bob has the rank helper for Service survival now");
    answers(&mia, "rank grant Bob helper", "You may not hand out permissions for the Network");
    answers(&mia, "rank grant Bob builder --service survival", "You may not hand out minecraft.command.fill");
    answers(&mia, "rank grant Mia admin --service survival", "You may not hand out *");
    answers(&mia, "rank create friends", "You need atomicmc.permissions.manage");
    go(&server, &bob, "instance survival", "survival/main");
    assert!(has(&bob, "kick"));
    assert!(mia.suggest("/rank grant Bo").contains(&"Bob".into()));
    assert_eq!(mia.suggest("/rank grant Bob he"), ["helper"]);
    assert_eq!(mia.suggest("/rank grant Bob helper --ser"), ["--service"]);
}
