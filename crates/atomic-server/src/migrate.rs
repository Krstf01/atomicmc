//! Carries lists of operators over to ranks.
//!
//! There used to be `operators` in the configuration files, and `ops.json` before that. Everybody keeps exactly what
//! they could do: an operator of an Instance gets the rank `operator` there, and a name in `network.toml` may use
//! `/instance`. Nobody becomes an admin of the Network by this; somebody has to say so.

use crate::layout::{Result, remove_setting, valid_player};
use atomic_core::permissions::{Actor, At, Change, Permissions, SKIP_WHITELIST, SWITCH};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The rank of those who were operators of one Instance.
const RANK: &str = "operator";
/// What an operator could do there.
const RIGHTS: [&str; 2] = ["minecraft.*", SKIP_WHITELIST];

/// Lists of operators that are still in the files.
#[derive(Default)]
pub struct Operators {
    /// `operators` in `network.toml`, who could switch Instances.
    pub switchers: Vec<String>,
    pub instances: Vec<OfInstance>,
}

pub struct OfInstance {
    id: String,
    config: PathBuf,
    /// Whether the configuration has a list, even an empty one.
    configured: bool,
    ops_file: Option<PathBuf>,
    names: BTreeSet<String>,
}

impl Operators {
    /// Look for the operators of an Instance.
    pub fn found(&mut self, id: &str, config: &Path, worlds: &Path, configured: Option<&[String]>) -> Result<()> {
        let file = atomic_core::panel::tenant_root_dir(worlds, id).join("ops.json");
        let mut names: BTreeSet<String> = configured.unwrap_or_default().iter().cloned().collect();
        let mut ops_file = None;
        if file.try_exists()? {
            let list: Vec<atomic_core::panel::OpEntry> = serde_json::from_str(&fs::read_to_string(&file)?)
                .map_err(|e| format!("{}: {e}", file.display()))?;
            if !list.is_empty() {
                names.extend(list.into_iter().map(|op| op.name));
                ops_file = Some(file);
            }
        }
        if let Some(name) = names.iter().find(|n| !valid_player(n)) {
            return Err(format!("{}: invalid operator name {name:?}", config.display()).into());
        }
        self.instances.push(OfInstance { id: id.into(), config: config.into(), configured: configured.is_some(), ops_file, names });
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.switchers.is_empty() && self.instances.iter().all(|i| i.names.is_empty())
    }
}

fn changes(operators: &Operators, permissions: &Permissions) -> std::result::Result<Vec<Change>, String> {
    let mut all = Vec::new();
    if operators.instances.iter().any(|i| !i.names.is_empty()) && !permissions.rank_names().iter().any(|r| r == RANK) {
        all.push(Change::CreateRank { rank: RANK.into() });
        for permission in RIGHTS {
            all.push(Change::RankRule { rank: RANK.into(), permission: permission.into(), allow: Some(true), at: At::Network });
        }
    }
    for instance in &operators.instances {
        for name in &instance.names {
            let to = permissions.target(name)?;
            all.push(Change::Grant { to, rank: RANK.into(), at: At::Instance(instance.id.clone()), until: None });
        }
    }
    for name in &operators.switchers {
        let player = permissions.target(name)?;
        all.push(Change::PlayerRule { player, permission: SWITCH.into(), allow: Some(true), at: At::Network });
    }
    Ok(all)
}

/// What [`apply`] would do, for people.
pub fn plan(operators: &Operators, permissions: &Permissions) -> Vec<String> {
    let mut lines = Vec::new();
    for instance in operators.instances.iter().filter(|i| !i.names.is_empty()) {
        let names: Vec<&str> = instance.names.iter().map(String::as_str).collect();
        let place = permissions.shown(&At::Instance(instance.id.clone()));
        lines.push(format!("{}: the rank {RANK} for {place}, which allows {}", names.join(", "), RIGHTS.join(" and ")));
    }
    if !operators.switchers.is_empty() {
        lines.push(format!("{}: {SWITCH} for the Network", operators.switchers.join(", ")));
    }
    if !lines.is_empty() {
        lines.insert(0, "Operators become ranks. Everybody keeps what they could do where they could do it:".into());
        lines.push("Nobody becomes an admin of the whole Network. Do that with `op <player>` in the console".into());
    }
    lines
}

/// Carry the lists over and take them out of the files, which stay in `state/migrations`. Gives back what was done.
pub fn apply(root: &Path, operators: &Operators, permissions: &Permissions) -> Result<Vec<String>> {
    let network = root.join("network.toml");
    let listed = operators.instances.iter().filter(|i| i.configured);
    if operators.is_empty() {
        // An empty list says nothing, but the setting is gone.
        for instance in listed {
            remove_setting(&instance.config, Some("gameplay"), "operators")?;
        }
        return Ok(Vec::new());
    }
    let mut lines = plan(operators, permissions);
    let backup = root.join(format!("state/migrations/{}-operators", atomic_core::panel::now_epoch()));
    let configs = listed.clone().map(|i| &i.config);
    let ops = operators.instances.iter().filter_map(|i| i.ops_file.as_ref());
    for file in configs.chain(ops).chain((!operators.switchers.is_empty()).then_some(&network)) {
        let to = backup.join(file.strip_prefix(root).unwrap_or(file));
        fs::create_dir_all(to.parent().unwrap_or(&backup))?;
        fs::copy(file, to)?;
    }
    permissions.carry_over(changes(operators, permissions)?)?;
    // Only take the lists away once the ranks are on the disk. If this stops half way, the next start does it again.
    permissions.settle();
    for instance in listed {
        remove_setting(&instance.config, Some("gameplay"), "operators")?;
    }
    if !operators.switchers.is_empty() {
        remove_setting(&network, None, "operators")?;
    }
    for file in operators.instances.iter().filter_map(|i| i.ops_file.as_ref()) {
        fs::write(file, "[]")?;
    }
    lines.push(format!("The files as they were are in {}", backup.display()));
    Ok(lines)
}

/// `atomic-server migrate`: carry over now, and make the named players admins of the whole Network.
pub fn run(root: &Path, preview: bool, admins: &[String]) -> Result<()> {
    let loaded = crate::layout::load(root)?;
    let disk = std::sync::Arc::new(atomic_core::disk::Disk::start()?);
    let permissions = loaded.permissions(root, &disk)?;
    let lines = if preview { plan(&loaded.operators, &permissions) } else { apply(root, &loaded.operators, &permissions)? };
    if lines.is_empty() {
        println!("There are no lists of operators to carry over.");
    }
    lines.iter().for_each(|line| println!("{line}"));
    for name in admins {
        if preview {
            println!("{name}: the rank admin for the Network, because you asked for it");
        } else {
            println!("{}", atomic_core::commands::builtin::set_admin(&permissions, &Actor::Console, name, true)?);
        }
    }
    permissions.settle();
    Ok(())
}
