# The example Network

A lobby and a Survival server behind one address. Players arrive in the lobby, choose Survival with a compass, and find a protected spawn, a shop and a scoreboard there. Their money follows them. It takes about five minutes to set up, and is meant to be changed.

## Set it up

1. From the [releases](https://github.com/matyas-toth/atomicmc/releases), download the server for your system and `atomicserver-<version>-example-network.zip`.
2. Unpack the zip into a new folder and put the server next to `network.toml`:

   ```text
   my-network/
   ├── atomicserver-...            the server
   ├── network.toml
   ├── plugins/                    five .wasm files
   └── services/
       ├── lobby/
       └── survival/
   ```

3. Start the server there. On Linux, run `chmod +x` on it first.
4. Type `op YourName` into its console, with the name you play with.
5. In Minecraft Java 1.21.8, choose **Multiplayer → Direct Connection** and enter `127.0.0.1`.

From source, `python tools/example_network.py my-network` builds the plugins and makes the same folder. Then run `cargo run --release -p atomic-server -- --root my-network`.

## Look around

1. You are in the lobby with a compass in your hand's reach. Take it and press the use button.
2. Click **Survival**. The first time takes a few seconds, because the world is made.
3. Try to break the ground: *The spawn is protected.* As an admin you may; run `deop YourName` in the console to see it like everybody else.
4. Type `/shop` and buy something. The scoreboard shows what is left of your 100.
5. Go back with `/instance lobby`. `/balance` still knows how much you have.
6. Stop the server with `stop`, start it again, and look once more.

## Make it yours

**Names and texts.** The message in the list of servers is `motd` in `network.toml`. The scoreboard is there, too. The compass is in `services/lobby/instances/main/instance.toml`, the shop and the spawn in `services/survival/instances/main/instance.toml`. Type `network reload` after a change, and it is there while everybody keeps playing. `network reload --preview` only says what would change.

**A lobby of your own.** Build in the lobby as an admin; everybody else is in adventure mode there. Or let the server make one of a building: put it into `schematics`, then type `/world schematic castle castle.schem`, `/world tp castle` and, where players should appear, `/setspawn`. [Worlds](worlds.md) has more about that. A guide who sends players on is an [NPC](npcs.md), and a welcome in the air a [hologram](holograms.md).

**Staff.** Somebody who may build at the spawn and nothing else:

```text
rank create builder
perm rank allow builder spawn_protection.bypass
rank grant Alice builder --service survival
```

[Ranks and permissions](permissions.md) has the rest.

**Another Survival server.** Copy `services/survival` to `services/hardcore` and remove the `storage_id` line from the copied `instance.toml`, so that it gets worlds of its own. Then let the compass know, in the `instance.toml` of the lobby:

```toml
[plugin.lobby-compass]
transfers = ["survival", "hardcore"]

[[plugin.lobby-compass.config.destinations]]
to = "hardcore"
name = "Hardcore"
item = "wither_skeleton_skull"
```

`network reload` opens it. [Changing a server while it runs](reload.md) has more about that.

**Your own plugins.** `atomic-server plugin new my-plugin`, then follow the [tutorial](sdk/tutorial.md).

## Before you open it to others

- Set `online_mode = true` in `network.toml`. Without it, anybody can join under any name, yours included.
- Set `bind = "0.0.0.0:25565"`, and open the port in your firewall and router.
- Leave `metrics_bind` at `127.0.0.1`.
- Back up the whole folder while the server is stopped.
