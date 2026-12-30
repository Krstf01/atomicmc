"""Compasses on lodestones, spawn eggs on spawners, the debug stick and knowledge books."""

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


def _bar(ctx: ScenarioContext) -> list[str]:
    said = [e["text"] for e in ctx.bot.events if e["type"] == "system_chat" and e["overlay"]]
    ctx.bot.clear_capture()
    return said


def _stick(ctx: ScenarioContext) -> None:
    ask, bot = ctx.ask, ctx.bot
    x, y, z = ctx.abs_pos(2, 0, 2)
    state = 'data get entity OracleA SelectedItem.components."minecraft:debug_stick_state"'
    ask("gamemode creative OracleA")
    _hold(ctx, "debug_stick")
    ctx.record_check("new", ask(state))

    def act(name: str, uses: bool, sneaking: bool = False) -> None:
        bot.clear_capture()
        if sneaking:
            bot.send_player_input(0x20)
        if uses:
            _use(ctx, x, y, z)
        else:
            bot.send_dig(x, y, z, 0)
            bot.drain(0.3)
        if sneaking:
            bot.send_player_input(0)
        ctx.record_check(name, _bar(ctx))

    ask(f"setblock {x} {y} {z} stone")
    act("stone_use", True)
    act("stone_dig", False)
    ask(f"setblock {x} {y} {z} oak_stairs")
    for i in range(3):
        act(f"stairs_use_{i}", True)
    for i in range(3):
        act(f"stairs_dig_{i}", False)
        act(f"stairs_then_{i}", True)
    act("back_dig", False, True)
    act("back_use", True, True)
    ctx.record_check("state", ask(state))
    ask(f"setblock {x} {y} {z} wheat[age=7]")
    act("wheat_use", True)
    act("wheat_dig", False)
    ctx.record_check("both", ask(state))
    ctx.record_check("not_broken", ask(f"execute if block {x} {y} {z} wheat"))
    ask("gamemode survival OracleA")
    act("survival", True)


def _knowledge(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    ask("recipe take OracleA *")

    def read(name: str, item: str) -> None:
        _hold(ctx, item)
        ctx.bot.send_use_item()
        ctx.bot.drain(0.3)
        ctx.record_check(name, [_inventory(ctx), ask("recipe take OracleA stick"), ask("recipe take OracleA oak_planks")])

    read("empty", "knowledge_book")
    read("two", 'knowledge_book[recipes=["minecraft:stick","minecraft:oak_planks"]]')
    read("one_is_wrong", 'knowledge_book[recipes=["minecraft:stick","minecraft:nothing"]]')
    ask("gamemode creative OracleA")
    read("creative", 'knowledge_book[recipes=["minecraft:stick"]]')


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Any, **kw: Any) -> Scenario:
        return Scenario(id=f"use_{name}", category="item_uses", description=f"Using items: {name}", run_fn=run, use_tick_freeze=False, **kw)

    return [
        make("lodestone", _lodestone),
        make("lodestone_gone", _lodestone_gone),
        make("egg_on_spawner", _spawner),
        make("egg_on_trial_spawner", _trial_spawner),
        make("egg_makes_mobs", _makes_mobs),
        make("debug_stick", _stick),
        make("knowledge_book", _knowledge),
    ]
