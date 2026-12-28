# {{name}}

A plugin for [AtomicMC](https://github.com/matyas-toth/atomicmc).

## Build

```sh
rustup target add wasm32-unknown-unknown   # once
atomic-server plugin build --to path/to/server/plugins
```

## Put it on a server

Add it to `server.toml`, `network.toml`, a `service.toml` or an `instance.toml`:

```toml
plugins = ["{{name}}"]

[plugin.{{name}}.config]
greeting = "Ahoy"
```

Type `plugins reload` in the console of a running server, or start it with `--watch-plugins` while you work: then it loads
the plugin again whenever you build it.

## Test

```sh
ATOMIC_SERVER=path/to/atomic-server cargo test
```
