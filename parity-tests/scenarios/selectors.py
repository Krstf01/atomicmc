"""Selector options that ask the scoreboard, advancements and where somebody looks."""

from __future__ import annotations

from harness.dsl import Scenario, ScenarioContext
from scenarios.beasts import ME, swept

ASKED = [
    "@e[tag=s,scores={points=3}]", "@e[tag=s,scores={points=..3}]", "@e[tag=s,scores={points=4..,other=1}]", "@e[tag=s,scores={points=1..,other=..5}]",
    "@e[tag=s,scores={}]", "@e[tag=s,scores={nothing=1}]", "@a[scores={points=7}]", "@a[scores={points=8..}]",
    "@e[tag=s,team=red]", "@e[tag=s,team=!red]", "@e[tag=s,team=]", "@e[tag=s,team=!]", "@a[team=red]", "@e[tag=s,team=nobody]", "@e[tag=s,team=!red,team=!blue]",
    "@a[advancements={story/root=true}]", "@a[advancements={minecraft:story/root=false}]", "@a[advancements={story/mine_stone={get_stone=true}}]",
    "@a[advancements={story/mine_stone={get_stone=false},story/root=true}]", "@a[advancements={nowhere/at_all=true}]", "@a[advancements={nowhere/at_all=false}]",
    "@e[advancements={story/root=true}]", "@a[advancements={story/root={nonsense=true}}]", "@a[advancements={}]",
    "@e[tag=s,x_rotation=10..30]", "@e[tag=s,x_rotation=..0]", "@e[tag=s,x_rotation=-90..-1]", "@e[tag=s,y_rotation=80..100]", "@e[tag=s,y_rotation=170..-170]",
    "@e[tag=s,y_rotation=-10..10]", "@e[tag=s,y_rotation=350..]", "@e[tag=s,y_rotation=90]",
    "@e[tag=s,predicate=some:thing]", "@e[tag=s,predicate=!some:thing]",
    "@e[tag=s,scores={points=..100},team=!red,y_rotation=0..179,limit=1]",
]


def _options(ctx: ScenarioContext) -> None:
    ask = ctx.ask
    swept(ctx)
    ask(f"advancement revoke {ME} everything")
    for o in ("points", "other"):
        ask(f"scoreboard objectives add {o} dummy")
    for t in ("red", "blue"):
        ask(f"team add {t}")
    for i, (yaw, pitch, team) in enumerate(((0, 0, "red"), (90, 20, "blue"), (180, -45, ""), (-100, 89, "red"))):
        ask(f"summon armor_stand {ctx.ox + i} {ctx.oy} {ctx.oz + 2} {{Tags:[s,s{i}],Rotation:[{yaw}f,{pitch}f],CustomName:{i}}}")
        ask(f"scoreboard players set @e[tag=s{i}] points {i + 1}")
        if i % 2:
            ask(f"scoreboard players set @e[tag=s{i}] other {i * 2}")
        if team:
            ask(f"team join {team} @e[tag=s{i}]")
    ask(f"scoreboard players set {ME} points 7")
    ask(f"team join red {ME}")
    ask(f"advancement grant {ME} only story/root")
    ask(f"advancement grant {ME} only story/mine_stone")
    ctx.step_ticks(2)
    for a in ASKED:
        ctx.record_check(a, [ask(f"execute if entity {a}"), sorted(str(l) for l in ask(f"execute as {a} run data get entity @s Tags"))])
    ask(f"advancement revoke {ME} everything")
    ask(f"team leave {ME}")
    for t in ("red", "blue"):
        ask(f"team remove {t}")
    for o in ("points", "other"):
        ask(f"scoreboard objectives remove {o}")
    ask("kill @e[type=!player]")


def get_scenarios() -> list[Scenario]:
    return [Scenario(id="command_selector_options", category="commands", description="Options of selectors about more than where and what", run_fn=_options)]
