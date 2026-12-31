//! Where everybody waits: a compass, somebody to talk to, levels and the best players.

use crate::config::Team;
use crate::matchmaking::{self, Go, Match, PLAYERS, Stage, Waiting};
use crate::profile::{self, Best, Place, Profile};
use crate::{Here, kit};
use atomic_sdk::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

const GAME: &str = "The Bridge Solo";

/// What the lobby shows, as it was last.
#[derive(Default)]
struct Shows {
    profiles: BTreeMap<PlayerId, Profile>,
    best: Best,
}

thread_local! {
    static SHOWS: RefCell<Shows> = RefCell::default();
}

pub fn setup(app: &mut App, here: &Rc<Here>) -> Result<()> {
    let places = &here.config.places;
    let space = places.world.at(Dimension::Overworld);

    if let (Some(void), Some(spawn)) = (places.void, places.spawn) {
        let below = Area::new(BlockPos::new(-10_000, -2048, -10_000), BlockPos::new(10_000, void - 1, 10_000));
        let home = places.position(spawn);
        space.watch(below)?.on_enter(move |player| {
            let _ = player.teleport(home);
            player.sound("entity.enderman.teleport");
        });
    }

    let figures = Rc::new(Figures::show(here)?);
    let h = here.clone();
    app.after::<PlayerJoin>(move |e| {
        // Somebody whose connection was lost may still be in the queue.
        matchmaking::leave(e.player.id);
        matchmaking::stays(e.player.id);
        welcome(&h, &e.player);
        if matchmaking::wants_again(e.player.id) {
            enter(&h, &e.player);
        }
    });
    app.after::<PlayerLeave>(|e| {
        matchmaking::leave(e.player.id);
        SHOWS.with_borrow_mut(|s| s.profiles.remove(&e.player.id));
    });

    let h = here.clone();
    app.before::<ItemUse>(move |e| {
        let Some(what) = kit::mark(&e.item).map(String::from) else { return };
        e.deny_silently();
        let done = match what.as_str() {
            "compass" => menu(&h, &e.player),
            "stats" => show_statistics(&h, &e.player),
            "leave" => {
                out(&e.player);
                Ok(())
            }
            _ => Ok(()),
        };
        if let Err(error) = done {
            error!("{what}: {error}");
        }
    });
    app.before::<ItemDrop>(|e| {
        if kit::mark(&e.item).is_some() {
            e.deny_silently();
        }
    });

    app.on_message("go", |_from, go: Go| {
        matchmaking::send_off(go);
        Ok(())
    });

    let (h, f) = (here.clone(), figures.clone());
    app.every(20, move || {
        matchmaking::fill(&h);
        let (queue, matches) = (matchmaking::queue(), matchmaking::matches());
        f.count(&queue, &matches);
        let full = matches.len() >= h.config.max_arenas;
        for player in server::players() {
            if let Some(place) = queue.iter().position(|w| w.player.id == player.id) {
                tell_waiting(&player, &queue, place, full);
            }
            sidebar(&h, &player, &matches);
        }
    });
    let h = here.clone();
    app.every(40, move || {
        let best = profile::best();
        if SHOWS.with_borrow(|s| s.best != best) {
            figures.rank(&h, &best);
            SHOWS.with_borrow_mut(|s| s.best = best);
        }
    });
    let h = here.clone();
    app.every(200, move || matchmaking::clean_up(&h));

    // When the plugin is loaded anew, players are here already.
    let h = here.clone();
    if !app.in_background() {
        spawn(async move {
            wait(1).await;
            for player in server::players() {
                if !SHOWS.with_borrow(|s| s.profiles.contains_key(&player.id)) {
                    let waits = matchmaking::queue().iter().any(|w| w.player.id == player.id);
                    welcome(&h, &player);
                    if waits {
                        hold_ticket(&player, true);
                    }
                }
            }
        });
    }
    Ok(())
}

/// Everything a player has in the lobby.
fn welcome(here: &Rc<Here>, player: &Player) {
    let profile = profile::load(player.id);
    let level = profile::level(&here.config.exp, profile.exp);
    let mut slots: Vec<Option<Item>> = vec![None; 9];
    let use_it = |text: &str| Text::new(text).append(Text::new(" (use)").gray());
    slots[0] = Some(kit::marked(Item::new("compass").name(use_it("Play").green().bold()).lore([Text::new("Choose a game").gray()]), "compass"));
    slots[4] = Some(kit::marked(Item::new("book").name(use_it("Your statistics").aqua().bold()), "stats"));
    let _ = player.set_gamemode(GameMode::Adventure);
    let _ = player.restore();
    let _ = player.set_inventory(slots);
    let _ = player.set_experience(level.number as i32, level.progress());
    SHOWS.with_borrow_mut(|s| s.profiles.insert(player.id, profile));
    sidebar(here, player, &matchmaking::matches());
}

