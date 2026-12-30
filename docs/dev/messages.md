# Messages of the server

How everything looks that AtomicMC itself says to players. New features follow these rules, and [`messages.rs`](../../crates/atomic-core/src/messages.rs) does most of the work.

![Answers of /world, /npc, /holo, /plugins, /network and /rank](messages.png)

```text
world › tp › You are in arena now
world › list › 3 Worlds
  survival: the first World, 3 players
  arena: flat, 1 player
  old_map: not loaded
holo › create › The hologram welcome is there. /holo line add welcome <text> goes on
network › reload › Reading the configuration …
  survival/main: difficulty easy → hard
  Needs a restart of the server: bind 0.0.0.0:25565 → 0.0.0.0:25566
npc › select › There is no NPC gaurd
```

## What this is for

| Message | Look |
| --- | --- |
| Answers of commands that vanilla does not have: `/world`, `/npc`, `/holo`, `/rank`, `/perm`, `/plugins`, `/network`, `/instance` and so on | This one |
| What the server says without being asked, such as `world › arena was closed` | This one |
| What AtomicMC adds to a command of vanilla, such as why `/op` is refused | This one |
| Everything vanilla says itself | That of vanilla: a translation, in its colors |
| Messages of plugins, also of the [reference plugins](../../plugins/README.md), and mistakes in their commands | Whatever the plugin likes |
| Texts of the owner of the server: names, holograms, ranks, `chat_format`, `motd` | Theirs |
| The console and the log | The same words without colors, and without the command in front |

## Structure

1. **The command comes first**, one word after the other with ` › ` between them: `npc › create › `. Only the words of the command, no arguments, and as somebody typed it: `/hologram list` answers with `hologram › list › `.
2. **An answer is one sentence.** Only the first line has the command in front.
3. **A list begins with how many there are**, `3 Worlds`, and has one row for each below it. Rows are two spaces further in and have no command in front. If there is nothing, one sentence says so, and how to make the first one.
4. **A row begins with its name**: `arena: flat, 1 player`.
5. **What takes a while** says at once that it has begun, and ends with `…`: `Making farms (flat) …`. What comes later has the command in front again.
6. **What changed** is `old → new`.
7. **What is wrong** is named: `There is no World frams`. If a command helps, it is there as well: `old_map is not loaded. /world load old_map opens it`.
8. **Above the hotbar** there is no command in front, because there is no room.
9. Sentences have no full stop at the end. No brackets around names, no bold, no symbols such as ✔.

## Colors

| Color | | For | In the code |
| --- | --- | --- | --- |
| `#B98AFF` | purple | The words of the command in front | comes by itself |
| `#AFA0C8` | gray purple | ` › `, commas in lists, old values, notes in brackets | `Quiet(..)` |
| `#E9DEFB` | light purple | Text | comes by itself |
| `#FF9F5A` | orange | Names and values in a sentence, and the name a row begins with | `Name(..)` |
| `#FFCFA3` | peach | Values in a row | `Detail(..)` |
| `#FFCFA3` | peach | Commands. A click puts them into the chat line | `` `/world load farms` `` |
| `#FFC94D` | yellow | It worked, but there is something to look after | `.warning()`, or `Warn(..)` for a part |
| `#FF6B81` | red | It did not work | `.error()`, by itself for an `Err` |
| `#FFF3E6` | cream | Names and values in an error | `Name(..)` |

Purple is the color of AtomicMC, and orange is what somebody should see first. If half of a line is orange, leave some of it as text. Names of players are text, unless the row or the error is about them.

Do not use other colors, and none of the sixteen of Minecraft. The colors are only written down in `messages.rs`. To change one, change it there and here.

## In the code

`say!` puts a message together like `format!`, and does not compile with too few or too many parts:

```rust
use crate::messages::{Detail, Message, Name, count, joined, say};

// What went well
Ok(vec![say!("You are in {} now", Name(world))])

// With a command to click on. What stands in < > is left for the player to type.
say!("The hologram {} is there. `/holo line add {} <text>` goes on", Name(&name), &name)

// A list
let head = count(all.len(), "World", "Worlds");
let rows = all.iter().map(|w| say!("{} {}", Name(format!("{}:", w.name)), Detail(w.kind)).row());

// Something to look after
say!("Needs a restart of the server: {}", joined(settings.iter().map(Detail), ", ")).warning()

// What went wrong
Err(say!("There is no World {}", Name(typed)))
```

- A command gives back `Result<Vec<Message>, Message>`. Whoever runs it puts the command in front and makes an `Err` red.
- For what comes later, `say_later` gives you a function that knows the command.
- Without a command, `shown("world", &message)` makes the text for a packet.
- `to_string()` is the plain text for the console, `plain()` the same without the space in front of rows, for the log.
- Only the text in the code can have commands between backticks. What people typed stays text, whatever is in it, so always hand it over as a part and never put it into the text with `format!`.
- An error from somewhere that only knows a `String` becomes a message with `?`. All of it is red then. Use `say!` where a name in it is worth seeing.
