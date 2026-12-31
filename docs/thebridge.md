# The Bridge

Two players, two islands, and a bridge one block wide between them. Whoever jumps into the goal of the other one five times wins. This is the whole minigame as a Network that is ready to start: a lobby with a queue, an arena for every match, levels, and a leaderboard. One plugin does all of it, and its [source](../plugins/thebridge/src/lib.rs) is a good start for a game of your own. A second plugin, [auth](auth.md), asks everybody for a password first.

![Skyreach, one of the two maps](thebridge.png)

## Set it up

1. From the [releases](https://github.com/matyas-toth/atomicmc/releases), download the server for your system and `atomicserver-<version>-thebridge.zip`.
2. Unpack the zip into a new folder and put the server next to `network.toml`.
3. Start the server there. On Linux, run `chmod +x` on it first.
4. In Minecraft Java 1.21.8, choose **Multiplayer → Direct Connection** and enter `127.0.0.1`.
5. Type `/register <password> <password>`. The next time it is `/login <password>`.

From source, `python tools/example_network.py --example thebridge my-bridge` builds the plugins and makes the same folder. Then run `cargo run --release -p atomic-server -- --root my-bridge`.

A match needs two players. To look at the maps alone, type `op YourName` into the console and `/bridge test skyreach` in the game. Such a match counts for nothing.

## Play

1. Take the compass and click **The Bridge Solo**, click the figure in the gate, or type `/play`. The line above your hotbar shows how many are waiting. The queue is one for the whole Network, however many lobbies there are.
2. When a second player comes, the server makes an arena and brings you both there. You start in glass cages, which open after five seconds.
3. Cross the bridge and jump into the goal of the other island. Then both of you are back in the cages. **What was built and broken stays**, so the way gets harder with every round.
4. Who has five goals wins. After fifteen minutes, whoever has more does. Leaving means losing.
5. Take the emerald to play again, or the bed to go back.

| You have | |
| --- | --- |
| Iron sword | Hits without a pause, as before Minecraft 1.9 |
| Bow and arrow | Shoots again after 3.5 seconds |
| Diamond pickaxe | For terracotta, the only thing that can be broken |
| 128 blocks of terracotta | Can be placed between the islands, not at the goals |
| 8 golden apples | Each one heals you completely |

- Nobody falls to death on the ground, and nobody has to eat. Who dies or falls into the void is back on their island at once, with everything as new.
- Who hit you within the last ten seconds gets the kill when you fall.
- Put your hotbar in order once. It stays that way after each death, and in all later matches.

| Command | |
| --- | --- |
| `/play` | Into the queue, from wherever you are |
| `/leave` | Out of the queue, or back to the lobby |
| `/bridge stats [player]` | Level, wins, kills and the rest |
| `/bridge top` | The best players |
| `/bridge watch` | Look at a match. `/instance bridge` leads to the latest one |
| `/bridge test [map]` | A match alone, for those with the permission `thebridge.admin` |

### Levels

A win is worth 100 EXP, a goal 15, a kill 5, and playing to the end without winning 25. Level *n* takes `100 × n^1.35` to the next one: 100, 255, 440, 650, 880 … 2,240 at level 10, and 5,710 at level 20. So the first win is a level, and the twentieth takes about thirty of them.

## Make it yours

Everything is in `network.toml`, with a comment. `network reload` takes changes over while people play; matches that are going on begin another round then, with the same score, goals and kills. Those that have ended just now send everybody back at once.

| Setting | Default | |
| --- | --- | --- |
| `goals`, `minutes`, `countdown` | `5`, `15`, `5` | The rules of a match. `countdown` is in seconds |
| `blocks`, `golden_apples` | `128`, `8` | At most 256 and 64 |
| `bow_cooldown` | `70` | In ticks; 20 are a second |
| `fast_hits` | `true` | `false` brings back the pause between two hits |
| `max_arenas` | `50` | Matches at the same time. The next ones wait, and see their place |
| `chat` | `true` | Levels in the chat. With `false`, [`chat_format`](chat-and-tab.md) counts |
| `lobby`, `arenas` | `"lobby"`, `"bridge"` | The two Services |
| `[...exp]` | | What `win`, `draw`, `loss`, `goal` and `kill` are worth, `first_level` and `growth` |
| `[...places]` | | Where the figure, the leaderboard and the guide stand in the lobby, and its spawn |
| `[[...maps]]` | | The maps, which take turns |

**More lobbies.** Copy `services/lobby/instances/main` to `services/lobby/instances/second`, remove the `storage_id` line from the copy, and write `routing = "fewest_players"` into `services/lobby/service.toml` instead of its two lines. Players of all lobbies meet in the same queue.

**Another map.** Build it with two islands and a bridge of `red_terracotta`, `blue_terracotta` and `white_terracotta`, which are the only blocks players can break. Then:

1. Make a World of it, for example with [`/world schematic`](worlds.md#from-a-schematic), and let everybody leave it.
2. Copy `templates/skyreach` to `templates/<name>`, and put your `overworld.map` into its `worlds/arena`.
3. Add a `[[plugin.thebridge.config.maps]]` with the places: the two spawns and cages, the boxes of the goals, where people may `build`, and the height below which they die. Set `spawn` in `instance.toml` and `world.toml` as well.
4. Type `network reload`, then `/bridge test <name>` as an admin.

The maps that come with it are made by [a script](../tools/thebridge_maps.py), so you can also change that and run it again: `python tools/thebridge_maps.py --server <path of atomic-server>`.

## Before you open it to others

As for [every Network](example-network.md#before-you-open-it-to-others): set `bind = "0.0.0.0:25565"`, and leave `metrics_bind` alone. Then decide who may come:

- **Only people who bought the game.** Set `online_mode = true`. Nobody needs a password then: write `plugins = ["thebridge"]` and `entry_service = "lobby"`, and remove `[plugin.auth.config]` with what is below it.
- **Everybody.** Leave `online_mode = false`. [auth](auth.md) makes sure that a name belongs to whoever registered it first. Register your own before you give it a rank with `op`.

## How it works

For those who want to write a game like this. The plugin is installed on the Network, so each lobby and each arena runs a copy of it, and what a copy does depends on where it is.

```text
lobby/main ─┐                      ┌─ bridge/solo-1 ─┐
            ├─ queue in memory ────┤                 ├─ lobby
lobby/two  ─┘   two players        └─ bridge/solo-2 ─┘
                make an arena          one match each,
                out of a Template      then it is retired
```

| Part | What it shows |
| --- | --- |
| [`matchmaking.rs`](../plugins/thebridge/src/matchmaking.rs) | The queue is a list in [`memory`](sdk/reference.md#memory). Every lobby tries to take two players out of it in a transaction, so only one succeeds. That one writes down the match, [makes the Instance](sdk/reference.md#instances-made-by-plugins), and asks the other lobbies with a message to send their players |
| [`arena.rs`](../plugins/thebridge/src/arena.rs) | A match is a small state machine: gathering, caged, playing, over. Goals and the void are [zones](sdk/reference.md#zones), so nobody is asked for their position. A death is [denied](sdk/reference.md#before), and the player is back in the next tick |
| [`lobby.rs`](../plugins/thebridge/src/lobby.rs) | Menus, the sidebar, an NPC, and a hologram with pages |
| [`profile.rs`](../plugins/thebridge/src/profile.rs) | One transaction writes down a match for both players and keeps the ten best, so that no leaderboard ever has to look at all players |
| [`kit.rs`](../plugins/thebridge/src/kit.rs) | A kit in one call, in the order the player likes |

What it has to deal with, and what a game of yours will meet as well:

- **Somebody loses the connection in the queue.** They leave it with `PlayerLeave`. Before a match is made, everybody in it is looked up once more.
- **Somebody never arrives in the arena.** After twelve seconds, the other one is back in the queue.
- **Both are gone.** The arena retires itself. If its copy ended before it could do that, a lobby notices within half a minute.
- **The server stops in the middle of it.** The arenas and the memory are gone together, so there is nothing to clean up. Levels are in the storage.
- **The plugin is reloaded or crashes.** The score is in the memory, with the goals and kills of both, so the match goes on with another round. The memory also says when it is over, and that is written there before anybody gets their EXP, so nobody gets it twice.

[`plugins/tests/tests/thebridge.rs`](../plugins/tests/tests/thebridge.rs) plays all of this on the real server, with players who walk, fight, shoot, eat and score.

There are no parties, and no matches of two against two yet.
