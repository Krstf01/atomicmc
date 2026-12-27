use crate::panel::TenantSettings;
use atomic_world::source::LevelType;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct Instance {
    pub storage_id: String,
    pub worlds: PathBuf,
    pub motd: String,
    pub max_players: u16,
    pub gamemode: u8,
    pub level_type: LevelType,
    pub seed: Option<u64>,
    pub settings: TenantSettings,
    pub operators: Vec<String>,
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
}

impl Layout {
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
