//! `whitelist` in the console and in the game.

use atomic_test::{Server, TestServer};
use std::fs;
use std::path::{Path, PathBuf};

const AT: &str = "--instance survival/main";

fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(folder).ok()?.flatten().find_map(|e| {
        let path = e.path();
        if path.is_dir() { find(&path, name) } else { path.ends_with(name).then_some(path) }
    })
}

/// The only list there is, which is that of `survival/main` in these tests.
fn file(root: &Path) -> PathBuf {
    find(root, "whitelist.json").expect("a whitelist.json")
}

fn network(name: &str) -> (Server, PathBuf) {
    let root = std::env::temp_dir().join(format!("atomic-whitelist-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let play = "[gameplay]\nlevel_type = \"flat\"\nview_distance = 2\n";
    let mut server = TestServer::new()
        .root(&root)
        .write("network.toml", "bind = \"127.0.0.1:0\"\nmetrics_bind = \"127.0.0.1:0\"\nentry_service = \"lobby\"\n");
    for service in ["lobby", "survival"] {
        server = server
            .write(&format!("services/{service}/service.toml"), "routing = \"fixed\"\ninstance = \"main\"\n")
            .write(&format!("services/{service}/instances/main/instance.toml"), play);
    }
    (server.start(), root)
}

fn says(server: &Server, line: &str, answer: &str) {
    assert_eq!(server.console(line), [answer], "{line}");
}

#[test]
fn the_console_changes_the_list_of_one_instance() {
    let (server, root) = network("console");
    let config = root.join("services/survival/instances/main/instance.toml");

    // Nobody has been there yet, and nobody has to say which one it is by guessing.
    let said = server.console("whitelist on").join("\n");
    assert!(said.contains("Say which Instance") && said.contains("lobby/main, survival/main"), "{said}");
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are no whitelisted players");
    says(&server, &format!("whitelist on {AT}"), "survival/main: Whitelist is now turned on");
    says(&server, &format!("whitelist on {AT}"), "survival/main: Whitelist is already turned on");
    assert!(fs::read_to_string(&config).unwrap().contains("whitelist = true"), "it is saved at once");
    says(&server, &format!("/whitelist add Alice {AT}"), "survival/main: Added Alice to the whitelist");
    says(&server, &format!("whitelist add alice {AT}"), "survival/main: Player is already whitelisted");
    assert!(fs::read_to_string(file(&root)).unwrap().contains("Alice"), "it is saved at once");

    let (alice, bob) = (server.join("Alice"), server.join("Bob"));
    bob.command("instance survival");
    server.settle();
    bob.expect("not whitelisted");
    alice.command("instance survival");
    server.settle();
    assert_eq!((alice.instance().as_str(), bob.instance().as_str()), ("survival/main", "lobby/main"));

    // Somebody is there now.
    says(&server, &format!("whitelist add Bob {AT}"), "survival/main: Added Bob to the whitelist");
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 2 whitelisted player(s): Alice, Bob");
    says(&server, "whitelist list --instance lobby/main", "lobby/main: There are no whitelisted players");
    bob.command("instance survival");
    server.settle();
    assert_eq!(bob.instance(), "survival/main");
    says(&server, &format!("whitelist remove ALICE {AT}"), "survival/main: Removed ALICE from the whitelist");
    says(&server, &format!("whitelist remove Alice {AT}"), "survival/main: Player is not whitelisted");

    server.restart();
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 1 whitelisted player(s): Bob");
    says(&server, &format!("whitelist off {AT}"), "survival/main: Whitelist is now turned off");
    assert!(server.console(&format!("whitelist add {AT}"))[0].contains("Usage"));
    says(&server, "whitelist list --instance survival/nope", "There is no Instance survival/nope");
    drop(server);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn reload_reads_the_file() {
    let (server, root) = network("reload");
    server.console(&format!("whitelist add Alice {AT}"));
    let bob = server.join("Bob");
    server.console("op Bob");
    bob.command("instance survival");
    server.settle();
    let file = file(&root);

    // As another server writes it. Another command that saves something leaves the edit alone.
    fs::write(&file, r#"[{"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","name":"Carol"}]"#).unwrap();
    assert!(server.run("survival/main", "difficulty hard"));
    server.tick(2);
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 1 whitelisted player(s): Alice");
    says(&server, &format!("whitelist reload {AT}"), "survival/main: Reloaded the whitelist");
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 1 whitelisted player(s): Carol");

    // In the game, too.
    fs::write(&file, r#"[{"name":"Dave"}]"#).unwrap();
    bob.command("whitelist reload");
    server.settle();
    bob.expect("commands.whitelist.reloaded");
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 1 whitelisted player(s): Dave");

    // A mistake locks nobody out.
    fs::write(&file, "[{").unwrap();
    bob.command("whitelist reload");
    server.settle();
    bob.expect("stays as it is");
    let said = server.console(&format!("whitelist reload {AT}")).join("\n");
    assert!(said.contains("stays as it is"), "{said}");
    says(&server, &format!("whitelist list {AT}"), "survival/main: There are 1 whitelisted player(s): Dave");
    drop(bob);
    drop(server);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_single_instance_needs_no_address() {
    let root = std::env::temp_dir().join(format!("atomic-whitelist-single-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let config = "bind = \"127.0.0.1:0\"\nmetrics_bind = \"127.0.0.1:0\"\n[gameplay]\nlevel_type = \"flat\"\n";
    let server = TestServer::new().root(&root).write("server.toml", config).start();
    says(&server, "whitelist add Alice", "Added Alice to the whitelist");
    says(&server, "whitelist list", "There are 1 whitelisted player(s): Alice");
    drop(server);
    let _ = fs::remove_dir_all(root);
}
