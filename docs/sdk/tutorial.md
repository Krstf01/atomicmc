# Tutorial: your first plugin

In about twenty minutes you build a plugin that rewards miners, try it in the game, and test it. You need [Rust](https://rustup.rs), Minecraft Java 1.21.8, and `atomic-server` from the [releases](https://github.com/matyas-toth/atomicmc/releases) in your `PATH`.

Plugins are WebAssembly, which Rust can build once you add the target:

```sh
rustup target add wasm32-unknown-unknown
```

## 1. Create it

```sh
atomic-server plugin new miner-rewards
cd miner-rewards
```

The folder has a working plugin in `src/lib.rs`, a test in `tests/play.rs`, and an `AGENTS.md` for coding agents. Replace `src/lib.rs` with this:

```rust
//! Pays miners in emeralds.

use atomic_sdk::prelude::*;

fn setup(app: &mut App) -> Result<()> {
    app.after::<BlockBreak>(|e| {
        if e.block.is("diamond_ore") || e.block.is("deepslate_diamond_ore") {
            let _ = e.player.give(Item::new("emerald"));
            e.player.action_bar(Text::new("+1 emerald").green());
        }
    });
    Ok(())
}

atomic_sdk::plugin!(setup);
```

`setup` says what the plugin wants to hear. `after` handlers run once something has happened; `before` handlers can stop it.

## 2. Try it

Start a server in an empty folder once, so that it writes its files, and stop it again with `stop`. Then build the plugin into its `plugins` folder:

```sh
atomic-server plugin build --to ../my-server/plugins
```

Enable it at the top of `my-server/server.toml`:

```toml
plugins = ["miner-rewards"]
```

Start the server so that it loads plugins again whenever they change:

```sh
atomic-server --root ../my-server --watch-plugins
```

Type `op YourName` into its console, join `127.0.0.1`, and run `/setblock ~ ~ ~2 diamond_ore`. Break it in survival mode. An emerald appears.

Leave the game open. Change `+1 emerald` to something else, build again with the same command, and break another block. The new text is there without a reconnect.

## 3. Let the owner decide

Which blocks pay how much is up to the owner of the server. Read it from the configuration:

```rust
use atomic_sdk::prelude::*;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Config {
    /// Emeralds for each kind of block.
    rewards: BTreeMap<String, u32>,
}

impl Default for Config {
    fn default() -> Self {
        Self { rewards: [("diamond_ore".into(), 1), ("deepslate_diamond_ore".into(), 1)].into() }
    }
}

fn setup(app: &mut App) -> Result<()> {
    let config: Config = app.config()?;
    app.after::<BlockBreak>(move |e| {
        let Some((_, &emeralds)) = config.rewards.iter().find(|(block, _)| e.block.is(block)) else { return };
        let _ = e.player.give(Item::new("emerald").count(emeralds));
        e.player.action_bar(Text::new(format!("+{emeralds} emeralds")).green());
    });
    Ok(())
}

atomic_sdk::plugin!(setup);
```

```toml
[plugin.miner-rewards.config.rewards]
diamond_ore = 3
ancient_debris = 10
```

After a change to the configuration, type `plugins reload` in the console. Make a typo such as `rewrds` and do it again: the server names the mistake and keeps the plugin that runs.

## 4. Close the loophole

Players can place a diamond ore with Silk Touch and break it again. Remember where players place blocks, and do not pay for those. This has to last, so it goes into storage:

```rust,setup
fn key(world: World, dimension: Dimension, pos: BlockPos) -> String {
    format!("placed/{world}/{dimension:?}/{}/{}/{}", pos.x, pos.y, pos.z)
}

app.after::<BlockPlace>(|e| {
    if e.block.is("diamond_ore") {
        let _ = storage::set(&key(e.world, e.dimension, e.pos), &true);
    }
});
app.after::<BlockBreak>(|e| {
    if !e.block.is("diamond_ore") {
        return;
    }
    let key = key(e.world, e.dimension, e.pos);
    if storage::get::<bool>(&key).ok().flatten().is_some() {
        let _ = storage::remove(&key);
        return;
    }
    let _ = e.player.give(Item::new("emerald"));
});
```

Memory would not do: an Instance falls asleep when the last player leaves, and the plugin starts from scratch when somebody comes back.

## 5. Add a command

```rust,setup
app.permission("miner.stats.others", "See what others have mined", Access::Granted);

app.after::<BlockBreak>(|e| {
    let result = storage::transaction(|tx| {
        let key = format!("mined/{}", e.player.id);
        let mined: u64 = tx.get(&key)?.unwrap_or(0);
        tx.set(&key, &(mined + 1))
    });
    if let Err(error) = result {
        error!("Could not count a block: {error}");
    }
});

app.command("mined").about("How many blocks somebody mined").arg(arg::known_player("player").optional()).run(|cx, (other,)| {
    let who = other.unwrap_or(cx.player.clone());
    if who.id != cx.player.id && !cx.player.has("miner.stats.others") {
        return atomic_sdk::fail("You can only see your own");
    }
    let mined: u64 = storage::get(&format!("mined/{}", who.id))?.unwrap_or(0);
    cx.reply(format!("{} mined {mined} blocks", who.name));
    Ok(())
});
```

The transaction makes sure that no block is lost when two Instances count at once. The error of the command goes to the player in red.

## 6. Test it

`tests/play.rs` plays on the real server, without a window. Players log in over the network like the game does, and time passes when the test says so.

```rust,test
use atomic_test::{Plugin, TestServer};
use serde_json::json;

#[test]
fn miners_are_paid() {
    let plugin = Plugin::this().config(json!({ "rewards": { "diamond_ore": 3 } }));
    let server = TestServer::new().instance("survival/main").plugin(plugin).start();
    let alice = server.join("Alice");
    let ore = alice.state().position.block().offset(1, 0, 0);
    server.run("survival/main", &format!("setblock {ore} diamond_ore"));
    server.run("survival/main", "gamemode creative Alice");

    alice.break_block(ore);

    alice.expect("+3 emeralds");
    assert_eq!(alice.state().count("emerald"), 3);
}
```

```sh
ATOMIC_SERVER=/path/to/atomic-server cargo test
```

On Windows PowerShell: `$env:ATOMIC_SERVER = "C:\path\to\atomic-server.exe"; cargo test`.

## Where to go from here

- The [reference](reference.md) has everything, in one file.
- [Recipes](recipes.md) has short answers to common wishes.
- The [reference plugins](../../plugins) are small, complete and tested: a wallet, a shop, spawn protection, a lobby compass, a scoreboard, a profiler and a TPS bar.
- [Testing](testing.md) shows what else tests can do.
