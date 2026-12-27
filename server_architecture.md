# AtomicMC server architecture

This design note records the direction for AtomicMC as a runtime for complete Minecraft networks. The names, APIs, and configuration examples are proposals for future work. The current engine already serves isolated, persistent worlds from one process and one listener, wakes worlds on join, and hibernates them when empty. See [current engine architecture](ARCHITECTURE.md) and the [project roadmap](ROADMAP.md) for what ships today and what is planned.

## One runtime for a Minecraft network

AtomicMC should serve both a single Survival server and a network with authentication, lobbies, minigames, and persistent worlds. The initial audience is teams starting new projects and building their own gameplay. That includes a small community SMP and a network that would traditionally deploy one Velocity proxy, two lobbies, and seven game servers.

An operator should be able to describe that network in configuration and start it in one process. AtomicMC should own the public listener, player identity, routing, simulation, and Instance lifecycle. A Network plugin has access to world gameplay as well as operations traditionally handled by proxy plugins. Same-process transfers, shared services, and lifecycle operations should work through the runtime with no Redis, RabbitMQ, or separate database required for coordination. Plugins can still use external services when their use case calls for them.

Bukkit, Spigot, and Velocity compatibility are outside the design target. Adopt established patterns such as event subscriptions and typed commands where they fit AtomicMC’s model. Preserve vanilla gameplay where the selected Profile calls for it.

## Runtime hierarchy

| Layer | Responsibility | Example |
| --- | --- | --- |
| **Network** | The player-facing network. Owns connection entry, identity, routing, and Network-scoped plugins. | Everything a player reaches through the network’s public address, including authentication and game destinations. |
| **Service** | A named destination or workload. Owns the policy for selecting, provisioning, or retiring its Instances. | `smp`, `lobby`, `skyblock`, or `bedwars`. A Service can have one persistent Instance or many disposable Instances. |
| **Instance** | An isolated gameplay runtime with its own players, configuration, local state, and lifecycle. | `smp-main`, `lobby-02`, an individual Skyblock island, or a BedWars arena. |
| **World** | A playable map with its own identity and load, save, reset, and restore lifecycle within an Instance. | `survival`, `farms`, and `shops` can be three Worlds inside `smp-main`. |
| **Dimension** | A Minecraft dimension within a World, with its own terrain and dimension rules. | A Survival World can have Overworld, Nether, and End. A shop World might only have an Overworld. |

A standalone server is a Network with one Service and one Instance. A lobby Service can run two Instances with independent Worlds. BedWars can create Instances on demand and retire them after a match. Skyblock islands can persist and wake when needed.

These concepts have their own lifecycles.

- **Template** is the starting data for an Instance or World, such as a resettable arena map.
- **Profile** specifies enabled simulation capabilities. A lobby could turn off ambient mobs, weather, or other systems it does not need. Start with a few well-defined Profiles, with documented capabilities that operators and plugins can inspect.
- **Arena** and **Match** belong to the game’s vocabulary. An arena can be a regular Instance made from a Template. A Match is the game session running there.
- **Node** is an AtomicMC process that hosts Instances. **Deployment** describes where Nodes run. Gameplay identity should survive changes in placement, so a Network can start on one Node and expand across processes or machines later.

The core provides generic operations such as creating an Instance from a Template, admitting or transferring players, and retiring or resetting an Instance. Queue sizes, team assignment, match rules, and the decision about when to reset belong to the game plugin. Optional libraries can provide reusable game conventions through the public SDK.

## Plugins and authority

**Installation scope determines what a plugin can access. The runtime hierarchy determines what AtomicMC manages.** A Service and an Instance can exist and run custom gameplay without a plugin installed directly on either one.

- **Network plugins** can address the entire Network, including its Services, Instances, Worlds, and players. They can mutate gameplay inside an Instance using the same API as an Instance plugin. One Network plugin can implement all of BedWars, including queues, parties, arena lifecycle, rules, scoring, and transfers back to the lobby.
- **Service plugins** are an optional scope for shared logic across Instances of one Service. A team might install matchmaking here or use it to manage Skyblock island assignment.
- **Instance plugins** apply to one Instance. They can work with its players and Worlds. The host enforces that their handles cannot directly reach other Instances or mutate the Network. A local plugin can emit an event or invoke an explicitly exposed operation, with the receiving authority deciding what to do.

Support both a single Network plugin and a split implementation. A team can install a global party plugin, Service-specific matchmaking, and Instance-specific game rules if their ownership or reuse needs warrant it. One possible layout puts Network plugins at the Network root and gives each Instance its own folder for local plugins, configuration, and data. Placement and file layout should preserve the same identities and scopes.

