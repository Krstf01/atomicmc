# Holograms

Text that floats in the air, with colors, values that change, items, heads and pages. The command is `/holo`, or `/hologram`. If you know DecentHolograms or HolographicDisplays, you will find your way around.

Like [NPCs](npcs.md), holograms are packets and no entities of the game.

## Make one

```text
/holo create welcome &6&lWelcome, {NAME}!
/holo line add welcome &7{ONLINE} players are here
/holo line add welcome #ICON: diamond_sword
/holo line set welcome 2 &a{ONLINE} &7players are here
```

It is where you were looking. `/holo here welcome` brings it to you, `/holo move welcome ~ ~0.5 ~` moves it a bit.

| Command | |
| --- | --- |
| `/holo create <name> [text]` | `\n` in the text begins another line |
| `/holo line add`, `insert`, `set`, `remove`, `swap` | `/holo line insert welcome 1 <text>`. `addline`, `insertline`, `setline` and `removeline` work, too |
| `/holo line height <name> <n> <blocks>` | How much room a line takes, or `none` for the usual |
| `/holo line offset <name> <n> <x> <z>` | Blocks beside the middle |
| `/holo info <name>`, `list`, `near [blocks]` | |
| `/holo tp`, `here`, `move`, `center`, `delete`, `rename`, `clone` | |
| `/holo align <name> <axis> <other>` | To the same `x`, `y`, `z`, `xz`, … as another one |
| `/holo face <name>` | Stands still and faces you, like a sign on a wall |

## Lines

| Line | |
| --- | --- |
| `&aText` | |
| `#ICON: diamond_sword` | An item that floats and turns |
| `#HEAD: grass_block`, `#SMALLHEAD: …` | A block, an item or a head that stands still |
| `#HEAD: player_head (Notch)` | The head of a player, or with the long text from a page such as minecraft-heads.com |
| `#ENTITY: axolotl` | A mob, with `{NBT}` behind it as in `/summon` if you like |
| `{empty}` | Room for a line |

Items can have everything they have in `/give`: `#ICON: leather_chestplate[dyed_color=255]`.

### Text

