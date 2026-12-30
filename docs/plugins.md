# Running plugins

For owners of a server. To write plugins, see the [SDK](sdk/README.md).

A plugin is a single `.wasm` file. It runs on every system without a rebuild, only reaches what you allow, and cannot take the server down when it crashes.

## Install one

1. Put the file into a `plugins` folder.
2. Add its name, without `.wasm`, to `plugins = [...]` in the configuration file of the place where it should run.
3. Start the server, or type `plugins load <plugin>` into the console.

A file that is not in a list does nothing.

| Configuration file | Runs in |
| --- | --- |
| `network.toml` | every Instance |
| `services/<service>/service.toml` | the Instances of that Service |
| `services/<service>/instances/<instance>/instance.toml` | that Instance |
| `server.toml` | your one server |

The server looks for the file in the `plugins` folder next to the configuration file, then in that of the Service, then in that of the Network. So one file in the Network's folder can be enabled wherever you like.

A plugin that is installed on an Instance cannot look into others or change anything there.

## Configure one

```toml
plugins = ["lobby-compass"]

[plugin.lobby-compass]
# Services and Instances it may send players to. A plugin of the whole Network needs no list.
transfers = ["survival"]

[plugin.lobby-compass.config]
# The rest is up to the plugin.
title = "Where to?"
```

The server checks all plugins before it opens its port. If a file is missing, a setting has a typo or two plugins have the same command, it says so and does not start.

## Reload

`plugins reload` in the console, or `/plugins reload` with the permission `atomicmc.plugins.manage`, loads all plugins and their settings again while everybody keeps playing. If something is wrong, nothing changes and you see why. Open menus and sidebars of plugins close, and what a plugin only kept in memory is gone.

To change other settings, Services or Instances at the same time, use [`network reload`](reload.md), which loads the plugins as well. `plugins reload` tells you to if the files have other Services or Instances than those that run.

### A single plugin

These leave all other plugins alone: they keep their memory, timers, menus and sidebars. In the game, put a `/` in front. They need the same permission.

| Command | |
| --- | --- |
| `plugins load <plugin>` | Starts a plugin that is in the configuration and does not run, such as one you have just added. |
| `plugins unload <plugin>` | Stops it. Its commands, menus, sidebar and timers go, and what it protected is not protected any more. |
| `plugins reload <plugin>` | Reads its file and settings again and starts it anew. Use this after an update of the plugin. |

- A plugin that is installed at several places changes at all of them.
- `plugins unload` does not touch the configuration. The plugin is back after `plugins load`, a reload of everything with `plugins reload`, `network reload` or `--watch-plugins`, and a restart. To get rid of it for good, take it out of the list as well.
- What a plugin has stored stays, also while it is unloaded.
- Plugins that use the unloaded one get an error when they call it, as `shop` does without `economy`. If one of them cannot even start without it, nothing changes and you see which.

`plugins` lists what is installed. `/plugins` in the game shows how the plugins of that Instance are doing.

## The reference plugins