/// The item that leads out of the queue again.
fn hold_ticket(player: &Player, waits: bool) {
    let name = Text::new("Leave the queue").red().bold().append(Text::new(" (use)").gray());
    let _ = player.set_slot(8, waits.then(|| kit::marked(Item::new("red_dye").name(name), "leave")));
}

/// Into the queue.
pub fn enter(here: &Rc<Here>, player: &Player) {
    if matchmaking::queue().iter().any(|w| w.player.id == player.id) {
        player.tell(Text::new("You are in the queue already").yellow());
        return;
    }
    if let Err(e) = matchmaking::join(player) {
        player.tell(Text::new(e.message).red());
        return;
    }
    hold_ticket(player, true);
    player.sound_at("block.note_block.pling", 1.0, 1.4);
    let queue = matchmaking::queue();
    let count = queue.len();
    let line = Text::new("You are in the queue for ").gray().append(Text::new(GAME).yellow());
    player.tell(line.append(Text::new(format!(" ({}/{PLAYERS})", count.min(PLAYERS))).green()));
    if let Some(place) = queue.iter().position(|w| w.player.id == player.id) {
        tell_waiting(player, &queue, place, false);
    }
    matchmaking::fill(here);
}

/// Out of it. Whether the player was in it.
pub fn out(player: &Player) -> bool {
    let was = matchmaking::leave(player.id);
    hold_ticket(player, false);
    if was {
        player.action_bar(Text::new("You left the queue").red());
        player.sound_at("block.note_block.bass", 1.0, 0.8);
    }
    was
}

fn tell_waiting(player: &Player, queue: &[Waiting], place: usize, full: bool) {
    let seconds = server::now_ms().saturating_sub(queue[place].since) / 1000;
    let line = Text::new("").append(Text::new(GAME).yellow().bold());
    let line = if full {
        line.append(Text::new(format!("  All arenas are taken. You are number {}", place + 1)).gold())
    } else {
        let count = format!("{}/{PLAYERS}", queue.len().min(PLAYERS));
        line.append(Text::new("  Waiting for players ").white()).append(Text::new(count).green())
    };
    player.action_bar(line.append(Text::new(format!("  {}:{:02}", seconds / 60, seconds % 60)).gray()));
}

fn sidebar(here: &Rc<Here>, player: &Player, matches: &[Match]) {
    let line = |name: &str, value: String| Text::new(format!("{name}: ")).white().append(Text::new(value).green());
    let lines = SHOWS.with_borrow(|s| {
        let p = s.profiles.get(&player.id)?;
        let level = profile::level(&here.config.exp, p.exp);
        let playing: usize = matches.iter().map(|m| m.players.len()).sum();
        Some([
            Text::new(""),
            Text::new("Level ").white().append(profile::star(level.number)),
            Text::new(" ").append(profile::bar(level)),
            Text::new(format!(" {}/{} EXP", level.have, level.need)).gray(),
            Text::new(""),
            line("Wins", p.wins.to_string()),
            line("Kills", p.kills.to_string()),
            line("Goals", p.goals.to_string()),
            line("Winstreak", p.streak.to_string()),
            Text::new(""),
            line("Online", server::stats().network_players.to_string()),
            line("Playing", playing.to_string()),
        ])
    });
    if let Some(lines) = lines {
        player.sidebar(Text::new("THE BRIDGE").yellow().bold(), lines);
    }
}

