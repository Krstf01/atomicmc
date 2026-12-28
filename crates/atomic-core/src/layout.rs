use crate::panel::{AccessLists, OpEntry, TenantSettings};
use atomic_world::source::LevelType;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What commands change in the configuration file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommandSettings {
    pub difficulty: u8,
    pub whitelist: bool,
    pub gamemode: u8,
    pub operators: Vec<String>,
}

impl CommandSettings {
    pub(crate) fn of(settings: &TenantSettings, access: &AccessLists, gamemode: u8) -> Self {
        Self {
            difficulty: settings.difficulty,
            whitelist: settings.whitelist_enabled,
            gamemode,
            operators: access.ops.iter().map(|op| op.name.clone()).collect(),
        }
    }

    pub(crate) fn apply(&self, settings: &mut TenantSettings, access: &mut AccessLists, gamemode: &mut u8) {
        settings.difficulty = self.difficulty;
        settings.whitelist_enabled = self.whitelist;
        *gamemode = self.gamemode;
        access.ops = self.operators.iter().map(|name| OpEntry { name: name.clone(), level: 4, added_at: 0 }).collect();
    }
}

/// The settings a sleeping Instance wakes up with, and those its configuration file has.
pub struct Commanded {
    current: CommandSettings,
    written: CommandSettings,
}

impl Commanded {
    pub fn new(configured: CommandSettings) -> Mutex<Self> {
        Mutex::new(Self { current: configured.clone(), written: configured })
    }

    /// A command line option holds for this run and stays out of the file.
    pub fn override_gamemode(&mut self, gamemode: u8) {
        self.current.gamemode = gamemode;
        self.written.gamemode = gamemode;
    }
}

/// Writes what differs between the two settings into a configuration file.
pub type StoreSettings = fn(&Path, &CommandSettings, &CommandSettings) -> Result<(), String>;

pub struct Instance {
    pub storage_id: String,
    pub worlds: PathBuf,
    pub config: PathBuf,
    pub motd: String,
    pub max_players: u16,
    pub level_type: LevelType,
    pub seed: Option<u64>,
    pub settings: TenantSettings,
    pub commanded: Mutex<Commanded>,
}

pub enum Routing {
    Fixed(String),
    FewestPlayers,
    Random,
}

pub struct Service {
    pub routing: Routing,
    pub instances: BTreeMap<String, Instance>,
}

pub struct Layout {
    pub network: bool,
    pub entry_service: String,
    pub transfer_operators: Vec<String>,
    pub services: BTreeMap<String, Service>,
    pub store_settings: StoreSettings,
}

impl Layout {
    pub(crate) fn command_settings(&self, instance: &Instance) -> CommandSettings {
        instance.commanded.lock().current.clone()
    }

    /// Keep what commands changed, also in the configuration file. Returns whether the file has it;
    /// if not, the next change tries again.
    pub(crate) fn keep_command_settings(&self, instance: &Instance, now: CommandSettings) -> bool {
        let mut commanded = instance.commanded.lock();
        if commanded.written != now {
            match (self.store_settings)(&instance.config, &commanded.written, &now) {
                Ok(()) => commanded.written = now.clone(),
                Err(error) => tracing::warn!("Could not store changed settings in {}: {error}", instance.config.display()),
            }
        }
        commanded.current = now;
        commanded.current == commanded.written
    }

    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.services.values().flat_map(|service| service.instances.values()).find(|instance| instance.storage_id == id)
    }

    pub fn address(&self, id: &str) -> Option<String> {
        for (service_name, service) in &self.services {
            for (name, instance) in &service.instances {
                if instance.storage_id == id {
                    return Some(format!("{service_name}/{name}"));
                }
            }
        }
        None
    }

    pub fn destinations(&self) -> impl Iterator<Item = String> + '_ {
        self.services.iter().flat_map(|(name, service)| {
            std::iter::once(name.clone())
                .chain(service.instances.keys().map(move |instance| format!("{name}/{instance}")))
        })
    }

    pub fn route(&self, address: &str, players: impl Fn(&Instance) -> usize) -> Option<&Instance> {
        if let Some((service, instance)) = address.split_once('/') {
            return self.services.get(service)?.instances.get(instance);
        }
        let service = self.services.get(address)?;
        match &service.routing {
            Routing::Fixed(name) => service.instances.get(name),
            Routing::FewestPlayers => service.instances.values().min_by_key(|instance| players(instance)),
            Routing::Random => {
                use rand::seq::IteratorRandom;
                service.instances.values().choose(&mut rand::thread_rng())
            }
        }
    }
}
