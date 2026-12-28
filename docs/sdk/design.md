# Why the SDK is the way it is

Notes on the decisions behind SDK 1.0, for those who want to change them.

## Wasmtime runs the plugins

Before choosing, the same small plugin ran under two runtimes: a typed command, a handler for broken blocks that asks for a permission, and an asynchronous transfer. Measured on December 28, 2026 on an Intel Core i5-9400F with Windows 11, release builds, messages as JSON:

| | Wasmtime 36.0.25 (compiler) | wasmi 2.0.6 (interpreter) |
| --- | ---: | ---: |
| Handler for a broken block that asks for a permission | **4.0 µs** | 32.0 µs |
| Handler that does not ask | **2.9 µs** | 28.4 µs |
| Load a 105 KB module | 50 ms | **1.7 ms** |
| Start a copy of a loaded module | 74 µs | **40 µs** |
| Program with nothing but the runtime | 9.9 MB | **2.2 MB** |
| Stops an endless loop | yes | yes |

Handlers run while the game waits, and an Instance can have thousands of events per second, so the time per event decides. Loading happens once per plugin and server start. Version 36 is the line of Wasmtime with long support; it also builds with the Rust version the project uses.

A server without `server.toml` or `network.toml`, which serves worlds by hostname, has no plugins and pays nothing for any of this.

## Messages are JSON

A typed interface through WIT and the component model was the other candidate. It would have tied plugins to tools of their own for every language, and to one family of runtimes on the server. JSON costs about 3 µs per event, can be read in a trace, and grows without breaking what exists: unknown fields are ignored. The types behind it are Rust types that both sides share, and a JSON Schema for everybody else.

If the 3 µs ever matter, a second encoding can stand next to JSON under a new ABI number. For bulk work, `fill`, `set_blocks` and `read` already make one call out of thousands.

## Every Instance has its own copy

Instances tick on different threads. One copy of a plugin for the whole Network would need a lock around every handler, and one slow Instance would hold up the others. With a copy per Instance:

- a handler of a plugin of the Network takes the same path, on the same thread, as one that is installed on the Instance;
- plugins need no thinking about threads;
- a crash in one Instance leaves the others alone.

The price is that shared state has to go through storage or messages. Storage has transactions because two copies do write at the same moment.

## `after` handlers run a tick later

They could run at once. But the game would be in the middle of something: a handler that kills mobs while mobs are being counted breaks the count. At the beginning of the next tick everything is in order, so handlers may do whatever they like. `before` handlers have to run at once, and for the two events that come from deep inside the game, damage and explosions, they can only look and decide.

## What was left out

Entities other than players, clicks in vanilla screens, creating Instances and network access all need rules of their own about lifetimes and authority. They are listed in the [reference](reference.md#23-what-plugins-cannot-do-yet), and vanilla commands fill many of the gaps.

A second SDK for another language comes before the interface is called stable. The [interface](abi.md) is small enough to do it in a day, and a module written by hand already runs in the tests.