fn menu(here: &Rc<Here>, player: &Player) -> Result<()> {
    let (queue, matches) = (matchmaking::queue(), matchmaking::matches());
    let playing: usize = matches.iter().map(|m| m.players.len()).sum();
    let waits = queue.iter().any(|w| w.player.id == player.id);
    let gray = |text: String| Text::new(text).gray();
    let solo = Item::new("blue_terracotta").glint(waits).name(Text::new(GAME).green().bold()).lore([
        gray("One against one on a bridge".into()),
        gray(format!("Who scores {} goals wins", here.config.goals)),
        Text::new(""),
        gray(format!("Waiting: {}", queue.len())),
        gray(format!("Playing: {playing}")),
        Text::new(""),
        if waits { Text::new("Click to leave the queue").red() } else { Text::new("Click to play").yellow() },
    ]);
    let running = matches.iter().filter(|m| m.stage == Stage::Running).count();
    let eye = Item::new("ender_eye").name(Text::new("Watch a match").aqua().bold()).lore([gray(format!("{running} going on"))]);
    let book = Item::new("book").name(Text::new("Your statistics").aqua().bold());
    let (h, w, s) = (here.clone(), here.clone(), here.clone());
    Menu::new("Play")
        .rows(3)
        .button(11, eye, move |click| watch(&w, &click.player))
        .button(13, solo, move |click| {
            click.menu.close();
            if !out(&click.player) {
                enter(&h, &click.player);
            }
        })
        .button(15, book, move |click| {
            let _ = show_statistics(&s, &click.player);
        })
        .show(player)
        .map(|_| ())
}

/// A menu of the matches that go on.
pub fn watch(here: &Rc<Here>, player: &Player) {
    let running: Vec<Match> = matchmaking::matches().into_iter().filter(|m| m.stage == Stage::Running).take(54).collect();
    if running.is_empty() {
        player.tell(Text::new("Nobody plays right now").yellow());
        return;
    }
    let mut menu = Menu::new("Watch a match").rows(running.len().div_ceil(9) as u8);
    for (i, m) in running.iter().enumerate() {
        let names: Vec<&str> = m.players.iter().map(|p| p.name.as_str()).collect();
        let score = Team::Red.paint(m.score[0].to_string()).append(Text::new(" - ").gray()).append(Team::Blue.paint(m.score[1].to_string()));
        let map = here.config.map(&m.map).map_or(m.map.as_str(), |map| &map.name);
        let sign = Item::new("ender_eye").name(Text::new(names.join(" vs. ")).green()).lore([score, Text::new(map).gray()]);
        let to = format!("{}/{}", here.config.arenas, m.arena);
        menu = menu.button(i as u16, sign, move |click| {
            click.menu.close();
            out(&click.player);
            let (player, to) = (click.player.clone(), to.clone());
            spawn(async move {
                if let Err(why) = player.transfer(&to).await {
                    player.tell(Text::new(why.to_string()).red());
                }
            });
        });
    }
    if let Err(e) = menu.show(player) {
        error!("The menu did not open: {e}");
    }
}

/// Lines about a player, for the chat and for the menu.
pub fn statistics(here: &Rc<Here>, who: &Player) -> Vec<Text> {
    let p = profile::load(who.id);
    let level = profile::level(&here.config.exp, p.exp);
    let line = |name: &str, value: String| Text::new(format!("{name}: ")).gray().append(Text::new(value).white());
    let ratio = |a: u32, b: u32| format!("{:.2}", f64::from(a) / f64::from(b.max(1)));
    vec![
        profile::star(level.number).append(Text::new(format!(" {}", who.name)).white()),
        profile::bar(level).append(Text::new(format!(" {}/{} EXP", level.have, level.need)).gray()),
        line("Wins", format!("{} ({} lost, {} drawn)", p.wins, p.losses, p.draws)),
        line("Win/loss", ratio(p.wins, p.losses)),
        line("Kills", format!("{} ({} deaths)", p.kills, p.deaths)),
        line("Kill/death", ratio(p.kills, p.deaths)),
        line("Goals", p.goals.to_string()),
        line("Winstreak", format!("{} (best: {})", p.streak, p.best_streak)),
    ]
}

fn show_statistics(here: &Rc<Here>, player: &Player) -> Result<()> {
    let mut lines = statistics(here, player);
    let rest = lines.split_off(1);
    let own = Item::new("book").name(lines.remove(0)).lore(rest);
    let reward = |what: &str, exp: u64| Text::new(format!("{what}: ")).gray().append(Text::new(format!("+{exp} EXP")).aqua());
    let exp = &here.config.exp;
    let how = Item::new("experience_bottle").name(Text::new("How to get experience").green()).lore([
        reward("Win", exp.win),
        reward("Goal", exp.goal),
        reward("Kill", exp.kill),
        reward("Play to the end", exp.loss),
    ]);
    Menu::new("Your statistics").rows(3).item(12, own).item(14, how).show(player).map(|_| ())
}

