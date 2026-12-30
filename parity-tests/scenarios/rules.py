"""Game rules that matter rarely, `/locate poi`, and what withers do to what is around them."""

from __future__ import annotations

from typing import Any

from harness.dsl import Scenario, ScenarioContext


def _forks(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    x, y, z = ctx.abs_pos(2, 0, 2)
    for _ in range(3):
        ask(f"summon armor_stand {x} {y} {z}")
    lines = (
        "execute as @e[type=armor_stand] run scoreboard players add n runs 1",
        "execute positioned 0 0 0 run scoreboard players add n runs 1",
        "execute positioned 0 0 0 as @e[type=armor_stand] run scoreboard players add n runs 1",
        "execute as @e[type=armor_stand] at @s run scoreboard players add n runs 1",
        "execute as @e[type=cow] run scoreboard players add n runs 1",
        "execute if entity @e[type=armor_stand]",
        "execute align xyz if entity @e[type=armor_stand]",
        "execute in overworld anchored eyes run scoreboard players add n runs 1",
    )
    ask("scoreboard objectives add runs dummy")
    for most in (4, 3, 1, 0):
        ask(f"gamerule maxCommandForkCount {most}")
        for i, line in enumerate(lines):
            ask("scoreboard players set n runs 0")
            ctx.record_check(f"{most}_{i}", [ask(line), ask("scoreboard players get n runs")])
    ask("gamerule maxCommandForkCount 65536")
    ask("scoreboard objectives remove runs")


def _pearls(ctx: ScenarioContext) -> None:
    ask, bot = ctx.ask, ctx.bot
    ask("gamerule doImmediateRespawn false")
    for vanish in ("true", "false"):
        ask(f"gamerule enderPearlsVanishOnDeath {vanish}")
        ask("give OracleA ender_pearl")
        bot.send_set_held_slot(0)
        # The cooldown of the one before has to be over.
        ctx.ticks(30)
        bot.send_use_item(0, 0.0, -90.0)
        bot.drain(0.3)
        ctx.record_check(f"{vanish}_flies", ask("execute if entity @e[type=ender_pearl]"))
        ask("kill OracleA")
        bot.drain(0.3)
        ctx.record_check(f"{vanish}_after_death", ask("execute if entity @e[type=ender_pearl]"))
        ctx.respawn_if_dead()
        ask("kill @e[type=ender_pearl]")
    ask("gamerule enderPearlsVanishOnDeath true")


def _fire(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    x, y, z = ctx.abs_pos(400, 0, 0)
    x, z = x // 16 * 16, z // 16 * 16
    ask(f"forceload add {x} {z}")
    ctx.ticks(20)
    ask(f"fill {x} {y} {z} {x + 15} {y} {z} netherrack")
    for rule in ("false", "true"):
        ask(f"gamerule allowFireTicksAwayFromPlayer {rule}")
        ask(f"fill {x} {y + 1} {z} {x + 15} {y + 1} {z} fire[age=0]")
        ctx.ticks(300)
        young = [ask(f"execute if block {x + i} {y + 1} {z} fire[age=0]") for i in range(16)]
        ctx.record_check(rule, all("pass" in str(a) for a in young))
    ask("gamerule allowFireTicksAwayFromPlayer false")
    ask(f"fill {x} {y} {z} {x + 15} {y + 1} {z} air")
    ask("forceload remove all")


def _spectators(ctx: ScenarioContext) -> None:
    ask, bot = ctx.ask, ctx.bot
    ask("gamerule spectatorsGenerateChunks false")
    ask("gamemode spectator OracleA")
    x, y, z = ctx.abs_pos(3000, 0, 3000)
    far = (x // 16 + 3, z // 16 + 3)
    ask(f"tp OracleA {x} {y} {z}")
    bot.drain(3.0)
    ctx.record_check("looks_on", far in bot.chunks)
    ask("gamemode creative OracleA")
    bot.drain_until(lambda c: far in c.chunks, timeout=10.0)
    ctx.record_check("creative", far in bot.chunks)
    ask("gamerule spectatorsGenerateChunks true")


def _poi(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    x, y, z = ctx.abs_pos(3, 0, 2)
    for i, block in enumerate(("composter", "bell", "beehive", "lodestone", "lightning_rod", "water_cauldron[level=1]")):
        ask(f"setblock {x + i} {y} {z} {block}")
    ask(f"setblock {x} {y} {z + 3} red_bed[part=head,facing=north]")
    ask(f"setblock {x} {y} {z + 4} red_bed[part=foot,facing=north]")
    ctx.bot.drain(0.3)
    for what in ("farmer", "minecraft:meeting", "beehive", "lodestone", "lightning_rod", "leatherworker", "home", "nether_portal", "mason"):
        ctx.record_check(what, ask(f"locate poi {what}"))
    for tag in ("village", "bee_home", "acquirable_job_site"):
        ctx.record_check(f"tag_{tag}", ask(f"locate poi #{tag}"))
    ctx.record_check("unknown", ask("locate poi nothing"))
    ctx.record_check("unknown_tag", ask("locate poi #nothing"))
    ask(f"setblock {x} {y} {z} air")
    ctx.record_check("gone", ask("locate poi farmer"))
    ctx.record_check("far", ask(f"execute positioned {x + 250} {y} {z} run locate poi meeting"))
    ctx.record_check("too_far", ask(f"execute positioned {x + 260} {y} {z} run locate poi meeting"))


def _wither(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    ask("gamemode creative OracleA")
    x, y, z = ctx.abs_pos(0, 0, 5)
    ask(f"fill {x - 3} {y - 1} {z - 3} {x + 3} {y - 1} {z + 3} bedrock")
    ask(f"fill {x - 1} {y} {z - 1} {x + 1} {y + 3} {z + 1} dirt")
    ask(f"fill {x} {y} {z} {x} {y + 3} {z} air")
    ask(f"setblock {x + 1} {y} {z} bedrock")
    ask(f"summon wither {x + 0.5} {y} {z + 0.5} {{Tags:[w],Invul:60,Health:100f}}")
    ask("damage @e[tag=w,limit=1] 20")
    ctx.ticks(25)
    ctx.record_check("grows", ask("execute if entity @e[tag=w,nbt={Health:100f}]"))
    ctx.record_check("whole", ask(f"execute if block {x - 1} {y} {z} dirt"))
    ctx.ticks(50)
    ctx.record_check("charged", ask("data get entity @e[tag=w,limit=1] Invul"))
    ctx.record_check("exploded", ask(f"execute if block {x - 1} {y} {z} air"))
    ask("kill @e[tag=w]")
    ask("kill @e[type=item]")
    # One that is hurt breaks free. It cannot fly away before.
    ask(f"fill {x - 1} {y + 4} {z - 1} {x + 1} {y + 4} {z + 1} bedrock")
    ask(f"fill {x - 1} {y} {z - 1} {x + 1} {y + 3} {z + 1} dirt")
    ask(f"fill {x} {y} {z} {x} {y + 3} {z} air")
    ask(f"setblock {x + 1} {y} {z} bedrock")
    ask(f"summon wither {x + 0.5} {y} {z + 0.5} {{Tags:[w]}}")
    ctx.ticks(5)
    ctx.record_check("not_yet", ask(f"execute if block {x - 1} {y} {z} dirt"))
    ctx.bot.clear_capture()
    ask("damage @e[tag=w,limit=1] 5")
    ctx.ticks(30)
    ctx.record_check("free", ask(f"execute if block {x - 1} {y} {z} air"))
    ctx.record_check("bedrock", ask(f"execute if block {x + 1} {y} {z} bedrock"))
    ctx.record_check("sound", any(e["type"] == "level_event" and e["event_id"] == 1022 for e in ctx.bot.events))
    ask("kill @e[tag=w]")


def _wither_heard(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    ask("gamemode creative @a")
    x, y, z = ctx.abs_pos(0, 0, 5)
    bot = ctx.bot2
    for everybody in ("true", "false"):
        ask(f"gamerule globalSoundEvents {everybody}")
        for far in (50, 110):
            ask(f"tp OracleB {x + far} {y + 5} {z}")
            bot.drain(1.0)
            bot.clear_capture()
            ask(f"summon wither {x + 0.5} {y} {z + 0.5} {{Tags:[w],Invul:5}}")
            ctx.ticks(10)
            bot.drain(0.3)
            ctx.record_check(f"{everybody}_{far}", any(e["type"] == "level_event" and e["event_id"] == 1023 for e in bot.events))
            ask("kill @e[tag=w]")
    ask("gamerule globalSoundEvents true")


def _wither_built(ctx: ScenarioContext) -> None:
    ask, bot = ctx.ask, ctx.bot
    ask("gamemode creative OracleA")
    x, y, z = ctx.abs_pos(0, 0, 4)
    ask(f"setblock {x} {y} {z} soul_sand")
    ask(f"fill {x - 1} {y + 1} {z} {x + 1} {y + 1} {z} soul_sand")
    ask(f"setblock {x - 1} {y + 2} {z} wither_skeleton_skull")
    ask(f"setblock {x + 1} {y + 2} {z} wither_skeleton_skull")
    ask("give OracleA wither_skeleton_skull")
    bot.send_set_held_slot(0)
    bot.drain(0.2)
    bot.send_place(x, y + 1, z, 1)
    ctx.ticks(20)
    ctx.record_check("built", ask("execute if entity @e[type=wither]"))
    ask("damage @e[type=wither,limit=1] 50")
    ctx.ticks(215)
    ctx.record_check("charged", ask("data get entity @e[type=wither,limit=1] Invul"))
    ctx.record_check("full", ask("execute if entity @e[type=wither,nbt={Health:300f}]"))
    ask("damage @e[type=wither,limit=1] 50")
    ctx.record_check("hurt", ask("execute if entity @e[type=wither,nbt={Health:300f}]"))
    ask("kill @e[type=wither]")


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Any, **kw: Any) -> Scenario:
        kw = {"gamerules": {"doMobSpawning": "false"}, **kw}
        return Scenario(id=f"rules_{name}", category="rules", description=f"Rules and withers: {name}", run_fn=run, use_tick_freeze=False, **kw)

    return [
        make("forks", _forks),
        make("pearls", _pearls),
        make("fire", _fire),
        make("spectators", _spectators),
        make("poi", _poi),
        make("wither", _wither, difficulty="hard"),
        make("wither_heard", _wither_heard, difficulty="hard", needs_second_bot=True),
        make("wither_built", _wither_built, difficulty="hard"),
    ]
