//! What somebody has reached: experience, levels, wins, and the best of all.

use crate::config::{Config, Exp};
use atomic_sdk::prelude::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// As it was in the last match.
    pub name: String,
    pub exp: u64,
    pub wins: u32,
    pub losses: u32,
    pub draws: u32,
    pub kills: u32,
    pub deaths: u32,
    pub goals: u32,
    /// Wins since the last match that was none.
    pub streak: u32,
    pub best_streak: u32,
}

/// How far somebody is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// The first one is 1.
    pub number: u32,
    /// Experience within this level, and what it takes to the next one.
    pub have: u64,
    pub need: u64,
}

impl Level {
    pub fn progress(self) -> f32 {
        self.have as f32 / self.need as f32
    }
}

/// From a level to the next one: 100, 255, 440, 650, 880 … 2240 at level 10 and 5710 at level 20.
pub fn takes(exp: &Exp, level: u32) -> u64 {
    let exact = exp.first_level * f64::from(level).powf(exp.growth);
    ((exact / 5.0).round() as u64 * 5).max(1)
}

pub fn level(rules: &Exp, exp: u64) -> Level {
    let (mut number, mut have) = (1, exp);
    loop {
        let need = takes(rules, number);
        if have < need || number == 10_000 {
            return Level { number, have: have.min(need), need };
        }
        have -= need;
        number += 1;
    }
}

/// `[12✫]`, in another color every five levels.
pub fn star(level: u32) -> Text {
    const COLORS: [&str; 10] =
        ["gray", "white", "gold", "aqua", "green", "light_purple", "yellow", "blue", "red", "dark_purple"];
    Text::new(format!("[{level}✫]")).color(COLORS[(level / 5) as usize % COLORS.len()])
}

/// Ten squares, as many of them in color as there is progress.
pub fn bar(level: Level) -> Text {
    let full = ((level.progress() * 10.0) as usize).min(10);
    Text::new("■".repeat(full)).aqua().append(Text::new("■".repeat(10 - full)).dark_gray())
}

pub fn load(id: PlayerId) -> Profile {
    storage::get(&format!("player/{id}")).ok().flatten().unwrap_or_default()
}

/// One place of a leaderboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub id: PlayerId,
    pub name: String,
    pub value: u64,
}

/// The best ten in everything. Nobody has to look at all players for this: none of these numbers ever goes down, so who
/// is not among the best only gets there with a match of their own.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Best {
    pub exp: Vec<Place>,
    pub wins: Vec<Place>,
    pub kills: Vec<Place>,
    pub streaks: Vec<Place>,
}

impl Best {
    fn enter(&mut self, id: PlayerId, p: &Profile) {
        let all = [
            (&mut self.exp, p.exp),
            (&mut self.wins, p.wins.into()),
            (&mut self.kills, p.kills.into()),
            (&mut self.streaks, p.best_streak.into()),
        ];
        for (list, value) in all {
            enter(list, Place { id, name: p.name.clone(), value });
        }
    }
}

fn enter(list: &mut Vec<Place>, new: Place) {
    list.retain(|p| p.id != new.id);
    if new.value > 0 {
        // Who was there first stays in front.
        let at = list.iter().position(|p| p.value < new.value).unwrap_or(list.len());
        list.insert(at, new);
        list.truncate(10);
    }
}

pub fn best() -> Best {
    storage::get("best").ok().flatten().unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
pub enum End {
    Win,
    Draw,
    Loss,
}

/// How a match went for somebody.
#[derive(Clone)]
pub struct Outcome {
    pub player: Player,
    pub end: End,
    pub goals: u32,
    pub kills: u32,
    pub deaths: u32,
    /// They left before the end, which is worth nothing.
    pub quit: bool,
}

/// What they get for it.
pub struct Gain {
    pub exp: u64,
    pub before: Level,
    pub after: Level,
    pub streak: u32,
}

/// Write down a match for everybody in it at once.
pub fn award(config: &Config, all: &[Outcome]) -> Result<Vec<Gain>> {
    let exp = &config.exp;
    storage::transaction(|tx| {
        let mut best: Best = tx.get("best")?.unwrap_or_default();
        let mut gains = Vec::with_capacity(all.len());
        for o in all {
            let key = format!("player/{}", o.player.id);
            let mut p: Profile = tx.get(&key)?.unwrap_or_default();
            let before = level(exp, p.exp);
            let end = match o.end {
                _ if o.quit => 0,
                End::Win => exp.win,
                End::Draw => exp.draw,
                End::Loss => exp.loss,
            };
            let gained = end + exp.goal * u64::from(o.goals) + exp.kill * u64::from(o.kills);
            p.name = o.player.name.clone();
            p.exp += gained;
            p.goals += o.goals;
            p.kills += o.kills;
            p.deaths += o.deaths;
            match o.end {
                End::Win => p.wins += 1,
                End::Draw => p.draws += 1,
                End::Loss => p.losses += 1,
            }
            p.streak = if o.end == End::Win { p.streak + 1 } else { 0 };
            p.best_streak = p.best_streak.max(p.streak);
            best.enter(o.player.id, &p);
            tx.set(&key, &p)?;
            gains.push(Gain { exp: gained, before, after: level(exp, p.exp), streak: p.streak });
        }
        tx.set("best", &best)?;
        Ok(gains)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_get_harder() {
        let rules = Exp::default();
        let first: Vec<u64> = (1..=5).map(|l| takes(&rules, l)).collect();
        assert_eq!(first, [100, 255, 440, 650, 880]);
        assert!((1..200).all(|l| takes(&rules, l) < takes(&rules, l + 1)));
        assert_eq!(level(&rules, 0), Level { number: 1, have: 0, need: 100 });
        assert_eq!(level(&rules, 99).number, 1);
        assert_eq!(level(&rules, 100), Level { number: 2, have: 0, need: 255 });
        assert_eq!(level(&rules, 356), Level { number: 3, have: 1, need: 440 });
    }

    #[test]
    fn leaderboards_stay_in_order() {
        let id = |n: u64| format!("00000000-0000-0000-0000-{n:012}").parse().unwrap();
        let place = |n: u64, value| Place { id: id(n), name: n.to_string(), value };
        let mut list = Vec::new();
        for (n, value) in [(1, 5), (2, 9), (3, 5), (4, 0), (1, 7), (3, 9)] {
            enter(&mut list, place(n, value));
        }
        let seen: Vec<(&str, u64)> = list.iter().map(|p| (p.name.as_str(), p.value)).collect();
        assert_eq!(seen, [("2", 9), ("3", 9), ("1", 7)]);
        (10..30).for_each(|n| enter(&mut list, place(n, n)));
        assert!(list.len() == 10 && list[0].value == 29);
    }
}