Their source is in [`plugins/`](../plugins). All but `profiler`, `tpsbar` and `worldedit` come with the [example Network](example-network.md) in every release; [build](../plugins/README.md#build-and-test) those three yourself.

### economy

Money that follows players through the Network. Install it on the Network.

| Setting | Default | |
| --- | --- | --- |
| `starting_balance` | `100` | What everybody begins with. |
| `wallets` | `[]` | Plugins that may take and give money, such as `["shop"]`. |

Commands: `/balance [player]`, `/pay <player> <amount>`, `/eco give|take|set <player> <amount>`. Permissions: `economy.balance` and `economy.pay` (everybody), `economy.balance.others`, `economy.admin`.

### shop

`/shop` opens a menu that sells things for the money of `economy`. Install it on an Instance or Service.

| Setting | Default | |
| --- | --- | --- |
| `title` | `"Shop"` | |
| `offers` | three examples | A list of up to 53 with `item`, `price`, `count` (1) and `name`. |

Permission: `shop.use` (everybody).

### spawn-protection

Nobody without `spawn_protection.bypass` can build around the spawn, use or open anything there, or touch what stands and hangs there. Explosions break nothing there.

| Setting | Default | |
| --- | --- | --- |
| `radius` | `16` | Blocks around the spawn of the overworld, over the whole height. |
| `area` | | A box instead: `{ from = [0, 60, 0], to = [31, 100, 31] }`. |
| `world` | `"survival"` | The [World](worlds.md) of that box. |
| `dimension` | `"overworld"` | The dimension of that box. |
| `message` | `"The spawn is protected"` | |
| `usable` | `[]` | Blocks everybody may use there, such as `["oak_door", "stone_button"]`. |
| `pvp` | `false` | Whether players can hit each other there. |

It does not stop water and lava that flow in from outside, pistons, fire, or mobs that move blocks.

### lobby-compass

Everybody gets a compass that opens a menu of destinations. It needs each destination under `transfers`.

| Setting | Default | |
| --- | --- | --- |
| `title` | `"Where to?"` | |
| `slot` | `4` | Slot of the hotbar, from 0 to 8. |
| `destinations` | | A list of `to`, `name`, `item` (`grass_block`) and `description`, a list of lines. |

### scoreboard

A sidebar with a layout for each Service or Instance. Install it on the Network.

| Setting | Default | |
| --- | --- | --- |
| `refresh` | `20` | Ticks between two refreshes. |
| `layouts.<place>` | | `title`, `color` and `lines`, at most 15. The place is a Service or, in quotes, an Instance such as `"survival/main"`. |

Lines can have `{player}`, `{rank}`, `{balance}`, `{online}`, `{max}`, `{network}`, `{tps}`, `{mspt}`, `{instance}` and `{ping}`.

### profiler

Tells how the server keeps up, what its time goes into, and what it uses of its machine. It needs a server with SDK 1.3.

- `/tps`: ticks per second over the last 1, 5 and 15 minutes. 20 is full speed.
- `/mspt`: average, shortest and longest tick of the last 5 seconds, 10 seconds and minute. 50 ms is the limit.
- `/profiler [seconds]`: the parts of a tick by time, CPU, RAM and network, the slowest tick, and which entities there are. It looks back 60 seconds, or up to 300.
- `/usagebar [player]`: shows three boss bars with CPU, RAM and network, or hides them. They come back when the player does.

| Setting | Default | |
| --- | --- | --- |
| `interval` | `20` | Ticks between two updates of the bars, from 1 to 1200. 20 are a second. |
| `bandwidth` | `100` | Mbit/s of your connection. The bar of the network is full at that. |

CPU and RAM are there twice. `server` is AtomicMC with all of its Instances, compared with what it may use: the limits of its container or service, or the whole machine without any. `whole system` is everything that runs on the machine. Network is the traffic of players only.

Permissions: `profiler.tps` for `/tps` and `/mspt`, `profiler.use` for `/profiler`, `profiler.usagebar` for the bars, and `profiler.usagebar.others` for those of somebody else. The rank `admin` has all of them.

### tpsbar

`/tpsbar [player]` shows a boss bar with TPS, MSPT and ping, or hides it. It comes back when the player does.

| Setting | Default | |
| --- | --- | --- |
| `interval` | `20` | Ticks between two updates, from 1 to 1200. |
| `fill` | `"mspt"` | What the length and color of the bar show: `"mspt"` or `"tps"`. |

Permissions: `tpsbar.use`, and `tpsbar.others` for the bar of somebody else. The rank `admin` has both.

### worldedit

Edits the world by the million, with the commands people know from WorldEdit and FastAsyncWorldEdit. The server works everything out beside the game, so players do not notice large edits. It needs a server with SDK 1.3.

`//wand` gives the axe that selects, `/we [search]` lists all commands, `/brush` all brushes, and Tab completes blocks, patterns and masks. [Large edits](sdk/edits.md) explains patterns, masks and formulas.

| | Commands |
| --- | --- |
| Selection | `//wand`, `//pos1`, `//pos2`, `//hpos1`, `//hpos2`, `//chunk`, `//sel`, `//expand`, `//contract`, `//shift`, `//outset`, `//inset`, `//trim`, `//size`, `//count`, `//distr` |
| Region | `//set`, `//replace`, `//overlay`, `//lay`, `//walls`, `//faces`, `//center`, `//naturalize`, `//hollow`, `//line`, `//curve`, `//smooth`, `//move`, `//stack`, `//regen`, `//deform`, `//fall`, `//forest`, `//flora`, `//setbiome` |
| Shapes | `//sphere`, `//hsphere`, `//cyl`, `//hcyl`, `//cone`, `//pyramid`, `//hpyramid`, `//generate`, `//generatebiome`, `//feature`, `/forestgen`, `/pumpkins`, `//caves`, `//ores`, `//ore` |
| Clipboard | `//copy`, `//cut`, `//paste`, `//rotate`, `//flip`, `//schem save\|load\|list\|delete`, `/clearclipboard` |
| History | `//undo [times] [player]`, `//redo`, `//clearhistory` |
| Around you | `//fill`, `//fillr`, `//drain`, `/fixwater`, `/fixlava`, `/removeabove`, `/removebelow`, `/removenear`, `/replacenear`, `/snow`, `/thaw`, `/green`, `/ex`, `/butcher`, `/remove`, `//calc`, `/biomelist`, `/biomeinfo` |
| Getting around | `/unstuck`, `/ascend`, `/descend`, `/ceil`, `/thru`, `/jumpto`, `/up` |
| Tools | `/tool <name>`, `/brush <kind>`, `/mask`, `/material`, `/size`, `/range`, `/superpickaxe` |
| Settings | `//gmask`, `//limit`, `//fast`, `/toggleplace`, `/toggleeditwand` |

| Setting | Default | |
| --- | --- | --- |
| `wand` | `"wooden_axe"` | The item that selects. |
| `navigation_wand` | `"compass"` | The item of `//wand -n`, which jumps and goes through walls. |
| `limit` | `50000000` | Blocks one edit may change. |
| `max_radius` | `500` | For commands with a radius. |
| `max_brush_radius` | `50` | For brushes. |
| `range` | `300` | How far tools reach. |

Every command has a permission such as `worldedit.region.set`; the rank `admin` has all of them, and `/perm rank allow builder worldedit.*` gives them to another one. `worldedit.limit.unrestricted` lifts the limits. **`worldedit.brush.command` lets somebody run commands with the rights of the server**, so be careful with `*`.

- A block breaks at once only in creative mode. In survival, sneak and right click where the left button would be used.
- Edits do not make sand fall or water flow, and do not ask other plugins. Those can keep a player within a mask through [`worldedit-api`](../plugins/worldedit-api/src/lib.rs).
- Clipboards and history are in memory, up to 64 edits for each player and 512 MB for all. They are gone when the Instance falls asleep or the server stops. `//schem save` keeps a clipboard.
- Schematics are in `schematics/` in the folder of the server, which all Instances share. Pictures for `/brush height` and `/brush stencil` are in `heightmaps/`.

## When something goes wrong

Messages of plugins are in the [log](logs.md) with the name of the plugin and the Instance.

| The log says | What to do |
| --- | --- |
| `crashed during ...` | A mistake in the plugin. It starts again by itself. Send the lines below the message to its author. |
| `is off` | It crashed three times within a minute. It stays off in that Instance until `plugins reload <plugin>`. **What it protected is not protected meanwhile.** |
| `took ... ms` | The game stood still that long because of this plugin. Tell its author. |
| `may not touch money` | Add the plugin to `wallets` of `economy`. |

What plugins keep is in `state/plugins/`. Back it up together with the rest of `state/`.
