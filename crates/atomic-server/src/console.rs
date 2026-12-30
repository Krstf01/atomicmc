//! The console of the server on stdin.

use atomic_core::layout::Layout;
use atomic_core::permissions::Place;
use atomic_core::plugins::Change;
use atomic_core::Hypervisor;
use std::sync::Arc;

pub struct Said {
    pub lines: Vec<String>,
    /// The server is done.
    pub stop: bool,
}

const NO_PLUGINS: &str = "Plugins need server.toml or network.toml";

const HELP: [&str; 14] = [
    "op <player>, deop <player> – make somebody an admin of the whole Network, or not any more",
    "rank ... – ranks: list, info, create, delete, grant, revoke, parent, prefix, suffix, weight",
    "perm ... – permissions: rank, user, why, restrict, delegate, history",
    "plugins – plugins and where they are installed",
    "plugins load <plugin>, plugins unload <plugin> – start or stop a single plugin while the others go on",
    "plugins reload [plugin] – load a plugin and its configuration anew, or all of them",
    "network reload – read all configuration files again: settings, Services, Instances and plugins",
    "network reload --preview – only say what that would change",
    "world ... – Worlds: list, info, create, schematic, import, clone, tp, set, gamerule, reset, delete. In a Network, end with --instance survival/main",
    "whitelist ... – who may join an Instance: on, off, list, add <player>, remove <player>, reload. In a Network, end with --instance survival/main",
    "list – who is online, and where",
    "save-all – save everything now, and write region files for other programs",
    "stop – save everything and stop",
    "help – this list. `rank` or `perm` alone show how they go on",
];

/// Change one plugin, or load all of them anew.
fn change_plugins(hv: &Hypervisor, name: Option<&str>, change: Change) -> Vec<String> {
    let Some(layout) = &hv.layout else { return vec![NO_PLUGINS.into()] };
    let done = match name {
        Some(name) => layout.change_plugin(name, change),
        None => layout.reload_plugins(),
    };
    vec![done.unwrap_or_else(|e| format!("Nothing changed. {e}"))]
}

fn plugins(hv: &Hypervisor) -> Vec<String> {
    let Some(layout) = &hv.layout else { return vec![NO_PLUGINS.into()] };
    let set = layout.plugins.set();
    if set.plugins.is_empty() {
        return vec!["No plugins are configured".into()];
    }
    let one = |p: &std::sync::Arc<atomic_core::plugins::Plugin>| {
        let c = &p.config;
        let place = match (&c.instance, &c.service) {
            (Some(id), _) => format!("Instance {}", layout.address(id).unwrap_or_default()),
            (None, Some(service)) => format!("Service {service}"),
            _ => "the Network".into(),
        };
        format!("{} for {place}, from {}", c.name, c.file.display())
    };
    set.plugins.iter().map(one).collect()
}

fn network(hv: &Hypervisor, preview: bool) -> Vec<String> {
    match &hv.layout {
        Some(layout) => layout.reload(preview),
        None => vec!["This needs server.toml or network.toml".into()],
    }
}

/// `... --instance survival/main`: the line before that, and the Instance. A server with one Instance need not name it.
fn placed<'a>(layout: &Layout, line: &'a str) -> Result<(&'a str, Arc<Place>), String> {
    let (line, address) = match line.split_once(" --instance ") {
        Some((line, address)) => (line, Some(address.trim())),
        None => (line, None),
    };
    let mut places: Vec<_> = layout.permissions.places().collect();
    let at = match address {
        Some(address) => places.iter().position(|p| p.address() == address),
        None if places.len() == 1 => Some(0),
        None => {
            let all: Vec<String> = places.iter().map(|p| p.address()).collect();
            return Err(format!("Say which Instance, such as `{line} --instance {}`. There are {}", all[0], all.join(", ")));
        }
    };
    at.map(|at| (line, places.swap_remove(at))).ok_or_else(|| format!("There is no Instance {}", address.unwrap_or_default()))
}

