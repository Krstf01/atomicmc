"""Compasses on lodestones, and spawn eggs on spawners."""

from __future__ import annotations

from typing import Any

from harness.dsl import Scenario, ScenarioContext


def _hold(ctx: ScenarioContext, item: str, count: int = 1) -> None:
    ctx.ask("clear OracleA")
    ctx.ask(f"give OracleA {item} {count}")
    ctx.bot.send_set_held_slot(0)
    ctx.bot.drain(0.2)


def _use(ctx: ScenarioContext, x: int, y: int, z: int) -> None:
    ctx.bot.send_place(x, y, z, 1)
    ctx.bot.drain(0.3)


def _inventory(ctx: ScenarioContext) -> list[str]:
    return ctx.ask("data get entity OracleA Inventory")


def _lodestone(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    at = ctx.abs_pos(1, 0, 2)
    ask("setblock {} {} {} lodestone".format(*at))
    for mode in ("survival", "creative"):
        ask(f"gamemode {mode} OracleA")
        for count in (1, 3):
            _hold(ctx, "compass", count)
            _use(ctx, *at)
            ctx.record_check(f"{mode}_{count}", _inventory(ctx))
    ask("gamemode survival OracleA")
    _hold(ctx, 'compass[custom_name="North",lore=["a"]]')
    _use(ctx, *at)
    ctx.record_check("keeps_the_rest", _inventory(ctx))
    ask("setblock {} {} {} stone".format(*at))
    _hold(ctx, "compass")
    _use(ctx, *at)
    ctx.record_check("other_block", _inventory(ctx))


def _lodestone_gone(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    x, y, z = ctx.abs_pos(1, 0, 2)
    ask(f"setblock {x} {y} {z} lodestone")

    def points(name: str, at: str, more: str = "") -> None:
        target = f"target:{{pos:[I;{at}],dimension:"
        _hold(ctx, f"compass[lodestone_tracker={{{target}\"{more or 'overworld'}\"}}}}]")
        ctx.bot.drain(0.3)
        ctx.record_check(name, _inventory(ctx))

    points("there", f"{x},{y},{z}")
    points("never_there", f"{x},{y + 1},{z}")
    points("not_loaded", "90000,64,90000")
    points("below_the_world", f"{x},-100,{z}")
    points("other_dimension", f"{x},{y + 1},{z}", "the_nether")
    _hold(ctx, f'compass[lodestone_tracker={{tracked:0b,target:{{pos:[I;{x},{y + 1},{z}],dimension:"overworld"}}}}]')
    ctx.bot.drain(0.3)
    ctx.record_check("not_tracked", _inventory(ctx))
    _hold(ctx, "compass")
    _use(ctx, x, y, z)
    ask(f"setblock {x} {y} {z} air")
    ctx.bot.drain(0.3)
    ctx.record_check("taken_away", _inventory(ctx))
    ask(f"setblock {x} {y} {z} lodestone")
    ctx.bot.drain(0.3)
    ctx.record_check("back_again", _inventory(ctx))


def _spawner(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    ask("gamerule doMobSpawning false")
    x, y, z = ctx.abs_pos(2, 0, 2)
    more = 'SpawnData:{entity:{id:"zombie",IsBaby:1b}},SpawnPotentials:[{weight:1,data:{entity:{id:"zombie"}}},{weight:2,data:{entity:{id:"husk"}}}],'
    for name, nbt in (("empty", ""), ("full", more)):
        for mode in ("survival", "creative"):
            ask(f"gamemode {mode} OracleA")
            ask(f"setblock {x} {y} {z} air")
            ask(f"setblock {x} {y} {z} spawner{{{nbt}Delay:900s,RequiredPlayerRange:1s}}")
            _hold(ctx, "pig_spawn_egg", 2)
            _use(ctx, x, y, z)
            for path in ("SpawnData", "SpawnPotentials"):
                ctx.record_check(f"{name}_{mode}_{path}", ask(f"data get block {x} {y} {z} {path}"))
            ctx.record_check(f"{name}_{mode}_eggs", _inventory(ctx))
            ctx.record_check(f"{name}_{mode}_pigs", ask("execute if entity @e[type=pig]"))
    _hold(ctx, 'cow_spawn_egg[entity_data={id:"minecraft:sheep"}]')
    _use(ctx, x, y, z)
    ctx.record_check("own_kind", ask(f"data get block {x} {y} {z} SpawnData"))


def _trial_spawner(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    # Creative players do not wake it.
    ask("gamemode creative OracleA")
    x, y, z = ctx.abs_pos(2, 0, 2)
    own = '{normal_config:{total_mobs:3f,spawn_potentials:[{weight:1,data:{entity:{id:"zombie"}}}]}}'
    named = '{normal_config:"trial_chamber/breeze/normal",ominous_config:"trial_chamber/breeze/ominous"}'
    for name, nbt in (("empty", ""), ("own", own), ("named", named)):
        ask(f"setblock {x} {y} {z} air")
        ask(f"setblock {x} {y} {z} trial_spawner{nbt}")
        ctx.bot.drain(0.2)
        _hold(ctx, "pig_spawn_egg", 2)
        _use(ctx, x, y, z)
        for path in ("normal_config", "ominous_config", "spawn_data"):
            ctx.record_check(f"{name}_{path}", ask(f"data get block {x} {y} {z} {path}"))
        ctx.record_check(f"{name}_state", ask(f"execute if block {x} {y} {z} trial_spawner[trial_spawner_state=waiting_for_players]"))
    ctx.record_check("eggs", _inventory(ctx))


def _makes_mobs(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    x, y, z = ctx.abs_pos(3, 0, 3)
    ask(f"setblock {x} {y} {z} spawner{{Delay:40s,MinSpawnDelay:30s,MaxSpawnDelay:31s}}")
    _hold(ctx, "blaze_spawn_egg")
    _use(ctx, x, y, z)
    ask("gamemode creative OracleA")
    ctx.ticks(160)
    ctx.record_check("blazes", ask("execute if entity @e[type=blaze,limit=1]"))


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Any, **kw: Any) -> Scenario:
        return Scenario(id=f"use_{name}", category="item_uses", description=f"Using items: {name}", run_fn=run, use_tick_freeze=False, **kw)

    return [
        make("lodestone", _lodestone),
        make("lodestone_gone", _lodestone_gone),
        make("egg_on_spawner", _spawner),
        make("egg_on_trial_spawner", _trial_spawner),
        make("egg_makes_mobs", _makes_mobs),
    ]
