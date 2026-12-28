//! A sidebar with a layout of its own for each Service or Instance. Everything that takes time (asking for balances,
//! putting the lines together) happens in a background job that works on a snapshot. The game only hands the finished
//! lines to the players. While a refresh is late, the last sidebar stays where it is.

use atomic_sdk::prelude::*;
use atomic_sdk::fail;
use economy_api::{BALANCES, money};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    /// Ticks between two refreshes.
    refresh: u32,
    /// By Service (`survival`) or Instance (`survival/main`). Where there is none, there is no sidebar.
    layouts: BTreeMap<String, Layout>,
    /// Makes every refresh take this much longer, to see that the game does not mind.
    delay_ms: u64,
}

/// Lines may have {player}, {rank}, {balance}, {online}, {max}, {network}, {tps}, {mspt}, {instance} and {ping}.
#[derive(Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Layout {
    title: String,
    color: Option<String>,
    lines: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { refresh: 20, layouts: BTreeMap::new(), delay_ms: 0 }
    }
}

#[derive(Serialize, Deserialize)]
struct Finished {
    player: Player,
    title: Text,
    lines: Vec<Text>,
}

/// Runs in the background.
fn render(layout: &Layout) -> Result<Vec<Finished>> {
    let Snapshot { instance, stats, players } = server::snapshot()?;
    let wants_money = layout.lines.iter().any(|l| l.contains("{balance}"));
    let balances = if wants_money { BALANCES.call(&players.iter().map(|p| p.id).collect()).ok() } else { None };
    let title = Text::new(&layout.title).color(layout.color.as_deref().unwrap_or("gold")).bold();
    let finish = |(i, p): (usize, PlayerInfo)| {
        let balance = balances.as_ref().and_then(|b| b.get(i)).map_or("–".into(), |b| money(*b));
        let line = |line: &String| {
            let line = line
                .replace("{player}", &p.name)
                .replace("{rank}", &p.rank.name)
                .replace("{balance}", &balance)
                .replace("{online}", &stats.players.to_string())
                .replace("{max}", &stats.max_players.to_string())
                .replace("{network}", &stats.network_players.to_string())
                .replace("{tps}", &format!("{:.1}", stats.tps))
                .replace("{mspt}", &format!("{:.1}", stats.mspt))
                .replace("{instance}", &instance.address())
                .replace("{ping}", &p.ping_ms.to_string());
            Text::new(line)
        };
        Finished {
            player: Player { id: p.id, name: p.name.clone() },
            title: title.clone(),
            lines: layout.lines.iter().map(line).collect(),
        }
    };
    Ok(players.into_iter().enumerate().map(finish).collect())
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    if let Some((name, _)) = config.layouts.iter().find(|l| l.1.lines.len() > 15) {
        return fail(format!("layouts.{name}: the sidebar has at most 15 lines"));
    }
    let here = app.instance();
    let layout = config.layouts.get(&here.address()).or_else(|| config.layouts.get(&here.service)).cloned();

    let ours = layout.clone().unwrap_or_default();
    let delay = config.delay_ms;
    let job = app.job("render", move |()| {
        server::sleep_ms(delay);
        render(&ours)
    });
    if layout.is_none() {
        return Ok(());
    }

    // One refresh at a time. If one is late, the next ones wait for it.
    let busy = Rc::new(Cell::new(false));
    app.every(config.refresh, move || {
        if busy.get() || server::players().is_empty() {
            return;
        }
        busy.set(true);
        let (job, busy) = (job.clone(), busy.clone());
        spawn(async move {
            match job.run(()).await {
                Ok(all) => all.into_iter().for_each(|f| f.player.sidebar(f.title, f.lines)),
                Err(e) => warn!("The sidebar was not refreshed: {e}"),
            }
            busy.set(false);
        });
    });
    Ok(())
}

atomic_sdk::plugin!(setup);
