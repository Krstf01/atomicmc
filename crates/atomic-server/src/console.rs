//! The console of the server on stdin.

use atomic_core::Hypervisor;

pub struct Said {
    pub lines: Vec<String>,
    /// The server is done.
    pub stop: bool,
}

const HELP: [&str; 11] = [
    "op <player>, deop <player> – make somebody an admin of the whole Network, or not any more",
    "rank ... – ranks: list, info, create, delete, grant, revoke, parent, prefix, suffix, weight",
    "perm ... – permissions: rank, user, why, restrict, delegate, history",
    "plugins – plugins and where they are installed",
    "plugins reload – load all plugins and their configuration anew",
    "network reload – read all configuration files again: settings, Services, Instances and plugins",
    "network reload --preview – only say what that would change",
    "list – who is online, and where",
    "save-all – save everything now, and write region files for other programs",
    "stop – save everything and stop",
    "help – this list. `rank` or `perm` alone show how they go on",
];

fn plugins(hv: &Hypervisor, reload: bool) -> Vec<String> {
    let Some(layout) = &hv.layout else { return vec!["Plugins need server.toml or network.toml".into()] };
    if reload {
        return vec![layout.reload_plugins().unwrap_or_else(|e| format!("Nothing changed. {e}"))];
    }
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
    let lines = match line.split_whitespace().collect::<Vec<_>>()[..] {
        [] => Vec::new(),
        ["help"] => HELP.map(String::from).to_vec(),
        ["plugins"] => plugins(hv, false),
        ["plugins", "reload"] => plugins(hv, true),
        ["network", "reload"] => network(hv, false),
        ["network", "reload", "--preview"] => network(hv, true),
        ["network", ..] => vec!["Usage: network reload [--preview]".into()],
        ["list"] => list(hv),
        ["save-all", ..] => {
            println!("Saving the game (this may take a moment!)");
            vec![format!("Saved the game ({} region files)", hv.save_all_vanilla())]
        }
        ["stop"] => {
            println!("Stopping the server");
            // The region files of `save-all` are for other programs, and can take minutes in a large world.
            hv.stop();
            stop = true;
            vec!["Saved the game".into()]
        }
        _ => vec![format!("Unknown console command: {line}. Try help")],
    };
    Said { lines, stop }
}