The runtime should resolve event scope when a handler registers. A Network plugin that subscribes to block breaks in one arena should use the same local dispatch path as a plugin installed on that arena. Arena-local work should carry no special dispatch or serialization cost due to Network installation. Operations spanning multiple Instances have coordination costs regardless of the caller’s scope.

## A mature, agent-first plugin API

Keep the common path short and give developers access to the underlying mechanics when they need it. Provide three depths in one SDK.

| Depth | Examples |
| --- | --- |
| **High-level operations** | Move a player to another player, transfer a group, start an Instance from a Template, query online players, or retire an Instance. |
| **Simulation primitives** | Observe and intercept gameplay, work with blocks, entities, inventories, and player state, schedule by tick, and perform bulk queries or mutations. |
| **Versioned internals** | Work with protocol packets, chunk sections, and lower-level simulation data. State the compatibility guarantee of each surface explicitly. |

Build the high-level operations from the same primitives available to developers. Using a lifecycle helper should still leave a plugin free to change how an explosion, respawn, or other gameplay action behaves. Use typed handles for runtime objects, with stable player identity across transfers and distinct Instance identities after recreation. Stale handles should fail explicitly.

Define event timing early. A **before** handler can allow, deny, or modify an action before it commits. An **after** handler observes the committed result. Long-running or cross-Instance operations return typed outcomes and let the runtime schedule the work. Document when an operation counts as complete, which events fire, and what is left in place if part of the operation fails. Make those semantics compatibility tests. Run a plugin built against a previous SDK on a newer host before claiming compatibility.

### A Network-wide teleport

A Network-installed `/tp <player>` plugin should get a typed `PlayerRef` and make one call. This example uses illustrative TypeScript-style syntax.

```ts
commands.register("tp", {
  permission: "network.tp",
  args: { target: arg.onlinePlayer() },
  async run({ player, args, reply }) {
    const result = await player.teleportTo(args.target);
    if (!result.ok) reply(result.message);
  },
});
```

In the same Instance, the runtime teleports the caller to the target’s World, Dimension, and position. Across Instances, the runtime transfers and positions the caller as one operation, bypassing the destination’s default spawn. Resolve the target when the operation executes. Report a typed outcome if the target leaves, the destination closes, or it cannot resolve the target after a move. Define permission rechecks and the caller’s recoverable position as part of the contract. A lower-level `teleport(location)` accepts an explicit World, Dimension, coordinates, and orientation. Scope and capabilities determine which destinations are available through either method.

### Typed commands and completions

Use the argument schema for input parsing, validation, completion, and the type received by the handler. Provide built-ins for numbers and ranges, text, players and selectors, positions, Services, Instances, Worlds, and Dimensions. Support optional arguments and subcommands.

- `arg.choice(["survival", "creative"])` validates against a supplied string list and suggests from that same list. A dynamic provider can supply choices for the current caller.
- `arg.choiceBy(ctx => warps.visibleTo(ctx.sender), { key: warp => warp.name })` suggests visible warp names and resolves a typed warp object.
- `arg.custom({ resolve, suggest })` lets a developer register a reusable mapper, return a typed result or a structured error, and control suggestions independently. A later argument can use previous resolved values, so `/visit <instance> <world>` suggests only Worlds in the selected Instance.

Apply the sender’s permissions and scope to suggestions and resolution. Validate again on submission. A private target should remain hidden, and a choice can disappear between Tab and Enter.

### SDK, testing, and language support

Facilitate development by both people and agents. Provide a scaffolding CLI, generated versioned reference docs, runnable examples, precise compiler and host diagnostics, and tutorials that include setup, building, installation, testing, and reload. Error messages should identify the operation, source location when available, and missing capability or expected input.

Give authors a disposable Instance running the real simulation. They should be able to connect simulated clients, advance ticks, run commands, and assert on world state, events, and player-visible outcomes. Supply reproducible fixtures, event traces, and machine-readable failures. An optional MCP can later expose the same test operations for agents. The CLI, SDK, CI, and MCP should share this infrastructure.

Wasm is a candidate for portable compiled plugins. Prototype a typed host boundary, potentially using WIT, and ship one well-supported SDK before committing to many bindings. Build the same plugin in a second language before freezing the interface to test portability of callbacks, errors, state, and ownership. Benchmark guest calls with both an ordinary arena and bulk block changes. Batch work that would otherwise make thousands of host calls. The runtime and language rollout remain open decisions.

## Multithreaded execution

Make the Instance the default unit of parallelism. Give mutable gameplay state a single simulation owner at a time and schedule many Instances on a shared worker pool. Keep hot Instances on the same worker where practical and rebalance between ticks. Use separate, bounded work for chunk generation, compression, and save preparation. Workers compute from immutable inputs or snapshots, and the simulation owner applies results at a defined boundary. Idle Instances hibernate.

