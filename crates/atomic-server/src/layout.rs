use atomic_core::layout::{Commanded, CommandSettings, Instance, Layout, Routing, Service};
use atomic_core::panel::TenantSettings;
use atomic_world::source::LevelType;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STANDALONE_ID: &str = "standalone";
const UPGRADE_MARKER: &str = "state/upgrade-in-progress";
const BACKUP_CONFIG: &str = "state/standalone-server.toml";
const GAMEMODES: [&str; 4] = ["survival", "creative", "adventure", "spectator"];
const DIFFICULTIES: [&str; 4] = ["peaceful", "easy", "normal", "hard"];

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Gameplay {
    motd: String,
    max_players: u16,
    gamemode: String,
    difficulty: String,
    view_distance: i32,
    level_type: String,
    seed: Option<i64>,
    whitelist: bool,
    pvp: bool,
    hardcore: bool,
    spawn_monsters: bool,
    spawn_animals: bool,
    allow_nether: bool,
    operators: Vec<String>,
}

impl Default for Gameplay {
    fn default() -> Self {
        Self {
            motd: "An AtomicMC Server".into(),
            max_players: 20,
            gamemode: "survival".into(),
            difficulty: "normal".into(),
            view_distance: 4,
            level_type: "normal".into(),
            seed: None,
            whitelist: false,
            pvp: true,
            hardcore: false,
            spawn_monsters: true,
            spawn_animals: true,
            allow_nether: true,
            operators: Vec::new(),
        }
    }
}

impl Gameplay {
    fn instance(self, storage_id: String, worlds: PathBuf, config: PathBuf) -> Result<Instance> {
        let index = |names: [&str; 4], kind: &str, name: &str| match names.iter().position(|n| *n == name) {
            Some(index) => Ok(index as u8),
            None => Err(format!("unknown {kind} {name:?}")),
        };
        let gamemode = index(GAMEMODES, "gamemode", &self.gamemode)?;
        let difficulty = index(DIFFICULTIES, "difficulty", &self.difficulty)?;
        let level_type = LevelType::from_name(&self.level_type).ok_or("level_type must be normal or flat")?;
        if !(2..=32).contains(&self.view_distance) || self.max_players == 0 {
            return Err("view_distance must be 2–32 and max_players must be positive".into());
        }
        validate_operators(&self.operators)?;
        Ok(Instance {
            storage_id,
            worlds,
            config,
            motd: self.motd,
            max_players: self.max_players,
            level_type,
            seed: self.seed.map(|seed| seed as u64),
            settings: TenantSettings {
                view_distance: self.view_distance,
                pvp: self.pvp,
                hardcore: self.hardcore,
                spawn_monsters: self.spawn_monsters,
                spawn_animals: self.spawn_animals,
                allow_nether: self.allow_nether,
                ..TenantSettings::default()
            },
            commanded: Commanded::new(CommandSettings {
                difficulty,
                whitelist: self.whitelist,
                gamemode,
                operators: self.operators,
            }),
        })
    }
}

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Standalone {
    bind: SocketAddrV4,
    metrics_bind: SocketAddrV4,
    online_mode: bool,
    plugins: Vec<String>,
    scripts: Vec<String>,
    gameplay: Gameplay,
}

