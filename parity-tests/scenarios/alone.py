"""What goes on with no player near: spawn chunks, forced chunks, ender pearls and portals."""

from __future__ import annotations

import re
from typing import Any

from harness.dsl import Scenario, ScenarioContext

# Chunks stay loaded for ten seconds after the last player has left.
UNLOADED = 240
AWAY = "tp OracleA 6000 130 6000 0 0"


def _number(reply: Any) -> float | None:
    m = re.findall(r"-?\d+(?:\.\d+)?", str(reply))
    return float(m[-1]) if m else None


def _site(ctx: ScenarioContext, tag: str, x: int, z: int) -> None:
    """A pig that grows up, something that can fall, and a field, in the middle of a chunk."""
    ask = ctx.ask
    ask(f"fill {x - 2} 119 {z - 2} {x + 2} 119 {z + 2} farmland[moisture=7]")
    ask(f"fill {x - 2} 120 {z - 2} {x + 2} 120 {z + 2} wheat[age=0]")
    ask(f"fill {x - 3} 129 {z - 3} {x + 3} 129 {z + 3} stone")
    ask(f"summon pig {x}.5 130 {z}.5 {{Tags:[pig_{tag}],Age:-9000,Invulnerable:1b}}")
    ask(f"summon armor_stand {x}.5 250 {z}.5 {{Tags:[stand_{tag}],NoGravity:1b}}")


def _what_runs(ctx: ScenarioContext, sites: dict[str, tuple[int, int]]) -> None:
    """How much each site changes in 100 ticks while the only player is far away."""
    ask = ctx.ask
    ask(AWAY)
    ctx.ticks(UNLOADED)
    ask("tick freeze")
    ctx.bot.drain(0.5)

    def age(tag: str) -> float | None:
        return _number(ask(f"data get entity @e[tag=pig_{tag},limit=1] Age"))

    before = {t: age(t) for t in sites}
    for t in sites:
        ask(f"data merge entity @e[tag=stand_{t},limit=1] {{NoGravity:0b}}")
    ask("gamerule randomTickSpeed 300")
    ask("tick step 100")
    ctx.bot.drain(6.0)
    for t, (x, z) in sites.items():
        now, was = age(t), before[t]
        # Paper does not find entities in chunks that are not loaded. We do, but they stand still.
        ctx.record_check(f"{t}_ages", 0.0 if now is None or was is None else now - was)
        y = _number(ask(f"data get entity @e[tag=stand_{t},limit=1] Pos[1]"))
        ctx.record_check(f"{t}_falls", y is not None and y < 249)
        left = str(ask(f"fill {x - 2} 120 {z - 2} {x + 2} 120 {z + 2} air replace wheat[age=0]"))
        ctx.record_check(f"{t}_grows", None if "unloaded" in left else _number(re.sub(r"\D+", " ", left)) != 25)
    ask("gamerule randomTickSpeed 0")
    ask("tick unfreeze")


def _calm(ctx: ScenarioContext) -> None:
    for rule in ("gamerule randomTickSpeed 0", "gamerule doMobSpawning false", "gamerule doDaylightCycle false", "time set 6000"):
        ctx.ask(rule)
    ctx.ask("gamemode spectator OracleA")


def _spawn(radius: int):
    def run(ctx: ScenarioContext) -> None:
        ask = ctx.ask
        _calm(ctx)
        ask("setworldspawn 160 120 0")
        ask(f"gamerule spawnChunkRadius {radius}")
        sites = {f"chunk{d}": (168 + 16 * d, 8) for d in range(4)}
        for tag, (x, z) in sites.items():
            _site(ctx, tag, x, z)
        _what_runs(ctx, sites)
        ctx.record_check("loaded", ["success" in str(ask(f"setblock {168 + 16 * d} 200 8 stone")) for d in range(6)])

    return run


