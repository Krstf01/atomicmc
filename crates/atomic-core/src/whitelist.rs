//! `/whitelist`, in the game and in the console. The list belongs to an Instance.

use atomic_protocol::text::Text;

use crate::hypervisor::Hypervisor;
use crate::messages::{Message, shown};
use crate::panel::{self, WhitelistEntry};
use crate::tenant::{TenantInner, TenantRuntime};
use crate::vanilla::cmd_entity::Want;

pub(crate) enum Do<'a> {
    Turn(bool),
    /// Names, which need not have joined before.
    Add(&'a [String]),
    Remove(&'a [String]),
    List,
    Reload,
}

pub(crate) enum Said {
    Turned(bool),
    Added(String),
    Removed(String),
    Listed(Vec<String>),
    Reloaded,
}

pub(crate) enum Refused {
    Already(bool),
    /// Everybody named is on the list.
    Listed,
    /// Nobody named is on the list.
    NotListed,
    Unreadable(String),
}

impl Said {
    /// As players see it, in their language.
    pub fn text(&self) -> Text {
        let (key, args) = match self {
            Self::Turned(true) => ("enabled", vec![]),
            Self::Turned(false) => ("disabled", vec![]),
            Self::Added(name) => ("add.success", vec![Text::lit(name.clone())]),
            Self::Removed(name) => ("remove.success", vec![Text::lit(name.clone())]),
            Self::Listed(names) if names.is_empty() => ("none", vec![]),
            Self::Listed(names) => ("list", vec![Text::Int(names.len() as i32), Text::lit(names.join(", "))]),
            Self::Reloaded => ("reloaded", vec![]),
        };
        Text::tr(format!("commands.whitelist.{key}"), args)
    }

    /// The same in the words of vanilla, for the console.
    fn plain(&self) -> String {
        match self {
            Self::Turned(on) => format!("Whitelist is now turned {}", if *on { "on" } else { "off" }),
            Self::Added(name) => format!("Added {name} to the whitelist"),
            Self::Removed(name) => format!("Removed {name} from the whitelist"),
            Self::Listed(names) if names.is_empty() => "There are no whitelisted players".into(),
            Self::Listed(names) => format!("There are {} whitelisted player(s): {}", names.len(), names.join(", ")),
            Self::Reloaded => "Reloaded the whitelist".into(),
        }
    }
}

impl Refused {
    pub fn text(&self) -> Text {
        let key = match self {
            Self::Already(true) => "alreadyOn",
            Self::Already(false) => "alreadyOff",
            Self::Listed => "add.failed",
            Self::NotListed => "remove.failed",
            Self::Unreadable(_) => return shown("whitelist", &Message::from(self.plain()).error()),
        };
        Text::tr(format!("commands.whitelist.{key}"), vec![])
    }

    fn plain(&self) -> String {
        match self {
            Self::Already(on) => format!("Whitelist is already turned {}", if *on { "on" } else { "off" }),
            Self::Listed => "Player is already whitelisted".into(),
            Self::NotListed => "Player is not whitelisted".into(),
            Self::Unreadable(why) => format!("The whitelist stays as it is. whitelist.json cannot be read: {why}"),
        }
    }
}

impl TenantRuntime {
    /// Changes of the list are in the file at once, so that what is there is never older than what the server has.
    pub(crate) fn whitelist(&self, g: &mut TenantInner, what: Do) -> Result<Vec<Said>, Refused> {
        let is = |entry: &WhitelistEntry, name: &str| entry.name.eq_ignore_ascii_case(name);
        let list = &mut g.access.whitelist;
        let mut said = Vec::new();
        match what {
            Do::Turn(on) => {
                if g.settings.whitelist_enabled == on {
                    return Err(Refused::Already(on));
                }
                g.settings.whitelist_enabled = on;
                g.access_dirty = true;
                return Ok(vec![Said::Turned(on)]);
            }
            Do::List => return Ok(vec![Said::Listed(list.iter().map(|w| w.name.clone()).collect())]),
            Do::Reload => {
                *list = panel::read_whitelist(&self.data_dir(), &self.host)
                    .map_err(|e| Refused::Unreadable(e.to_string()))?;
                return Ok(vec![Said::Reloaded]);
            }
            Do::Add(names) => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                for name in names {
                    if !list.iter().any(|w| is(w, name)) {
                        list.push(WhitelistEntry { name: name.clone(), added_at: now });
                        said.push(Said::Added(name.clone()));
                    }
                }
                if said.is_empty() {
                    return Err(Refused::Listed);
                }
            }
            Do::Remove(names) => {
                for name in names {
                    let before = list.len();
                    list.retain(|w| !is(w, name));
                    if list.len() < before {
                        said.push(Said::Removed(name.clone()));
                    }
                }
                if said.is_empty() {
                    return Err(Refused::NotListed);
                }
            }
        }
        if let Err(e) = panel::save_whitelist(&self.data_dir(), &self.host, list) {
            tracing::warn!(
                "Could not save the whitelist of {}: {e}",
                self.address().unwrap_or_else(|| self.host.clone())
            );
        }
        Ok(said)
    }
}

const USAGE: &str = "Usage: whitelist on|off|list|reload, or whitelist add|remove <player>";

impl Hypervisor {
    /// `whitelist ...` in the console, for the Instance with this id. Nobody has to be there.
    pub fn console_whitelist(&self, id: &str, args: &[&str]) -> Vec<String> {
        let (add, who) = match args {
            ["on" | "off" | "list" | "reload"] => (false, None),
            [op @ ("add" | "remove"), who] => (*op == "add", Some(*who)),
            _ => return vec![USAGE.into()],
        };
        // It may have to wake up for this, and falls asleep again by itself.
        let Some((tenant, _awake)) = self.wake_for_join(id) else {
            return vec!["This Instance cannot be opened".into()];
        };
        let g = &mut *tenant.inner.lock();
        let names: Vec<String> = match who {
            Some(who) if who.starts_with('@') => {
                let from = tenant.player_source(g, 0);
                tenant.targets(g, &from, who, Want::Players).into_iter().flatten().filter_map(|e| e.name).collect()
            }
            Some(who) => vec![who.to_string()],
            None => Vec::new(),
        };
        if who.is_some() && names.is_empty() {
            return vec!["No player was found".into()];
        }
        let what = match args[0] {
            "on" => Do::Turn(true),
            "off" => Do::Turn(false),
            "list" => Do::List,
            "reload" => Do::Reload,
            _ if add => Do::Add(&names),
            _ => Do::Remove(&names),
        };
        let said = tenant.whitelist(g, what);
        if g.access_dirty {
            // While nobody is there, it would otherwise only be saved when the Instance falls asleep.
            self.keep_access(&tenant, &g.settings, &g.access, g.meta.gamemode);
        }
        match said {
            Ok(said) => said.iter().map(Said::plain).collect(),
            Err(why) => vec![why.plain()],
        }
    }
}