impl Default for Standalone {
    fn default() -> Self {
        Self {
            bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 25565),
            metrics_bind: SocketAddrV4::new(Ipv4Addr::LOCALHOST, 25580),
            online_mode: false,
            plugins: Vec::new(),
            scripts: Vec::new(),
            gameplay: Gameplay::default(),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Network {
    bind: SocketAddrV4,
    metrics_bind: SocketAddrV4,
    #[serde(default)]
    online_mode: bool,
    entry_service: String,
    #[serde(default)]
    operators: Vec<String>,
    #[serde(default)]
    plugins: Vec<String>,
    #[serde(default)]
    scripts: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ServiceFile {
    routing: Route,
    instance: Option<String>,
    #[serde(default)]
    plugins: Vec<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Route {
    Fixed,
    FewestPlayers,
    Random,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct InstanceFile {
    storage_id: Option<String>,
    plugins: Vec<String>,
    scripts: Vec<String>,
    gameplay: Gameplay,
}

pub struct Loaded {
    pub topology: Layout,
    pub bind: SocketAddrV4,
    pub metrics_bind: SocketAddrV4,
    pub online_mode: bool,
}

fn validate_name(name: &str) -> Result<()> {
    let reserved = matches!(name, "con" | "prn" | "aux" | "nul")
        || (name.len() == 4
            && (name.starts_with("com") || name.starts_with("lpt"))
            && name.as_bytes()[3].is_ascii_digit());
    if name.is_empty()
        || name.len() > 48
        || reserved
        || !name.as_bytes()[0].is_ascii_lowercase() && !name.as_bytes()[0].is_ascii_digit()
        || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(format!("invalid Service or Instance directory name {name:?}").into());
    }
    Ok(())
}

fn validate_storage_id(id: &str) -> Result<()> {
    for part in id.split('.') {
        validate_name(part)?;
    }
    if id.len() > 100 {
        return Err(format!("storage_id is too long: {id:?}").into());
    }
    Ok(())
}

fn validate_operators(operators: &[String]) -> Result<()> {
    match operators.iter().find(|name| !valid_operator(name)) {
        Some(name) => Err(format!("invalid operator name {name:?}").into()),
        None => Ok(()),
    }
}

fn valid_operator(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Take names off a list and add others. What follows a comma up to the end of the line belongs to
/// the name before it, so comments stay with their names.
fn edit_names<'a>(list: &mut toml_edit::Array, gone: impl Fn(&str) -> bool, new: impl IntoIterator<Item = &'a String>) {
    fn split(gap: &str) -> (&str, &str) {
        gap.split_at(gap.find('\n').unwrap_or(0))
    }
    let text = |raw: Option<&toml_edit::RawString>| raw.and_then(|raw| raw.as_str()).unwrap_or_default().to_owned();
    // Every name with the gap before it; the last gap ends the list.
    let mut names: Vec<(String, toml_edit::Value)> = Vec::new();
    let mut gap = String::new();
    for value in list.iter() {
        gap += &text(value.decor().prefix());
        names.push((std::mem::take(&mut gap), value.clone()));
        gap = text(value.decor().suffix());
    }
    gap += &text(Some(list.trailing()));

    while let Some(at) = names.iter().position(|(_, name)| name.as_str().is_some_and(&gone)) {
        let (before, _) = names.remove(at);
        let last = at == names.len();
        let after = names.get_mut(at).map_or(&mut gap, |next| &mut next.0);
        *after = if before.contains('\n') || after.contains('\n') {
            format!("{}{}", split(&before).0, split(after).1)
        } else if last {
            std::mem::take(after)
        } else {
            before
        };
    }
    for name in new {
        if names.iter().any(|(_, n)| n.as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))) {
            continue;
        }
        let before = if gap.contains('\n') || names.iter().any(|(gap, _)| gap.contains('\n')) {
            let indent = names.iter().find_map(|(gap, _)| gap.rsplit_once('\n')).map_or("    ", |(_, indent)| indent);
            let (comment, rest) = split(&gap);
            let before = format!("{comment}\n{indent}");
            gap = rest.to_owned();
            before
        } else {
            " ".repeat(names.len().min(1))
        };
        names.push((before, name.as_str().into()));
    }

    let comma = list.trailing_comma() && !names.is_empty();
    list.clear();
    for (before, value) in names {
        list.push_formatted(value.decorated(before, ""));
    }
    list.set_trailing(gap);
    list.set_trailing_comma(comma);
}

/// Write what commands changed into `[gameplay]`. Comments, order and everything else in the file
/// stay as the owner has them, including edits made since the server started.
fn store_settings(path: &Path, before: &CommandSettings, now: &CommandSettings) -> std::result::Result<(), String> {
    use toml_edit::{Array, DocumentMut, Item, Table, TableLike, Value};

    fn set(table: &mut dyn TableLike, key: &str, mut value: Value) {
        match table.get_mut(key).and_then(Item::as_value_mut) {
            Some(old) => {
                *value.decor_mut() = old.decor().clone();
                *old = value;
            }
            None => {
                table.insert(key, Item::Value(value));
            }
        }
    }

    let store = || -> Result<()> {
        let source = fs::read_to_string(path)?;
        let mut document: DocumentMut = source.strip_prefix('\u{feff}').unwrap_or(&source).parse()?;
        let gameplay = document
            .entry("gameplay")
            .or_insert_with(|| Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or("gameplay must be a table")?;
        if before.difficulty != now.difficulty {
            set(gameplay, "difficulty", DIFFICULTIES[usize::from(now.difficulty)].into());
        }
        if before.gamemode != now.gamemode {
            set(gameplay, "gamemode", GAMEMODES[usize::from(now.gamemode)].into());
        }
        if before.whitelist != now.whitelist {
            set(gameplay, "whitelist", now.whitelist.into());
        }
        let has = |names: &[String], name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
        let gone: Vec<_> = before.operators.iter().filter(|name| !has(&now.operators, name)).cloned().collect();
        let new = now.operators.iter().filter(|name| !has(&before.operators, name) && valid_operator(name));
        let new: Vec<_> = new.collect();
        if !gone.is_empty() || !new.is_empty() {
            if gameplay.get("operators").is_none() {
                set(gameplay, "operators", Array::new().into());
            }
            let listed = gameplay
                .get_mut("operators")
                .and_then(Item::as_array_mut)
                .ok_or("operators must be a list")?;
            edit_names(listed, |name| has(&gone, name), new);
        }
        rewrite(path, &source, &document.to_string())
    };
    store().map_err(|error| error.to_string())
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let source = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    toml::from_str(&source).map_err(|error| format!("{}: {error}", path.display()).into())
}

fn write_temp(path: &Path, contents: &str) -> Result<PathBuf> {
    let temp = path.with_extension("toml.tmp");
    let mut file = File::create(&temp)?;
    std::io::Write::write_all(&mut file, contents.as_bytes())?;
    file.sync_all()?;
    Ok(temp)
}

/// Replace a configuration file, with the line endings it had.
fn rewrite(path: &Path, before: &str, contents: &str) -> Result<()> {
    let mut contents = contents.replace("\r\n", "\n");
    if before.contains("\r\n") {
        contents = contents.replace('\n', "\r\n");
    }
    fs::rename(write_temp(path, &contents)?, path)?;
    Ok(())
}

/// Write the generated `storage_id` above whatever the owner has in the file. The saves belong to
/// this id, so the directories around the file can be renamed afterwards.
fn record_storage_id(path: &Path, id: &str) -> Result<()> {
    let record = || -> Result<()> {
        let source = fs::read_to_string(path)?;
        let source = source.strip_prefix('\u{feff}').unwrap_or(&source);
        let header = "# Identifies the saves of this Instance. Keep it when renaming directories.";
        rewrite(path, source, &format!("{header}\nstorage_id = \"{id}\"\n\n{source}"))
    };
    record().map_err(|error| format!("{}: cannot record storage_id: {error}", path.display()).into())
}

fn write_new(path: &Path, config: &impl Serialize) -> Result<()> {
    let temp = write_temp(path, &toml::to_string_pretty(config)?)?;
    if path.try_exists()? {
        return Err(format!("{} already exists", path.display()).into());
    }
    fs::rename(temp, path)?;
    Ok(())
}

fn folders(root: &Path, names: &[&str]) -> Result<()> {
    for name in names {
        fs::create_dir_all(root.join(name))?;
    }
    Ok(())
}

pub fn lock(root: &Path) -> Result<File> {
    folders(root, &["state"])?;
    let path = root.join("state/layout.lock");
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path)?;
    file.try_lock().map_err(|error| {
        format!("Cannot lock {}. Stop the server using this directory first. {error}", path.display())
    })?;
    Ok(file)
}

pub fn load(root: &Path) -> Result<Loaded> {
    let server = root.join("server.toml");
    let network = root.join("network.toml");
    if root.join(UPGRADE_MARKER).try_exists()? {
        return Err("Layout upgrade is incomplete. Run atomic-server upgrade to resume it.".into());
    }
    let standalone = server.try_exists()?;
    let network_exists = network.try_exists()?;
    if standalone && network_exists {
        return Err(
            "Both server.toml and network.toml exist. Keep only the configuration for the layout you want to open."
                .into(),
        );
    }
    if network_exists {
        return load_network(root, read(&network)?);
    }
    if !standalone {
        for folder in ["services", "worlds", "state"] {
            let path = root.join(folder);
            if path.try_exists()?
                && fs::read_dir(path)?.any(|entry| entry.map_or(true, |entry| entry.file_name() != "layout.lock"))
            {
                return Err(format!(
                    "Found existing data in {folder}/. Restore server.toml or network.toml before starting."
                )
                .into());
            }
        }
        write_new(&server, &Standalone::default())?;
    }
    let config: Standalone = read(&server)?;
    let instance = config
        .gameplay
        .instance(STANDALONE_ID.into(), root.join("worlds/survival"), server.clone())
        .map_err(|error| format!("{}: {error}", server.display()))?;
    folders(root, &["plugins", "scripts", "worlds/survival", "state", "logs"])?;
    Ok(Loaded {
        topology: Layout {
            network: false,
            entry_service: "survival".into(),
            transfer_operators: Vec::new(),
            store_settings,
            services: BTreeMap::from([(
                "survival".into(),
                Service {
                    routing: Routing::Fixed("main".into()),
                    instances: BTreeMap::from([("main".into(), instance)]),
                },
            )]),
        },
        bind: config.bind,
        metrics_bind: config.metrics_bind,
        online_mode: config.online_mode,
    })
}

fn configured_directories(root: &Path, config_file: &str) -> Result<BTreeMap<String, PathBuf>> {
    let mut paths = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() || !path.join(config_file).try_exists()? {
            continue;
        }
        let name = entry.file_name().into_string().map_err(|_| "Configuration directory name must be UTF-8")?;
        validate_name(&name)?;
        paths.insert(name, path);
    }
    Ok(paths)
}

/// A renamed Instance keeps the id of its first name, which a new one of that name cannot have.
fn unused_storage_id(ids: &BTreeSet<String>, name: &str) -> String {
    std::iter::once(name.to_owned())
        .chain((2..).map(|n| format!("{name}.{n}")))
        .find(|id| !ids.contains(id))
        .expect("unbounded candidates")
}

fn load_network(root: &Path, config: Network) -> Result<Loaded> {
    validate_operators(&config.operators)?;
    let mut services = BTreeMap::new();
    let mut found = Vec::new();
    let mut ids = BTreeSet::new();
    for (name, path) in configured_directories(&root.join("services"), "service.toml")? {
        let service: ServiceFile = read(&path.join("service.toml"))?;
        let mut instances = Vec::new();
        for (instance_name, instance_path) in configured_directories(&path.join("instances"), "instance.toml")? {
            let instance_file = instance_path.join("instance.toml");
            let file: InstanceFile = read(&instance_file)?;
            if let Some(id) = &file.storage_id {
                validate_storage_id(id)?;
                if !ids.insert(id.clone()) {
                    return Err(format!(
                        "{}: duplicate storage_id {id:?}. Remove the line from a copied Instance to give it its own saves.",
                        instance_file.display()
                    )
                    .into());
                }
            }
            instances.push((instance_name, instance_path, file));
        }
        found.push((name, service, instances));
    }
    let mut unrecorded = Vec::new();
    for (name, file, configured) in found {
        let mut instances = BTreeMap::new();
        for (instance_name, instance_path, file) in configured {
            let instance_file = instance_path.join("instance.toml");
            let id = match file.storage_id {
                Some(id) => id,
                None => {
                    let id = unused_storage_id(&ids, &format!("{name}.{instance_name}"));
                    ids.insert(id.clone());
                    unrecorded.push((instance_file.clone(), id.clone()));
                    id
                }
            };
            let instance = file
                .gameplay
                .instance(id, instance_path.join("worlds/survival"), instance_file.clone())
                .map_err(|error| format!("{}: {error}", instance_file.display()))?;
            instances.insert(instance_name, instance);
        }
        if instances.is_empty() {
            return Err(format!("Service {name:?} has no configured Instances").into());
        }
        let routing = match (file.routing, file.instance) {
            (Route::Fixed, Some(target)) if instances.contains_key(&target) => Routing::Fixed(target),
            (Route::Fixed, _) => {
                return Err(format!("Service {name:?} needs an existing Instance in the instance setting").into());
            }
            (Route::FewestPlayers, None) => Routing::FewestPlayers,
            (Route::Random, None) => Routing::Random,
            _ => return Err(format!("Service {name:?} can only set instance with fixed routing").into()),
        };
        services.insert(name, Service { routing, instances });
    }
    if !services.contains_key(&config.entry_service) {
        return Err(format!("entry_service {:?} does not name a configured Service", config.entry_service).into());
    }
    for (path, id) in unrecorded {
        record_storage_id(&path, &id)?;
    }
    for (name, service) in &services {
        let path = root.join("services").join(name);
        folders(&path, &["plugins"])?;
        for instance in service.instances.keys() {
            folders(&path.join("instances").join(instance), &["plugins", "scripts", "worlds/survival"])?;
        }
    }
    folders(root, &["plugins", "scripts", "templates", "state", "runtime", "logs"])?;
    Ok(Loaded {
        topology: Layout {
            network: true,
            entry_service: config.entry_service,
            transfer_operators: config.operators,
            store_settings,
            services,
        },
        bind: config.bind,
        metrics_bind: config.metrics_bind,
        online_mode: config.online_mode,
    })
}

pub fn upgrade(root: &Path, preview: bool) -> Result<()> {
    let from = root.join("server.toml");
    let to = root.join("network.toml");
    let backup = root.join(BACKUP_CONFIG);
    let marker = root.join(UPGRADE_MARKER);
    let service = root.join("services/survival");
    let instance = service.join("instances/main");
    let resuming = marker.try_exists()?;
    if !resuming && (to.try_exists()? || backup.try_exists()? || service.try_exists()?) {
        return Err("Upgrade requires a standalone server and an unused services/survival path.".into());
    }
    let config: Standalone = read(if backup.try_exists()? { &backup } else { &from })?;
    config.gameplay.clone().instance(STANDALONE_ID.into(), instance.join("worlds/survival"), from.clone())?;
    println!("Upgrade standalone into survival/main. Keep the existing worlds, player data and listener settings.");
    if preview {
        return Ok(());
    }
    if resuming && to.try_exists()? {
        if from.try_exists()? || !backup.try_exists()? {
            return Err(
                "Conflicting layout files during upgrade. Check server.toml, network.toml and the upgrade backup."
                    .into(),
            );
        }
        load_network(root, read(&to)?)?;
        fs::remove_file(marker)?;
        return Ok(());
    }
    if !resuming {
        File::create(&marker)?.sync_all()?;
    }
    fs::create_dir_all(&instance)?;
    let service_config = service.join("service.toml");
    if !service_config.try_exists()? {
        write_new(
            &service_config,
            &ServiceFile { routing: Route::Fixed, instance: Some("main".into()), plugins: Vec::new() },
        )?;
    }
    let network = Network {
        bind: config.bind,
        metrics_bind: config.metrics_bind,
        online_mode: config.online_mode,
        entry_service: "survival".into(),
        operators: config.gameplay.operators.clone(),
        plugins: Vec::new(),
        scripts: Vec::new(),
    };
    let instance_config = instance.join("instance.toml");
    if !instance_config.try_exists()? {
        write_new(
            &instance_config,
            &InstanceFile {
                storage_id: Some(STANDALONE_ID.into()),
                plugins: config.plugins,
                scripts: config.scripts,
                gameplay: config.gameplay,
            },
        )?;
    }
    for name in ["worlds", "plugins", "scripts"] {
        let source = root.join(name);
        let target = instance.join(name);
        if source.try_exists()? {
            if target.try_exists()? {
                return Err(format!(
                    "Upgrade has both {} and {}. Resolve the duplicate before resuming.",
                    source.display(),
                    target.display()
                )
                .into());
            }
            fs::rename(source, target)?;
        }
    }
    if !backup.try_exists()? {
        fs::rename(from, backup)?;
    }
    write_new(&to, &network)?;
    load_network(root, network)?;
    fs::remove_file(marker)?;
    println!("Network layout is ready. Original settings are in {BACKUP_CONFIG}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_their_comments() {
        let edit = |list: &str, gone: &str, new: &str| {
            let mut document: toml_edit::DocumentMut = format!("x = {list} # end\n").parse().unwrap();
            let new: Vec<String> = new.split_whitespace().map(String::from).collect();
            edit_names(document["x"].as_array_mut().unwrap(), |name| gone.split(' ').any(|g| g == name), &new);
            let text = document.to_string();
            text.parse::<toml_edit::DocumentMut>().unwrap();
            text.strip_prefix("x = ").unwrap().strip_suffix(" # end\n").unwrap().to_owned()
        };
        for (list, gone, new, expected) in [
            ("[]", "", "A B", r#"["A", "B"]"#),
            (r#"["A"]"#, "A", "", "[]"),
            (r#"["A"]"#, "A", "B", r#"["B"]"#),
            (r#"["A", "B", "C"]"#, "A", "", r#"["B", "C"]"#),
            (r#"["A", "B", "C"]"#, "B", "D a", r#"["A", "C", "D"]"#),
            (r#"["A", "B", "C"]"#, "C", "", r#"["A", "B"]"#),
            (r#"[ "A", "B" ]"#, "", "C", r#"[ "A", "B", "C" ]"#),
            ("[\n]", "", "A", "[\n    \"A\"\n]"),
            ("[\n  \"A\", # a\n  \"B\", # b\n]", "B", "C", "[\n  \"A\", # a\n  \"C\",\n]"),
            ("[\n  \"A\", # a\n  \"B\", # b\n]", "A", "C", "[\n  \"B\", # b\n  \"C\",\n]"),
            ("[\n  \"A\", # a\n  \"B\" # b\n]", "", "C", "[\n  \"A\", # a\n  \"B\", # b\n  \"C\"\n]"),
            ("[\n  \"A\", # a\n  \"B\" # b\n]", "B", "", "[\n  \"A\" # a\n]"),
            ("[\n  # one\n  \"A\",\n  # two\n  \"B\",\n]", "A", "", "[\n  # two\n  \"B\",\n]"),
            ("[\n  \"A\", # a\n]", "A", "", "[\n]"),
        ] {
            assert_eq!(edit(list, gone, new), expected, "{list} - {gone} + {new}");
        }
    }
}
