//! Stops players who fly or speed with a cheating client but stay below the limits of the game itself. The server says
//! how far each movement goes beyond what a player can do; this decides what comes of it.
//!
//! It only knows about movement. Reach, automatic fighting and seeing through walls are not covered.

use atomic_sdk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

const BYPASS: &str = "anticheat.bypass";
const ALERTS: &str = "anticheat.alerts";

/// Milliseconds after which being caught counts again, and after which it is forgotten.
const AGAIN: u64 = 1_000;
const FORGOTTEN: u64 = 60_000;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    /// Blocks a player may be off, added up, before something happens. Less is stricter.
    tolerance: f64,
    /// Put them back to where they last stood. Without it they are only reported.
    pull_back: bool,
    /// Kick who is caught in this many different seconds of a minute. 0 never does.
    kick_after: usize,
    /// Tell everybody with the permission `anticheat.alerts`.
    alerts: bool,
    /// Seconds between two reports of the same check about the same player.
    report_every: f64,
    /// Leave those with the permission `anticheat.bypass` alone. Admins have it, so switch this off to try the plugin.
    bypass: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { tolerance: 1.0, pull_back: true, kick_after: 0, alerts: true, report_every: 2.0, bypass: true }
    }
}

/// What each check is called, and what a player does that fails it. The letter tells the kinds apart.
fn check(what: Impossible) -> (&'static str, &'static str) {
    match what {
        Impossible::RunsTooFast => ("Speed A", "runs faster than possible"),
        Impossible::LeapsTooFar => ("Speed B", "moves faster through the air than possible"),
        Impossible::SwimsTooFast => ("Speed C", "swims faster than possible"),
        Impossible::Rises => ("Fly A", "goes up in the air"),
        Impossible::Hovers => ("Fly B", "stays in the air instead of falling"),
        Impossible::Hangs => ("Fly C", "stays in the air and hardly says anything"),
        Impossible::GlidesTooFast => ("Elytra A", "glides faster than possible"),
        Impossible::JumpsTooHigh => ("Jump A", "jumps higher than possible"),
        Impossible::Climbs => ("Spider A", "climbs a wall that has nothing to climb"),
        Impossible::WalksOnLiquid => ("Jesus A", "walks on water or lava"),
        Impossible::ClaimsGround => ("NoFall A", "claims to stand while falling"),
        Impossible::TooOften => ("Timer A", "moves more often than time passes for"),
        Impossible::RidesTooFast => ("Vehicle A", "rides faster than possible"),
        Impossible::RideFlies => ("Vehicle B", "flies with what they ride"),
    }
}

/// What somebody did lately.
#[derive(Default)]
struct Record {
    /// The seconds they were caught in
    caught: Vec<u64>,
    /// For each check, how often they failed it, when last, and when that was last said
    failed: HashMap<Impossible, (u32, u64, Option<u64>)>,
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    if !(0.5..=50.0).contains(&config.tolerance) {
        return Err(Error::failed("tolerance has to be between 0.5 and 50"));
    }
    if !(0.0..=3600.0).contains(&config.report_every) {
        return Err(Error::failed("report_every has to be between 0 and 3600"));
    }
    let quiet = (config.report_every * 1000.0) as u64;
    app.permission(BYPASS, "Move in ways the anti-cheat stops", Access::Granted);
    app.permission(ALERTS, "Hear whom the anti-cheat catches", Access::Granted);

    let records: RefCell<HashMap<PlayerId, Record>> = RefCell::default();
    app.before::<ImpossibleMove>(move |e| {
        if e.total <= config.tolerance || config.bypass && e.player.has(BYPASS) {
            return;
        }
        let now = server::now_ms();
        let mut records = records.borrow_mut();
        records.retain(|_, r| r.caught.last().is_some_and(|at| now - at < FORGOTTEN));
        let record = records.entry(e.player.id).or_default();
        record.caught.retain(|at| now - at < FORGOTTEN);
        if record.caught.last().is_none_or(|at| now - at >= AGAIN) {
            record.caught.push(now);
        }
        let kick = config.kick_after > 0 && record.caught.len() >= config.kick_after;
        let (times, last, told) = record.failed.entry(e.what).or_default();
        *times = if now - *last < FORGOTTEN { *times + 1 } else { 1 };
        *last = now;
        if kick || told.is_none_or(|at| now - at >= quiet) {
            *told = Some(now);
            report(e, *times, kick, config.alerts);
        }
        if kick {
            records.remove(&e.player.id);
            let _ = e.player.kick("You moved in ways that are not possible here");
        }
        if kick || config.pull_back {
            e.deny_silently();
        }
    });
    Ok(())
}

fn report(e: &ImpossibleMove, times: u32, kicked: bool, alerts: bool) {
    let (name, does) = check(e.what);
    let player = &e.player.name;
    let Position { x, y, z, .. } = e.from;
    let [dx, dy, dz] = [e.to.x - x, e.to.y - y, e.to.z - z];
    let mut details = vec![
        format!("Moved: {dx:.2} {dy:.2} {dz:.2}"),
        format!("At: {x:.1} {y:.1} {z:.1}"),
        if e.what == Impossible::ClaimsGround { format!("Fallen: {:.1} blocks", e.total) } else { format!("Off: {:.2} blocks, {:.2} in total", e.beyond, e.total) },
    ];
    if let Some(v) = &e.vehicle {
        details.push(format!("On: {}", v.kind.trim_start_matches("minecraft:")));
    }
    if let Ok(info) = e.player.info() {
        details.push(format!("Ping: {} ms", info.ping_ms));
    }
    let end = if kicked { ", and was kicked" } else { "" };
    warn!("{player} failed {name} x{times}{end}: {does}. {}", details.join(", "));
    if alerts {
        let line = Text::new("[Anticheat] ")
            .dark_red()
            .append(Text::new(player).yellow())
            .append(Text::new(" failed ").gray())
            .append(Text::new(name).red())
            .append(Text::new(format!(" x{times}")).gold())
            .append(Text::new(format!(": {does}{end}")).gray())
            .on_hover(Text::new(details.join("\n")).gray())
            .on_click_suggest(format!("/tp {player}"));
        for player in server::players().iter().filter(|p| p.has(ALERTS)) {
            player.tell(line.clone());
        }
    }
}

atomic_sdk::plugin!(setup);
