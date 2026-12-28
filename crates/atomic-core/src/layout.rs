//! A Network: its Services, their Instances, and what all of them share.

use crate::panel::TenantSettings;
use crate::permissions::{Permissions, Place, of_destination};
use crate::plugins::PluginHost;
use atomic_world::source::LevelType;
use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// What commands change in the configuration file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CommandSettings {
    pub difficulty: u8,
    pub whitelist: bool,
    pub gamemode: u8,
}

impl CommandSettings {
    pub(crate) fn of(settings: &TenantSettings, gamemode: u8) -> Self {
        Self { difficulty: settings.difficulty, whitelist: settings.whitelist_enabled, gamemode }
    }

    pub(crate) fn apply(self, settings: &mut TenantSettings, gamemode: &mut u8) {
        settings.difficulty = self.difficulty;
        settings.whitelist_enabled = self.whitelist;
        *gamemode = self.gamemode;
    }
}

/// The settings a sleeping Instance wakes up with, and those its configuration file has.
pub struct Commanded {
    current: CommandSettings,
    written: CommandSettings,
}

impl Commanded {
    pub fn new(configured: CommandSettings) -> Mutex<Self> {
        Mutex::new(Self { current: configured, written: configured })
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
    /// Only for those who have the permission to join it.
    pub private: bool,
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
    /// Shown in the list of servers instead of the message of an Instance.
    pub motd: Option<String>,
    pub services: BTreeMap<String, Service>,
    pub store_settings: StoreSettings,
    pub permissions: Permissions,
    pub plugins: PluginHost,
}

/// Every Instance of these Services as a place for permissions.
pub fn places(services: &BTreeMap<String, Service>) -> Vec<Place> {
    let all = services.iter().flat_map(|(service, s)| s.instances.iter().map(move |i| (service, i)));
    all.map(|(service, (name, i))| Place { id: i.storage_id.clone(), service: service.clone(), instance: name.clone() }).collect()
}

impl Layout {
    pub(crate) fn command_settings(&self, instance: &Instance) -> CommandSettings {
        instance.commanded.lock().current
    }

    /// Keep what commands changed, also in the configuration file. If the file cannot be written, the next change
    /// tries again.
    pub(crate) fn keep_command_settings(&self, instance: &Instance, now: CommandSettings) {
        let mut commanded = instance.commanded.lock();
        if commanded.written != now {
            match (self.store_settings)(&instance.config, &commanded.written, &now) {
                Ok(()) => commanded.written = now,
                Err(error) => tracing::warn!("Could not store changed settings in {}: {error}", instance.config.display()),
            }
        }
        commanded.current = now;
    }

    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.services.values().flat_map(|service| service.instances.values()).find(|instance| instance.storage_id == id)
    }

    pub fn place(&self, id: &str) -> Option<&Place> {
        self.permissions.places().find(|p| p.id == id)
    }

    pub fn address(&self, id: &str) -> Option<String> {
        self.place(id).map(Place::address)
    }

    /// Whether a player may go to an Instance, as far as it is private.
    pub fn open_to(&self, player: Uuid, service: &str, name: &str, instance: &Instance) -> bool {
        !instance.private || {
            let place = Place { id: instance.storage_id.clone(), service: service.into(), instance: name.into() };
            self.permissions.has(player, &of_destination(service, name), Some(&place))
        }
    }

    /// Services and Instances a player may go to.
    pub fn destinations(&self, player: Uuid) -> Vec<String> {
        let mut all = Vec::new();
        for (name, service) in &self.services {
            let open = service.instances.iter().filter(|(i, instance)| self.open_to(player, name, i, instance));
            let open: Vec<String> = open.map(|(i, _)| format!("{name}/{i}")).collect();
            if !open.is_empty() {
                all.push(name.clone());
                all.extend(open);
            }
        }
        all
    }

    /// The Instance behind an address: an exact one, or the one its Service picks among those that are open.
    pub fn route(
        &self,
        address: &str,
        players: impl Fn(&Instance) -> usize,
        open: impl Fn(&str, &str, &Instance) -> bool,
    ) -> Option<&Instance> {
        if let Some((service, instance)) = address.split_once('/') {
            return self.services.get(service)?.instances.get(instance);
        }
        let service = self.services.get(address)?;
        let any_open = service.instances.iter().any(|(name, i)| open(address, name, i));
        let choice = service.instances.iter().filter(|(name, i)| !any_open || open(address, name, i)).map(|(_, i)| i);
        match &service.routing {
            Routing::Fixed(name) => service.instances.get(name),
            Routing::FewestPlayers => choice.min_by_key(|instance| players(instance)),
            Routing::Random => {
                use rand::seq::IteratorRandom;
                choice.choose(&mut rand::thread_rng())
            }
        }
    }
}
