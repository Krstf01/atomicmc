//! What the owner of the server can set, in `[plugin.thebridge.config]`.

use atomic_sdk::fail;
use atomic_sdk::prelude::*;

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The Service where people wait, and the one the arenas belong to.
    pub lobby: String,
    pub arenas: String,
    /// Matches that can go on at the same time. Whoever comes next waits until one is over.
    pub max_arenas: usize,
    /// Goals to win, and minutes until the match ends without them.
    pub goals: u32,
    pub minutes: u32,
    /// Seconds in the cage before each round.
    pub countdown: u32,
    pub blocks: u32,
    pub golden_apples: u32,
    /// Ticks until a bow can shoot again.
    pub bow_cooldown: u32,
    /// Swords hit without a pause, as before Minecraft 1.9.
    pub fast_hits: bool,
    /// Show levels in the chat of the lobby and the arenas.
    pub chat: bool,
    pub exp: Exp,
    pub places: Places,
    pub maps: Vec<Map>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lobby: "lobby".into(),
            arenas: "bridge".into(),
            max_arenas: 50,
            goals: 5,
            minutes: 15,
            countdown: 5,
            blocks: 128,
            golden_apples: 8,
            bow_cooldown: 70,
            fast_hits: true,
            chat: true,
            exp: Exp::default(),
            places: Places::default(),
            maps: Vec::new(),
        }
    }
}

/// What a match is worth, and how much a level takes.
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Exp {
    pub win: u64,
    pub draw: u64,
    /// For playing to the end.
    pub loss: u64,
    pub goal: u64,
    pub kill: u64,
    /// From level 1 to 2.
    pub first_level: f64,
    /// Level n takes `first_level * n ^ growth`. With 1 every level takes the same amount more, with 0 all are equal.
    pub growth: f64,
}

impl Default for Exp {
    fn default() -> Self {
        Self { win: 100, draw: 50, loss: 25, goal: 15, kill: 5, first_level: 100.0, growth: 1.35 }
    }
}

/// Where things stand in the lobby: x, y, z and which way they look.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Places {
    /// The World they are in. The first one unless it is set.
    pub world: World,
    /// Where players come in, also after falling down.
    pub spawn: Option<[f64; 4]>,
    /// Who falls below this height is back at the spawn.
    pub void: Option<i32>,
    /// Somebody to click who puts players into the queue.
    pub npc: Option<[f64; 4]>,
    pub leaderboard: Option<[f64; 4]>,
    /// How to play.
    pub guide: Option<[f64; 4]>,
}

impl Places {
    pub fn position(&self, [x, y, z, yaw]: [f64; 4]) -> Position {
        Position { yaw: yaw as f32, ..Position::new(Dimension::Overworld, x, y, z) }.in_world(self.world)
    }
}

/// A Template arenas are made of.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Map {
    pub template: String,
    pub name: String,
    /// The World of the Template with the map in it.
    #[serde(default = "arena")]
    pub world: World,
    /// Where blocks can be placed and broken.
    pub build: Area,
    /// Who falls below this height is dead.
    pub void: i32,
    pub red: Side,
    pub blue: Side,
}

fn arena() -> World {
    World::named("arena").expect("a good name")
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    /// Where the player comes back after dying: x, y, z and which way they look.
    pub spawn: [f64; 4],
    /// Where they stand in the cage before a round. The plugin builds it around them.
    pub cage: [f64; 3],
    /// The other player scores in here.
    pub goal: Area,
}

impl Map {
    pub fn space(&self) -> Space {
        self.world.at(Dimension::Overworld)
    }

    pub fn side(&self, team: Team) -> &Side {
        if team == Team::Red { &self.red } else { &self.blue }
    }

    pub fn spawn(&self, team: Team) -> Position {
        let [x, y, z, yaw] = self.side(team).spawn;
        Position { yaw: yaw as f32, ..Position::new(Dimension::Overworld, x, y, z) }.in_world(self.world)
    }

    pub fn cage(&self, team: Team) -> Position {
        let [x, y, z] = self.side(team).cage;
        Position { x, y, z, ..self.spawn(team) }
    }

    /// High above the middle, for who only watches.
    pub fn balcony(&self) -> Position {
        let (a, b) = (self.build.from, self.build.to);
        let middle = |a: i32, b: i32| f64::from(a + b) / 2.0 + 0.5;
        let at = Position::new(Dimension::Overworld, middle(a.x, b.x), f64::from(b.y) + 6.0, middle(a.z, b.z) - 12.0);
        Position { pitch: 45.0, ..at }.in_world(self.world)
    }
}

impl Config {
    pub fn check(&self) -> Result<()> {
        if self.maps.is_empty() {
            return fail("maps: there has to be at least one, see docs/thebridge.md");
        }
        if self.goals == 0 || self.minutes == 0 || self.countdown == 0 || self.max_arenas == 0 {
            return fail("goals, minutes, countdown and max_arenas have to be at least 1");
        }
        if self.blocks > 256 || self.golden_apples > 64 {
            return fail("blocks: at most 256, golden_apples: at most 64");
        }
        if !(1.0..=1e9).contains(&self.exp.first_level) || !(0.0..=5.0).contains(&self.exp.growth) {
            return fail("exp: first_level is at least 1, and growth from 0 to 5");
        }
        Ok(())
    }

    pub fn map(&self, template: &str) -> Option<&Map> {
        self.maps.iter().find(|m| m.template == template)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Team {
    Red,
    Blue,
}

impl Team {
    pub const BOTH: [Team; 2] = [Team::Red, Team::Blue];

    pub fn name(self) -> &'static str {
        if self == Team::Red { "red" } else { "blue" }
    }

    pub fn title(self) -> &'static str {
        if self == Team::Red { "Red" } else { "Blue" }
    }

    /// In this color.
    pub fn paint(self, text: impl Into<String>) -> Text {
        // The dark blue of the game is hard to read in front of the sky.
        Text::new(text).color(if self == Team::Red { "#ff5555" } else { "#5c8dff" })
    }

    /// Of the armor.
    pub fn dye(self) -> u32 {
        if self == Team::Red { 0xC82828 } else { 0x2846D2 }
    }
}
