//! The queue of the whole Network, and the arenas that are made when enough players are in it.
//!
//! All of this is in [`memory`], which the copies of the plugin in all lobbies and arenas share and which is gone when the
//! server stops, as the arenas are.
//!
//! - `queue`: who waits, the first one first.
//! - `match/<arena>`: a [`Match`], from the moment it is decided until its arena is taken away.
//! - `again/<player>`: they go into the queue when they are in the lobby.
//! - `for/<player>`: the last arena that was made for them, so that nobody gets a second one while they are on the way.

use crate::Here;
use crate::config::Config;
use atomic_sdk::fail;
use atomic_sdk::prelude::*;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Players of a match.
pub const PLAYERS: usize = 2;
/// Milliseconds an arena can stand empty before the lobby cleans up.
const DESERTED: u64 = 30_000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Waiting {
    pub player: Player,
    /// In milliseconds, as [`server::now_ms`].
    pub since: u64,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Stage {
    /// The players are on their way.
    Gathering,
    Running,
    Over,
}

/// What somebody has done in a match so far.
#[derive(Clone, Copy, Default, Serialize, Deserialize)]
pub struct Tally {
    pub goals: u32,
    pub kills: u32,
    pub deaths: u32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Match {
    /// Name of the Instance.
    pub arena: String,
    /// The Template.
    pub map: String,
    /// Red, then blue. A trial of an admin has only one.
    pub players: Vec<Player>,
    pub score: [u32; 2],
    /// Of each player, in the same order.
    pub tallies: [Tally; 2],
    pub made: u64,
    pub stage: Stage,
    /// Seconds until it ends.
    pub left: u32,
    /// Nobody gets anything for it.
    pub trial: bool,
}

pub fn queue() -> Vec<Waiting> {
    memory::get("queue").ok().flatten().unwrap_or_default()
}

fn arena_of(id: PlayerId) -> String {
    format!("for/{id}")
}

/// They are not on the way to an arena any more.
pub fn stays(id: PlayerId) {
    let _ = memory::remove(&arena_of(id));
}

/// At the end of the queue, unless the player is in it already. Fails for somebody who is about to play.
pub fn join(player: &Player) -> Result<()> {
    let since = server::now_ms();
    memory::transaction(|tx| {
        if let Some(arena) = tx.get::<String>(&arena_of(player.id))? {
            let m: Option<Match> = tx.get(&format!("match/{arena}"))?;
            if m.is_some_and(|m| m.stage == Stage::Gathering) {
                return fail("Your match is about to begin");
            }
        }
        let mut queue: Vec<Waiting> = tx.get("queue")?.unwrap_or_default();
        if !queue.iter().any(|w| w.player.id == player.id) {
            queue.push(Waiting { player: player.clone(), since });
            tx.set("queue", &queue)?;
        }
        Ok(())
    })
}

/// Whether the player was in it.
pub fn leave(id: PlayerId) -> bool {
    let left = memory::transaction(|tx| {
        let mut queue: Vec<Waiting> = tx.get("queue")?.unwrap_or_default();
        let before = queue.len();
        queue.retain(|w| w.player.id != id);
        if queue.len() < before {
            tx.set("queue", &queue)?;
        }
        Ok(queue.len() < before)
    });
    left.unwrap_or(false)
}

pub fn matches() -> Vec<Match> {
    memory::all("match/").unwrap_or_default().into_iter().map(|m| m.1).collect()
}

pub fn find(arena: &str) -> Option<Match> {
    memory::get(&format!("match/{arena}")).ok().flatten()
}

pub fn put(m: &Match) {
    if let Err(e) = memory::set(&format!("match/{}", m.arena), m) {
        error!("{}: {e}", m.arena);
    }
}

pub fn forget(arena: &str) {
    let _ = memory::remove(&format!("match/{arena}"));
}

/// Let somebody go into the queue as soon as they are in a lobby.
pub fn again(id: PlayerId) {
    let _ = memory::set(&format!("again/{id}"), &true);
}

pub fn wants_again(id: PlayerId) -> bool {
    let key = format!("again/{id}");
    let wants = matches!(memory::get(&key), Ok(Some(true)));
    if wants {
        let _ = memory::remove(&key);
    }
    wants
}

/// The one after `number` of the maps, and a name nobody has.
fn plan(config: &Config, number: u64, players: Vec<Player>, map: Option<&str>) -> Match {
    let turn = &config.maps[number as usize % config.maps.len()].template;
    Match {
        arena: format!("solo-{number}"),
        map: map.unwrap_or(turn).into(),
        players,
        score: [0, 0],
        tallies: Default::default(),
        made: server::now_ms(),
        stage: Stage::Gathering,
        left: config.minutes * 60,
        trial: false,
    }
}

/// Begin as many matches as there are players for. Every lobby tries this whenever somebody comes into the queue, and
/// once a second. Only one of them gets the same two players, because all of it is a transaction.
pub fn fill(here: &Rc<Here>) {
    loop {
        if queue().len() < PLAYERS || memory::keys("match/").map_or(0, |all| all.len()) >= here.config.max_arenas {
            return;
        }
        // Whoever lost the connection meanwhile must not leave the other one alone.
        let lobby = format!("{}/", here.config.lobby);
        let there: BTreeMap<PlayerId, String> = match network::players() {
            Ok(all) => all.into_iter().filter(|l| l.instance.starts_with(&lobby)).map(|l| (l.player.id, l.instance)).collect(),
            Err(e) => return error!("Nobody can be found: {e}"),
        };
        let found = memory::transaction(|tx| {
            let mut queue: Vec<Waiting> = tx.get("queue")?.unwrap_or_default();
            let before = queue.len();
            queue.retain(|w| there.contains_key(&w.player.id));
            let found = if queue.len() < PLAYERS {
                None
            } else {
                let number: u64 = tx.get("number")?.unwrap_or(0) + 1;
                tx.set("number", &number)?;
                let mut players: Vec<Player> = queue.drain(..PLAYERS).map(|w| w.player).collect();
                // Not always the one who waited longest is red.
                players.rotate_left(server::now_ms() as usize / 7 % PLAYERS);
                let m = plan(&here.config, number, players, None);
                tx.set(&format!("match/{}", m.arena), &m)?;
                for player in &m.players {
                    tx.set(&arena_of(player.id), &m.arena)?;
                }
                Some(m)
            };
            if queue.len() < before {
                tx.set("queue", &queue)?;
            }
            Ok(found)
        });
        match found {
            Ok(Some(m)) => open(here.clone(), m, there),
            Ok(None) => return,
            Err(e) => return error!("The queue does not work: {e}"),
        }
    }
}

/// A match for somebody alone, to look at a map.
pub fn trial(here: &Rc<Here>, player: &Player, map: &str) -> Result<()> {
    let m = memory::transaction(|tx| {
        let number: u64 = tx.get("number")?.unwrap_or(0) + 1;
        tx.set("number", &number)?;
        let m = Match { trial: true, ..plan(&here.config, number, vec![player.clone()], Some(map)) };
        tx.set(&format!("match/{}", m.arena), &m)?;
        Ok(m)
    })?;
    open(here.clone(), m, BTreeMap::from([(player.id, here.address.clone())]));
    Ok(())
}

/// Tells a lobby to send its players off.
#[derive(Clone, Serialize, Deserialize)]
pub struct Go {
    /// Address of the arena.
    pub to: String,
    pub players: Vec<Player>,
}

/// Make the arena, and send everybody there from wherever they are.
fn open(here: Rc<Here>, m: Match, there: BTreeMap<PlayerId, String>) {
    spawn(async move {
        let new = NewInstance::new(&here.config.arenas, &m.map).named(&m.arena);
        if let Err(e) = instances::create(new).await {
            error!("There is no arena for {}: {e}", m.players.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(" and "));
            forget(&m.arena);
            for player in &m.players {
                player.tell(Text::new("The arena could not be made. Please tell the staff").red());
            }
            return;
        }
        let mut from: BTreeMap<&str, Vec<Player>> = BTreeMap::new();
        for player in &m.players {
            if let Some(lobby) = there.get(&player.id) {
                from.entry(lobby).or_default().push(player.clone());
            }
        }
        for (lobby, players) in from {
            let go = Go { to: format!("{}/{}", here.config.arenas, m.arena), players };
            if lobby == here.address {
                send_off(go);
            } else {
                drop(network::send::<_, ()>(lobby, "go", &go));
            }
        }
    });
}

/// Off to the arena with those who are here. The arena notices if somebody does not arrive.
pub fn send_off(go: Go) {
    for player in &go.players {
        player.title_for(Text::new("Match found!").green().bold(), Text::new("Good luck").gray(), [0, 30, 10]);
        player.sound("entity.player.levelup");
        player.action_bar("");
    }
    spawn(async move {
        let Ok(arrived) = network::transfer_all(&go.players, &go.to).await else { return };
        for (player, a) in go.players.iter().zip(arrived) {
            if let Err(why) = a.result {
                stays(player.id);
                player.tell(Text::new(format!("You did not get into the arena: {why}")).red());
            }
        }
    });
}

/// Take away what somebody left behind: arenas nobody came to, or whose players lost their connection on the way out.
pub fn clean_up(here: &Rc<Here>) {
    let (Ok(all), now) = (network::instances(), server::now_ms()) else { return };
    let arenas: Vec<_> = all.into_iter().filter(|i| i.service == here.config.arenas && i.template.is_some()).collect();
    let old: BTreeMap<String, bool> = matches().into_iter().map(|m| (m.arena, now.saturating_sub(m.made) > DESERTED)).collect();
    for arena in arenas.iter().filter(|a| a.players == 0 && !a.awake) {
        // Nobody knows it, or it had its time.
        if old.get(&arena.instance).copied().unwrap_or(true) {
            forget(&arena.instance);
            drop(instances::retire(&arena.address()));
        }
    }
    for (name, _) in old.iter().filter(|(name, old)| **old && !arenas.iter().any(|a| a.instance == **name)) {
        forget(name);
    }
}