fn worlds(hv: &Hypervisor, line: &str) -> Vec<String> {
    let Some(layout) = &hv.layout else { return vec!["This needs server.toml or network.toml".into()] };
    let (line, place) = match placed(layout, line) {
        Ok(found) => found,
        Err(why) => return vec![why],
    };
    // It may have to wake up for this, and falls asleep again by itself.
    let Some((tenant, _awake)) = hv.wake_for_join(&place.id) else { return vec![format!("{} cannot be opened", place.address())] };
    tenant.console_world(line, std::sync::Arc::new(|said: &str| crate::log::answer(said)))
}

/// Answers start with the Instance where there are several.
fn whitelist(hv: &Hypervisor, line: &str) -> Vec<String> {
    let Some(layout) = &hv.layout else { return vec!["This needs server.toml or network.toml".into()] };
    let (line, place) = match placed(layout, line) {
        Ok(found) => found,
        Err(why) => return vec![why],
    };
    let args: Vec<&str> = line.split_whitespace().skip(1).collect();
    let said = hv.console_whitelist(&place.id, &args);
    if layout.permissions.places().count() == 1 {
        return said;
    }
    said.iter().map(|line| format!("{}: {line}", place.address())).collect()
}

fn list(hv: &Hypervisor) -> Vec<String> {
    let mut lines: Vec<String> = hv
        .active_tenants
        .iter()
        .map(|t| {
            let g = t.inner.lock();
            let names: Vec<&str> = g.players.values().map(|p| p.username.as_str()).collect();
            let place = hv.layout.as_ref().and_then(|l| l.address(&t.host)).unwrap_or_else(|| t.host.clone());
            format!("{place}: {} of {} online: {}", names.len(), g.meta.max_players, names.join(", "))
        })
        .collect();
    lines.sort();
    if lines.is_empty() {
        lines.push("Nobody is online".into());
    }
    lines
}

pub fn run(hv: &Hypervisor, line: &str) -> Said {
    let line = line.trim_start_matches('/');
    let mut stop = false;
    if let Some(answer) = hv.layout.as_ref().and_then(|l| atomic_core::commands::run::console(&l.permissions, line)) {
        return Said { lines: answer.unwrap_or_else(|why| vec![why]), stop };
    }
    if atomic_core::worlds::commands::is_one(line) {
        return Said { lines: worlds(hv, line), stop };
    }
    let lines = match line.split_whitespace().collect::<Vec<_>>()[..] {
        [] => Vec::new(),
        ["help"] => HELP.map(String::from).to_vec(),
        ["plugins"] => plugins(hv),
        ["plugins", "reload"] => change_plugins(hv, None, Change::Reload),
        ["plugins", "load", name] => change_plugins(hv, Some(name), Change::Load),
        ["plugins", "unload", name] => change_plugins(hv, Some(name), Change::Unload),
        ["plugins", "reload", name] => change_plugins(hv, Some(name), Change::Reload),
        ["plugins", ..] => vec!["Usage: plugins [load <plugin>|unload <plugin>|reload [plugin]]".into()],
        ["network", "reload"] => network(hv, false),
        ["network", "reload", "--preview"] => network(hv, true),
        ["network", ..] => vec!["Usage: network reload [--preview]".into()],
        ["whitelist", ..] => whitelist(hv, line),
        ["list"] => list(hv),
        ["save-all", ..] => {
            crate::log::answer("Saving the game (this may take a moment!)");
            vec![format!("Saved the game ({} region files)", hv.save_all_vanilla())]
        }
        ["stop"] => {
            crate::log::answer("Stopping the server");
            // The region files of `save-all` are for other programs, and can take minutes in a large world.
            hv.stop();
            stop = true;
            vec!["Saved the game".into()]
        }
        _ => vec![format!("Unknown console command: {line}. Try help")],
    };
    Said { lines, stop }
}