/// What stands around in the lobby.
struct Figures {
    npc: Option<Shown<Npc>>,
    board: Option<Shown<Hologram>>,
}

/// Title, unit and list of each page of the leaderboard.
const PAGES: [&str; 4] = ["Levels", "Wins", "Kills", "Winstreaks"];

impl Figures {
    fn show(here: &Rc<Here>) -> Result<Self> {
        let places = &here.config.places;
        let npc = match places.npc {
            None => None,
            Some(at) => {
                let armor = |part: &str, team: Team| Item::new(format!("leather_{part}")).component("dyed_color", team.dye().to_string());
                let npc = Npc::player()
                    .line(format!("&e&l{GAME}"))
                    .line("&7{waiting} waiting, {playing} playing")
                    .line("&a&lCLICK TO PLAY")
                    .value("waiting", "0")
                    .value("playing", "0")
                    .equip(EquipmentSlot::MainHand, Item::new("iron_sword"))
                    .equip(EquipmentSlot::OffHand, Item::new("blue_terracotta"))
                    .equip(EquipmentSlot::Chest, armor("chestplate", Team::Red))
                    .equip(EquipmentSlot::Legs, armor("leggings", Team::Blue))
                    .equip(EquipmentSlot::Feet, armor("boots", Team::Red));
                let h = here.clone();
                Some(npc.show(places.position(at))?.on_click(move |c| {
                    if !matchmaking::queue().iter().any(|w| w.player.id == c.player.id) {
                        enter(&h, &c.player);
                    }
                }))
            }
        };
        if let Some(at) = places.guide {
            let c = &here.config;
            Hologram::new()
                .line("<gradient:#ff5555:#5c8dff>&lHOW TO PLAY</gradient>")
                .line("")
                .line("&fCross the bridge and jump into")
                .line("&fthe &egoal &fof the other player")
                .line(format!("&fWho scores &e{} times &fwins", c.goals))
                .line("")
                .line("&7Your &6golden apples &7heal you completely")
                .line(format!("&7Your bow can shoot every &6{:.1} seconds", f64::from(c.bow_cooldown) / 20.0))
                .line("&7Put your hotbar in order once: it stays")
                .line("")
                .line("&aTake the compass, or type /play")
                .show(places.position(at))?;
        }
        let board = match places.leaderboard {
            None => None,
            Some(at) => {
                let board = Self::board(here, &profile::best()).show(places.position(at))?;
                Some(board.on_click(|c| {
                    c.shown.turn_page(&c.player, c.page % PAGES.len() as u32 + 1);
                    c.player.sound_at("ui.button.click", 0.5, 1.2);
                }))
            }
        };
        Ok(Self { npc, board })
    }

    fn board(here: &Rc<Here>, best: &Best) -> Hologram {
        let mut board = Hologram::new();
        let lists = [&best.exp, &best.wins, &best.kills, &best.streaks];
        for (i, (title, list)) in PAGES.iter().zip(lists).enumerate() {
            if i > 0 {
                board = board.page();
            }
            board = board.line("<gradient:#ffdd55:#ff8844>&lLEADERBOARD</gradient>").line(format!("&7{title}")).line("");
            for place in 0..10 {
                board = board.line(Self::line(here, i, place, list.get(place)));
            }
            let dots: String = (0..PAGES.len()).map(|n| if n == i { "&e●" } else { "&8●" }).collect();
            board = board.line("").line(dots).line("&aClick for more");
        }
        board
    }

    fn line(here: &Rc<Here>, page: usize, place: usize, who: Option<&Place>) -> String {
        let color = ["&6", "&f", "&c"].get(place).unwrap_or(&"&7");
        let Some(who) = who else { return format!("{color}{}. &8–", place + 1) };
        let value = if page == 0 {
            format!("{}✫", profile::level(&here.config.exp, who.value).number)
        } else {
            who.value.to_string()
        };
        format!("{color}{}. &f{} &7- &e{value}", place + 1, Line::escape(&who.name))
    }

    fn rank(&self, here: &Rc<Here>, best: &Best) {
        if let Some(e) = self.board.and_then(|b| b.change(&Self::board(here, best)).err()) {
            error!("The leaderboard: {e}");
        }
    }

    fn count(&self, queue: &[Waiting], matches: &[Match]) {
        if let Some(npc) = &self.npc {
            npc.set("waiting", queue.len().to_string());
            npc.set("playing", matches.iter().map(|m| m.players.len()).sum::<usize>().to_string());
        }
    }
}