Avoid a Network-wide tick barrier. A slow arena should have a bounded effect on the lobbies and unrelated games. Network coordination handles routing, queues, and lifecycle operations and sends work to Instance owners. An arena-local callback in a Network plugin runs on the arena’s worker. Many arenas can run the same plugin code concurrently with separate match state. Place genuinely shared party or matchmaking state at Network or Service scope, and run slow I/O in background jobs. Avoid acquiring one global plugin mutex on every gameplay callback.

Hide worker ownership from routine plugin code. Make mutation timing, asynchronous results, and cross-Instance boundaries visible in the API. Scope controls access. Enforced CPU and memory budgets, queue limits, and process boundaries control how far a slow or faulty workload can spread.

High-core-count machines such as EPYC are a natural fit for many active Instances. For small VPSes, expose worker budgets, preserve headroom for networking, and measure scheduler wait as well as simulation time. A crowded SMP hotspot can still benefit more from a fast core. Explore region-level ownership only after Instance parallelism works well, with explicit handling of entity handoff, neighboring block changes, and cross-region interactions. Measure locality before adding special scheduling for large or multi-socket hosts.

Benchmark mixed activity across 2, 4, 8, and more cores, including transfers, arena resets, and terrain generation. Track per-Instance p95/p99 tick time, missed deadlines, time waiting for a worker, and the effect of one overloaded Instance on the rest of the Network. Existing density numbers describe specific workloads. This benchmark should show how a playable network behaves under load.

## Hot reload

Design reload so a plugin can change while the Rust process, connected players, and Worlds stay up.

| Operation | Proposed behavior |
| --- | --- |
| **Reload config** | Validate the replacement and apply it at a safe boundary. On failure, keep serving with the previous config. |
| **Reload code** | Stage and validate a new plugin revision, then switch its event and command registrations at safe points. Refresh command trees for affected clients. Unrelated Instances continue ticking. |
| **Drain and replace** | Let existing matches finish under their original revision while new matches start under the new revision. This also applies when one Network plugin owns every match. |
| **Migrate live state** | Let plugins opt into explicit, versioned state migration when a running match must upgrade. Treat this as a later feature. |

The host should own registrations, scheduled work, and access to world state. Plugins own their versioned game data. Associate timers, callbacks, suggestions, and background jobs with their revision. An already accepted teleport can finish under the old revision, and the next command uses the new one. An old callback cannot unexpectedly run with new authority. Start with config reload and stateless code reload, and test a command change from the same connected client.

## Skript syntax with AtomicMC extensions

Offer optional scripts for server owners and newcomers who want fast iteration on commands, messages, lobby rules, and similar logic. Reproduce familiar **Skript syntax faithfully for supported features**. Preserve existing behavior for those features and publish a compatibility list. Start with common commands, events, conditions, local variables, and effects. Add optional spellings and aliases as useful scripts need them. Report unsupported syntax with its file and line before replacing a running script.

Extend the language in the same style for Network-wide operations. The example uses two proposed AtomicMC additions, `<network player>` and the cross-Network teleport effect.

```skript
command /follow <network player>:
    permission: network.follow
    executable by: players
    trigger:
        teleport player across the network to arg-1
```

Scripts can start at Network or Instance scope. Use the same host permissions, typed command arguments, scheduling, and reload infrastructure as compiled plugins. Scripts and compiled plugins can run alongside each other. Direct script-to-plugin calls, custom argument exports between the two systems, and a shared extension interface are outside the scripting proposal. The main cost is maintaining syntax coverage, diagnostics, docs, and stable reload behavior. Runtime cost needs measurement for hot events, with the same execution budgets used for plugins.

## How to prove the design

1. Define resource identity, scope, event timing, and failure semantics. Prototype Network-wide `/tp` and an Instance-scoped lobby plugin. Demonstrate typed arguments, permission-aware autocomplete, a cross-Instance transfer, and reload while connected.
2. Build a single Network plugin that implements a playable lobby → queue → arena → lobby flow, including parties, Template-based Instances, match rules, and cleanup. Publish a tutorial and an end-to-end fixture. Build a split implementation and compare both the developer experience and the tick cost.
3. Stress that mixed workload with many active arenas, then deliberately overload one. Measure per-Instance impact while the other arenas and lobbies stay active. Use the results to guide worker scheduling, isolation, and eventual multi-Node placement.
4. Add the Skript-compatible entry point once the corresponding host APIs are solid. Demonstrate a welcome script and Network-wide `/follow` and `/lobby` commands that reload live.
5. Promote a narrow SDK surface to stable after real plugins exercise it. Add language bindings, features, and versioned internals as their contracts are proven, with compatibility tests covering existing plugins.
