# Reference plugins

Small, complete plugins that only use the public [SDK](../docs/sdk/README.md). Run them as they are, or take them as a start for your own.

| Plugin | Shows |
| --- | --- |
| [economy](economy/src/lib.rs) | Storage with transactions, commands with subcommands, exports that only some plugins may use |
| [economy-api](economy-api/src/lib.rs) | How to describe what a plugin offers to others |
| [shop](shop/src/lib.rs) | A menu, giving items without mistakes, calling another plugin |
| [spawn-protection](spawn-protection/src/lib.rs) | Denying events, permissions |
| [lobby-compass](lobby-compass/src/lib.rs) | An item that does something, transfers to other Instances |
| [scoreboard](scoreboard/src/lib.rs) | Background jobs, the sidebar, a configuration for each Instance |
| [profiler](profiler/src/lib.rs) | Timings and usage of the server, a command that goes on over several ticks, boss bars |
| [tpsbar](tpsbar/src/lib.rs) | A boss bar through vanilla commands, remembering what a player chose |

[Running plugins](../docs/plugins.md) explains their settings, and the [example Network](../docs/example-network.md) uses all of them but `profiler` and `tpsbar`.

## Build and test

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
```

The tests play on the real server, so build that first:

```sh
cargo build --release -p atomic-server            # in the folder above this one
ATOMIC_SERVER=../target/release/atomic-server cargo test
```

- `tests/tests/network.rs` plays through the example Network.
- `tests/tests/permissions.rs` checks ranks and permissions the way players meet them.
- `tests/tests/sdk.rs` tries every part of the SDK with the plugin in `tests/probe`.
- `tests/tests/profiler.rs` and `tests/tests/tpsbar.rs` try these two plugins.
- `tests/tests/docs.rs` compiles every example of the documentation, and looks whether the reference has everything.
