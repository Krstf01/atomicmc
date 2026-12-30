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
/// Milliseconds between two alerts about the same player.
const QUIET: u64 = 10_000;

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
    /// Leave those with the permission `anticheat.bypass` alone. Admins have it, so switch this off to try the plugin.
    bypass: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { tolerance: 1.0, pull_back: true, kick_after: 0, alerts: true, bypass: true }
    }
}

/// When somebody was caught lately, and when that was last said.
#[derive(Default)]
struct Record {
    caught: Vec<u64>,
    told: Option<u64>,
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    if !(0.5..=50.0).contains(&config.tolerance) {
        return Err(Error::failed("tolerance has to be between 0.5 and 50"));
    }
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
        if kick || record.told.is_none_or(|at| now - at >= QUIET) {
            record.told = Some(now);
            report(e, kick, config.alerts);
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

fn report(e: &ImpossibleMove, kicked: bool, alerts: bool) {
    let Position { x, y, z, .. } = e.from;
    let [dx, dy, dz] = [e.to.x - x, e.to.y - y, e.to.z - z];
    let on = e.vehicle.as_ref().map(|v| format!(" on a {}", v.kind.trim_start_matches("minecraft:"))).unwrap_or_default();
    let what = if e.too_often { "more often than time passes" } else { "in a way players cannot" };
    let end = if kicked { ", and was kicked" } else { "" };
    let line = format!("{}{on} moved {what}: {dx:.2} {dy:.2} {dz:.2} at {x:.0} {y:.0} {z:.0}{end}", e.player.name);
    warn!("{line}");
    if alerts {
        for player in server::players().iter().filter(|p| p.has(ALERTS)) {
            player.tell(Text::new(&line).yellow());
        }
    }
}

atomic_sdk::plugin!(setup);