Colors are written as everywhere: `&0` to `&f`, `&#ff8800`, `&l` bold, `&o` italic, `&n` underlined, `&m` struck through, `&k` scrambled, `&r` plain again. A `\` in front of `&`, `{`, `<` or `#` makes it a plain letter.

| Effect | |
| --- | --- |
| `<gradient:#ff0000:#ffff00>Text</gradient>` | From one color to the next, with as many as you like. `<#ff0000>Text</#ffff00>` is the same with two |
| `<rainbow>Text</rainbow>` | |
| `<flow>Text</flow>` | A rainbow that runs through the text |
| `<colors>Text</colors>` | All of it changes its color |
| `<wave:white:gold>Text</wave>` | One color runs through the other |
| `<burn:white:gold>Text</burn>` | One color after the other, letter by letter |
| `<typewriter>Text</typewriter>` | Written letter by letter |
| `<scroll:20>A long text</scroll>` | 20 letters at a time |
| <code>&lt;frames:20&gt;&amp;aOne&#124;&amp;bTwo&lt;/frames&gt;</code> | One after the other, 20 ticks each |

### Places

`{NAME}`, `{ONLINE}` and all others that work in the [list of players](chat-and-tab.md#what-can-stand-in-them), and besides them:

| | |
| --- | --- |
| `{ONLINE:survival}`, `{ONLINE:survival/main}` | Players of a Service or an Instance, also of another one |
| `{WORLD_ONLINE}` | Players in this World |
| `{TIME}` | Time of day in this World, such as `14:30` |
| `{PAGE}`, `{PAGES}` | See below |

Everybody sees their own name and rank. Values are looked at once a second; `/holo set <name> update_interval <ticks>` changes that. Only what is different is sent.

If something is misspelled, the server says so and nothing changes.

## Pages

A hologram can have several pages. Everybody turns them for themselves.

```text
/holo page add shop &bSecond page
/holo line add shop:2 &7More of it
/holo action add shop any next_page
/holo action add shop:2 any next_page
```

`shop:2` is the second page of `shop` in every command. Without a number it is the first. `/holo page show shop:2` turns to a page yourself, and `page remove shop:2` and `page swap shop 1 2` do what they say.

Actions work as for [NPCs](npcs.md#what-a-click-does): commands, messages, sounds and so on, with `/holo action add <name> <click> <what> [value]`. Each page has its own. What can be clicked is up to two blocks wide in the middle of the hologram, and only there if the page has an action.

## Looks

`/holo set <name> <setting> <value>`, and `/holo unset <name> <setting>` to put it back.

| Setting | Usually | |
| --- | --- | --- |
| `billboard` | `center` | How it turns to who looks: `vertical` only sideways, `fixed` not at all |
| `yaw`, `pitch` | `0` | Where it faces when it is `fixed`. With a `pitch` of `-90` it lies on the floor |
| `background` | `none` | `default` is the gray of Minecraft, `#80112233` any color with its opacity in front |
| `shadow` | `true` | Of the letters |
| `see_through` | `false` | Through blocks |
| `alignment` | `center` | `left`, `right` |
| `scale` | `1` | 0.1 to 20 |
| `opacity` | `100` | Percent |
| `brightness` | `15` | `world` for the light of the place |
| `line_width` | `0` | Wraps lines after so many pixels |
| `origin` | `top` | `bottom`: new lines push it up instead of growing down |
| `view_distance` | `48` | Blocks. Who is farther away gets nothing |
| `update_interval` | `20` | Ticks |
| `permission` | | Only those who have it see the hologram |
| `cooldown`, `order` | `0`, `all` | [Of its actions](npcs.md#what-a-click-does) |
| `clickable` | `false` | Can be clicked even without an action, for [plugins](sdk/figures.md) |
| `plugin` | | The plugin that may change it, besides [people](npcs.md#plugins) |
| `shown` | `true` | `false` hides it from everybody |

## From a file

Put a text or a PNG picture into the folder `holograms` next to `server.toml` or `network.toml`:

```text
/holo readtext rules rules.txt
/holo readimage logo 32 logo.png
/holo readimage logo 32 https://example.org/logo.png
```

They take the place of all lines of the page. A picture is made of colored blocks, here 32 of them side by side; 64 x 64 is the most.

The holograms of a World are in `holograms.toml` in its folder. Edit it and type `/holo reload` or [`network reload`](reload.md):

```toml
[welcome]
at = { x = 0.5, y = 67.0, z = 0.5 }
background = "default"
lines = [
    "&6&lWelcome, {NAME}!",
    "&7{ONLINE} players are here",
    { text = "#ICON: diamond_sword", height = 0.8 },
]

[shop]
at = { x = 5.5, y = 66.0, z = 0.5 }

[[shop.pages]]
lines = ["&bFirst page"]
actions = [{ click = "any", next_page = true }]

[[shop.pages]]
lines = ["&bSecond page"]
actions = [{ click = "any", next_page = true }]
```

`/world clone`, `reset` and `delete` treat them like [NPCs](npcs.md#the-file), and the console says which World and Instance [in the same way](npcs.md#in-the-console).

## Coming from another plugin

| There | Here |
| --- | --- |
| `<#ANIM:wave:#fff,#000>…</#ANIM>` | `<wave:#ffffff:#000000>…</wave>`, and the others likewise |
| `{animation: file.yml}` | <code>&lt;frames:20&gt;one&#124;two&lt;/frames&gt;</code> |
| `{player}`, `{online}`, `{world: name}` | `{NAME}`, `{ONLINE}`, `{WORLD_ONLINE}` |
| `down-origin: true` | `origin = "bottom"` |
| `display-range`, `update-interval` | `view_distance`, `update_interval` |
| `facing` | `yaw`, with `billboard = "fixed"` for text |
| `NEXT_PAGE`, `PREV_PAGE`, `CONNECT:…` | `next_page`, `previous_page`, `connect …` |

## Permission

`atomicmc.holograms.manage` is for everything with `/holo` but actions that run commands as the console. Those need `atomicmc.actions.console`, as they do [for NPCs](npcs.md#permission).

## What it costs

Lines that stay the same are one packet when somebody comes near, and nothing after that. Values are only sent when they are different, and only text that is about the player who looks is made for each of them. What moves is made anew ten times a second as long as somebody sees it, so rather have ten animated holograms in one place than a hundred.
