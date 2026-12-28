//! Ranks, grants and rules as they are stored.

use super::{ADMIN, DEFAULT, OPEN_COMMANDS, Place, SWITCH};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Where something counts. The order goes from wide to narrow.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum At {
    #[default]
    Network,
    Service(String),
    /// By `storage_id`.
    Instance(String),
}

impl At {
    pub fn depth(&self) -> u8 {
        match self {
            At::Network => 0,
            At::Service(_) => 1,
            At::Instance(_) => 2,
        }
    }

    /// Whether what counts here counts in that place, too. `None` is the Network as a whole.
    pub fn covers(&self, place: Option<&Place>) -> bool {
        match (self, place) {
            (At::Network, _) => true,
            (At::Service(s), Some(p)) => *s == p.service,
            (At::Instance(i), Some(p)) => *i == p.id,
            (_, None) => false,
        }
    }

    fn is_network(&self) -> bool {
        *self == At::Network
    }
}

/// `minecraft.command.*` stands for everything that begins with `minecraft.command.`, `*` for everything.
pub(super) fn matches(pattern: &str, permission: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(begin) => permission.starts_with(begin),
        None => pattern == permission,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub permission: String,
    pub allow: bool,
    #[serde(default, skip_serializing_if = "At::is_network")]
    pub at: At,
}

impl Rule {
    pub(super) fn applies(&self, permission: &str, place: Option<&Place>) -> bool {
        self.at.covers(place) && matches(&self.permission, permission)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rank {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<String>,
    pub rules: Vec<Rule>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub suffix: String,
    pub weight: i32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub rank: String,
    #[serde(default, skip_serializing_if = "At::is_network")]
    pub at: At,
    /// Seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

impl Assignment {
    pub(super) fn counts(&self, place: Option<&Place>, now: u64) -> bool {
        self.at.covers(place) && self.until.is_none_or(|t| t > now)
    }
}

/// What a player was given.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subject {
    pub name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ranks: Vec<Assignment>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<Rule>,
}

impl Subject {
    pub(super) fn of(name: &str) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    pub(super) fn grant(&mut self, new: Assignment) {
        self.ranks.retain(|a| (&a.rank, &a.at) != (&new.rank, &new.at));
        self.ranks.push(new);
    }

    pub(super) fn set(rules: &mut Vec<Rule>, new: Rule) {
        rules.retain(|r| (&r.permission, &r.at) != (&new.permission, &new.at));
        rules.push(new);
    }

    pub(super) fn take_over(&mut self, other: Subject) {
        other.ranks.into_iter().for_each(|a| self.grant(a));
        other.rules.into_iter().for_each(|r| Self::set(&mut self.rules, r));
    }
}

/// Nobody has this permission, whatever other rules say, apart from those who have one of the ranks for the whole
/// Network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Restriction {
    pub permission: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub except: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    Rank(String),
    Player(Uuid),
}

/// Somebody may hand out these permissions, and ranks that have no others, within a scope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delegation {
    pub to: Holder,
    #[serde(default)]
    pub at: At,
    pub permissions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub version: u32,
    pub ranks: BTreeMap<String, Rank>,
    pub players: BTreeMap<Uuid, Subject>,
    /// What was granted to names nobody has joined with yet, in lower case.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub waiting: BTreeMap<String, Subject>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub restrictions: Vec<Restriction>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delegations: Vec<Delegation>,
    /// Everybody who ever joined.
    pub names: BTreeMap<Uuid, String>,
}

impl Book {
    pub(super) fn built_in() -> Self {
        let allow = |permission: String| Rule { permission, allow: true, at: At::Network };
        let mut open: Vec<Rule> = OPEN_COMMANDS.iter().map(|c| allow(super::of_command(c))).collect();
        open.push(allow(SWITCH.into()));
        let default = Rank { rules: open, ..Rank::default() };
        let admin = Rank { rules: vec![allow("*".into())], weight: 1000, ..Rank::default() };
        Self { version: 1, ranks: [(DEFAULT.into(), default), (ADMIN.into(), admin)].into(), ..Self::default() }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.version > 1 {
            return Err(format!("written by a newer server (version {})", self.version));
        }
        for name in [DEFAULT, ADMIN] {
            if !self.ranks.contains_key(name) {
                return Err(format!("the built-in rank {name} is missing"));
            }
        }
        for (name, rank) in &self.ranks {
            if let Some(parent) = rank.parents.iter().find(|p| !self.ranks.contains_key(*p)) {
                return Err(format!("rank {name} inherits from {parent}, which does not exist"));
            }
            if let Some(path) = rank.parents.iter().find_map(|p| self.path(p, name)) {
                return Err(format!("rank {name} inherits from itself through {}", path.join(" → ")));
            }
        }
        Ok(())
    }

    /// A rank and everything it inherits, each with the way that leads there. A rank that can be reached in several
    /// ways comes once.
    pub(super) fn lineage(&self, rank: &str) -> Vec<Vec<String>> {
        let mut all: Vec<Vec<String>> = vec![vec![rank.into()]];
        let mut i = 0;
        while i < all.len() {
            let path = all[i].clone();
            i += 1;
            let Some(rank) = path.last().and_then(|r| self.ranks.get(r)) else { continue };
            for parent in &rank.parents {
                if !all.iter().any(|p| p.last() == Some(parent)) {
                    all.push(path.iter().chain([parent]).cloned().collect());
                }
            }
        }
        all
    }

    /// The way from one rank up to another.
    pub(super) fn path(&self, from: &str, to: &str) -> Option<Vec<String>> {
        self.lineage(from).into_iter().find(|p| p.last().is_some_and(|r| r == to))
    }

    /// The ranks a player has for the whole Network, with what they inherit.
    pub(super) fn network_ranks(&self, id: Uuid, now: u64) -> Vec<String> {
        let granted = self.players.get(&id).into_iter().flat_map(|s| &s.ranks);
        let granted = granted.filter(|a| a.at == At::Network && a.counts(None, now)).map(|a| a.rank.as_str());
        granted.chain([DEFAULT]).flat_map(|r| self.lineage(r)).filter_map(|p| p.last().cloned()).collect()
    }

    pub(super) fn restriction(&self, id: Uuid, permission: &str, now: u64) -> Option<&Restriction> {
        self.restrictions.iter().filter(|r| matches(&r.permission, permission)).find(|r| {
            r.except.is_empty() || !self.network_ranks(id, now).iter().any(|rank| r.except.contains(rank))
        })
    }

    pub(super) fn next_expiry(&self) -> u64 {
        let all = self.players.values().chain(self.waiting.values()).flat_map(|s| &s.ranks);
        all.filter_map(|a| a.until).min().unwrap_or(u64::MAX)
    }
}