def _forced(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    _calm(ctx)
    ask("tp OracleA 1000 140 1000")
    ctx.ticks(50)
    ask("forceload add 1000 1000")
    sites = {f"chunk{d}": (1000 + 16 * d, 1000) for d in range(3)}
    for tag, (x, z) in sites.items():
        _site(ctx, tag, x, z)
    _what_runs(ctx, sites)
    ctx.record_check("loaded", ["success" in str(ask(f"setblock {1000 + 16 * d} 200 1000 stone")) for d in range(4)])


def _pearl(ctx: ScenarioContext) -> None:
    ask, bot = ctx.ask, ctx.bot
    _calm(ctx)
    ask("gamemode creative OracleA")
    ask("tp OracleA 1000 130 1000")
    ctx.ticks(50)
    ask("fill 990 129 990 1010 129 1010 stone")
    ask("give OracleA ender_pearl")
    bot.send_set_held_slot(0)
    ask("tp OracleA 1000 300 1000 0 -89")
    ctx.ticks(5)
    bot.send_use_item()
    ctx.ticks(5)
    ask(AWAY)
    ctx.ticks(40)
    ctx.record_check("flies", "ender_pearl" in str(ask("data get entity @e[type=ender_pearl,limit=1] Pos[1]")))
    ctx.ticks(220)
    x = _number(ask("data get entity OracleA Pos[0]"))
    ctx.record_check("comes_back", x is not None and abs(x - 1000) < 20)


def _portal(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    _calm(ctx)
    there = "execute in the_nether run "
    ask("tp OracleA 3200 125 0")
    ask(there + "forceload add 376 -24 424 24")
    ctx.ticks(80)
    ask(there + "fill 396 60 -4 406 70 4 air")
    ask(there + "fill 396 59 -4 406 59 4 stone")
    ask(there + "fill 399 60 0 402 64 0 obsidian")
    ask(there + "fill 400 61 0 401 63 0 nether_portal[axis=x]")
    ask(there + "summon pig 397 60 3 {Tags:[pig],Age:-9000,NoAI:1b,Invulnerable:1b}")
    ask(there + "forceload remove all")
    ctx.ticks(UNLOADED)

    def aged(ticks: int) -> bool:
        was = _number(ask("data get entity @e[tag=pig,limit=1] Age"))
        ctx.ticks(ticks)
        now = _number(ask("data get entity @e[tag=pig,limit=1] Age"))
        return was != now

    ctx.record_check("before", aged(20))
    ask("fill 3200 120 5 3203 124 5 obsidian")
    ask("fill 3201 121 5 3202 123 5 nether_portal[axis=x]")
    ask("summon item 3201.9 121.2 5.5 {Item:{id:diamond,count:1}}")
    ctx.ticks(20)
    ctx.record_check("just_after", aged(20))
    ctx.ticks(120)
    ctx.record_check("later", aged(20))
    ctx.ticks(420)
    ctx.record_check("in_the_end", aged(20))


def _restart(ctx: ScenarioContext) -> None:
    """A forced chunk in a dimension nobody goes to is still going after a restart."""
    ask = ctx.ask
    _calm(ctx)
    there = "execute in the_nether run "
    ask(there + "forceload add 1000 1000")
    ctx.ticks(80)
    ask(there + "fill 997 99 997 1003 103 1003 stone")
    ask(there + "fill 998 100 998 1002 102 1002 air")
    ask(there + "summon pig 1000.5 100 1000.5 {Tags:[pig],Age:-9000,Invulnerable:1b}")
    for name in ("before", "after"):
        was = _number(ask("data get entity @e[tag=pig,limit=1] Age"))
        ctx.ticks(40)
        now = _number(ask("data get entity @e[tag=pig,limit=1] Age"))
        ctx.record_check(name, None not in (was, now) and now - was >= 40)
        if name == "before":
            ctx.restart_and_reconnect()
            ctx.ticks(100)


def _golems(ctx: ScenarioContext) -> None:
    """Villagers who see a zombie call a golem, without anybody watching."""
    ask = ctx.ask
    _calm(ctx)
    ask("tp OracleA 1000 140 1000")
    ctx.ticks(50)
    ask("forceload add 984 984 1015 1015")
    ask("fill 990 129 990 1010 129 1010 grass_block")
    ask("fill 996 135 996 1010 135 1004 stone")
    ask("fill 998 130 998 1002 130 1002 oak_fence")
    ask("fill 999 130 999 1001 130 1001 air")
    ask("fill 1005 130 999 1007 130 1001 oak_fence")
    ask("setblock 1006 130 1000 air")
    for i in range(4):
        ask(f'summon villager {999 + i % 3}.5 130 {999 + i // 3}.5 {{Brain:{{memories:{{"minecraft:last_slept":{{value:1L}}}}}}}}')
    ask(AWAY)
    ctx.ticks(UNLOADED)
    ctx.record_check("before", "pass" in str(ask("execute if entity @e[type=iron_golem]")))
    ask("summon zombie 1006.5 130 1000.5 {PersistenceRequired:1b}")
    ctx.ticks(500)
    ctx.record_check("after", "pass" in str(ask("execute if entity @e[type=iron_golem]")))


def get_scenarios() -> list[Scenario]:
    def make(name: str, run, **kw) -> Scenario:
        return Scenario(id=f"alone_{name}", category="alone", description=f"With no player near: {name}", run_fn=run, use_tick_freeze=False, needs_fresh_server=True, **kw)

    return [
        make("spawn", _spawn(2)),
        make("spawn_off", _spawn(0)),
        make("spawn_wide", _spawn(3)),
        make("forced", _forced),
        make("pearl", _pearl),
        make("portal", _portal),
        make("restart", _restart),
        make("golems", _golems, difficulty="normal"),
    ]
