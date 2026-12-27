"""What players do that advancements ask for, and what else comes of it: honey slides, soft landings, stolen bees."""

from __future__ import annotations

from typing import Callable

from harness.dsl import Scenario, ScenarioContext
from scenarios.beasts import ME, one, sounds, yard
from scenarios.villagers import Yard

KEPT = "PersistenceRequired:1b"


def _has(y: Yard, name: str) -> bool:
    return any("pass" in s.lower() for s in y.ask(f"execute if entity @a[name={ME},advancements={{{name}=true}}]"))


def _begins(ctx: ScenarioContext, floor: str = "stone") -> Yard:
    y = yard(ctx, floor)
    ctx.ask(f"advancement revoke {ME} everything")
    ctx.step_ticks(2)
    return y


def _at(ctx: ScenarioContext, y: Yard, x: float, h: float, z: float, yaw: float = 0, pitch: float = 0, ground: bool = True) -> None:
    y.ask(f"tp {ME} {y.rel(x, h, z)} {yaw} {pitch}")
    ctx.bot.drain(0.1)
    ctx.bot.send_move(ctx.ox + x, ctx.oy + h, ctx.oz + z, yaw, pitch, ground)


def _honey(ctx: ScenarioContext) -> None:
    """Down the side of a honey block, slowly and unharmed; mobs and things do the same."""
    y = _begins(ctx)
    y.ask(f"fill {y.rel(3, 0, 0)} {y.rel(3, 3, 0)} honey_block")
    y.check("before", _has(y, "adventure/honey_block_slide"))
    _at(ctx, y, 2.75, 2.0, 0.5, ground=False)
    y.check("slides", y.until(lambda: _has(y, "adventure/honey_block_slide"), 100, 5))
    _at(ctx, y, -6.5, 0, -6.5)
    ctx.bot.events.clear()
    y.ask(f"summon item {y.rel(2.937, 3.5, 0.5)} {{Item:{{id:stone}}}}")
    y.ask(f"summon pig {y.rel(2.63, 2.9, 0.5)} {{{KEPT},NoAI:0b,Silent:0b,attributes:[{{id:movement_speed,base:0d}}]}}")
    ctx.step_ticks(12)
    fell = lambda kind: round(float(y.get("Pos[1]", one(kind)).split()[-1].rstrip("d)")) - ctx.oy, 1)
    y.check("item", fell("item"))
    y.check("speed", y.get("Motion[1]", one("item")))
    y.check("lands", y.until(lambda: fell("pig") == 0, 100, 5))
    y.check("unharmed", y.get("Health", one("pig")))


def _soft(ctx: ScenarioContext) -> None:
    """Falling back to where a wind charge caught somebody does no harm; further down it does."""
    y = _begins(ctx)
    ctx.ask("gamerule naturalRegeneration false")
    ctx.ask(f"gamemode survival {ME}")
    ctx.ask(f"effect give {ME} instant_health 1 5 true")
    _at(ctx, y, 0.5, 0, 0.5, 0, 90)
    y.check("none", y.get("current_explosion_impact_pos", ME))
    ctx.ask(f"item replace entity {ME} weapon.mainhand with wind_charge 4")
    ctx.step_ticks(2)
    ctx.bot.send_use_item(0, 0, 90)
    y.check("thrown", y.until(lambda: "nothing_found" not in y.get("current_explosion_impact_pos", ME), 60, 1))
    y.check("place", y.get("current_explosion_impact_pos", ME))
    y.check("soft", y.get("ignore_fall_damage_from_current_explosion", ME))
    for h in (4, 8, 12, 15):
        ctx.bot.send_move(ctx.ox + 0.5, ctx.oy + h, ctx.oz + 0.5, 0, 90, False)
        ctx.step_ticks(1)
    ctx.bot.send_move(ctx.ox + 0.5, ctx.oy + 14.5, ctx.oz + 0.5, 0, 90, False)
    ctx.step_ticks(2)
    y.check("rockets", _has(y, "adventure/who_needs_rockets"))
    for h in (8, 1):
        ctx.bot.send_move(ctx.ox + 0.5, ctx.oy + h, ctx.oz + 0.5, 0, 90, False)
        ctx.step_ticks(1)
    ctx.bot.send_move(ctx.ox + 0.5, ctx.oy, ctx.oz + 0.5, 0, 90, True)
    ctx.step_ticks(2)
    y.check("unharmed", y.get("Health", ME))
    ctx.step_ticks(45)
    ctx.bot.send_move(ctx.ox + 0.5, ctx.oy, ctx.oz + 0.6, 0, 90, True)
    ctx.step_ticks(2)
    y.check("over", y.get("current_explosion_impact_pos", ME))
    # The same fall without it
    for h in (6, 12, 6, 1):
        ctx.bot.send_move(ctx.ox + 0.5, ctx.oy + h, ctx.oz + 0.5, 0, 90, False)
        ctx.step_ticks(1)
    ctx.bot.send_move(ctx.ox + 0.5, ctx.oy, ctx.oz + 0.5, 0, 90, True)
    ctx.step_ticks(2)
    y.check("harmed", y.get("Health", ME))
    ctx.ask("gamerule naturalRegeneration true")
    ctx.ask(f"effect give {ME} instant_health 1 5 true")
    ctx.ask(f"gamemode creative {ME}")


def _bees(ctx: ScenarioContext) -> None:
    y = _begins(ctx)
    ctx.ask(f"gamemode survival {ME}")
    bee = "{entity_data:{id:bee},min_ticks_in_hive:6000,ticks_in_hive:0}"
    for name, n, tool in (("two", 2, "diamond_axe[enchantments={silk_touch:1,efficiency:5}]"), ("three", 3, "diamond_axe[enchantments={silk_touch:1,efficiency:5}]")):
        y.ask(f"setblock {y.rel(0, 0, 2)} bee_nest{{bees:[{','.join([bee] * n)}]}}")
        _at(ctx, y, 0.5, 0, 0.5)
        ctx.ask(f"item replace entity {ME} weapon.mainhand with {tool}")
        ctx.step_ticks(2)
        x, h, z = ctx.abs_pos(0, 0, 2)
        ctx.bot.send_dig(x, h, z, 0)
        ctx.step_ticks(12)
        ctx.bot.send_dig(x, h, z, 2)
        ctx.step_ticks(2)
        y.check(name, [ctx.get_block(0, 0, 2).split("[")[0], _has(y, "husbandry/silk_touch_nest")])
    ctx.ask(f"gamemode creative {ME}")
    ctx.ask("kill @e[type=!player]")


def _brew(ctx: ScenarioContext) -> None:
    y = _begins(ctx)
    ctx.ask(f"gamemode survival {ME}")
    y.ask(f"setblock {y.rel(0, 0, 2)} brewing_stand{{Items:[{{Slot:1b,id:potion,count:1,components:{{potion_contents:{{potion:strength}}}}}}]}}")
    _at(ctx, y, 0.5, 0, 0.5)
    x, h, z = ctx.abs_pos(0, 0, 2)
    ctx.bot.send_place(x, h, z)
    ctx.step_ticks(3)
    ctx.bot.drain(0.1)
    y.check("opened", _has(y, "nether/brew_potion"))
    ctx.bot.send_container_click(ctx.bot.open_window_id, 0)
    ctx.step_ticks(2)
    y.check("empty_slot", _has(y, "nether/brew_potion"))
    ctx.bot.send_container_click(ctx.bot.open_window_id, 1)
    ctx.step_ticks(2)
    y.check("taken", _has(y, "nether/brew_potion"))
    ctx.bot.send_container_close(ctx.bot.open_window_id)
    ctx.step_ticks(2)
    ctx.ask(f"gamemode creative {ME}")


def _shoots(ctx: ScenarioContext) -> None:
    """One bolt for a pillager, and one for two phantoms."""
    y = _begins(ctx)
    _at(ctx, y, 0.5, 0, -5.5)
    crossbow = lambda more="": f"item replace entity {ME} weapon.mainhand with crossbow[charged_projectiles=[{{id:arrow}}]{more}]"
    y.ask(f"summon pillager {y.rel(0.5, 0, -1.5)} {{{KEPT},NoAI:1b,Health:1f}}")
    ctx.ask(crossbow())
    ctx.step_ticks(2)
    ctx.bot.send_use_item(0, 0, 0)
    y.check("pillager", y.until(lambda: _has(y, "adventure/whos_the_pillager_now"), 40, 2))
    ctx.ask("time set 18000")
    for z in (-4.0, -3.0):
        y.ask(f"summon phantom {y.rel(0.5, 1.4, z)} {{{KEPT},NoAI:1b,Health:1f}}")
    ctx.ask(crossbow(",enchantments={piercing:2}"))
    ctx.step_ticks(2)
    ctx.bot.send_use_item(0, 0, 0)
    y.check("birds", y.until(lambda: _has(y, "adventure/two_birds_one_arrow"), 40, 2))
    y.check("left", y.count("phantom"))


def _looks(ctx: ScenarioContext) -> None:
    y = _begins(ctx)
    _at(ctx, y, 0.5, 0, -5.5)
    y.ask(f"summon parrot {y.rel(0.5, 1.2, -1.5)} {{{KEPT},NoAI:1b,NoGravity:1b}}")
    ctx.ask(f"item replace entity {ME} weapon.mainhand with spyglass")
    ctx.step_ticks(2)
    y.check("holding", _has(y, "adventure/spyglass_at_parrot"))
    ctx.bot.send_use_item(0, 0, 0)
    ctx.step_ticks(3)
    y.check("looking", _has(y, "adventure/spyglass_at_parrot"))
    ctx.bot.send_dig(0, 0, 0, 5, 0)
    ctx.step_ticks(1)


def _strider(ctx: ScenarioContext) -> None:
    y = _begins(ctx)
    ctx.ask(f"gamemode survival {ME}")
    y.ask(f"summon strider {y.rel(0.5, 0, 0.5)} {{{KEPT},NoAI:1b,equipment:{{saddle:{{id:saddle}}}}}}")
    y.ask(f"ride {ME} mount {one('strider')}")
    ctx.ask(f"item replace entity {ME} weapon.mainhand with warped_fungus_on_a_stick")
    ctx.step_ticks(2)
    y.check("riding", _has(y, "nether/ride_strider"))
    ctx.bot.send_use_item(0)
    ctx.step_ticks(2)
    y.check("steering", _has(y, "nether/ride_strider"))
    y.check("worn", y.get("SelectedItem.components", ME))
    y.ask(f"ride {ME} dismount")
    ctx.ask(f"gamemode creative {ME}")


def _gives(ctx: ScenarioContext) -> None:
    """Gold for a piglin that is thrown, not handed over; and what allays bring."""
    y = _begins(ctx)
    ctx.ask(f"gamemode survival {ME}")
    y.ask(f"summon piglin {y.rel(0.5, 0, 2.5)} {{{KEPT},IsImmuneToZombification:1b,CanPickUpLoot:1b}}")
    _at(ctx, y, 0.5, 0, -1.5)
    ctx.ask(f"item replace entity {ME} weapon.mainhand with gold_ingot 3")
    ctx.step_ticks(2)
    ctx.bot.send_dig(0, 0, 0, 4, 0)
    ctx.step_ticks(2)
    thrower = y.get("Thrower", one("item"))
    y.check("thrower", thrower.split("[I;")[-1] == y.get("UUID", ME).split("[I;")[-1])
    y.ask(f"tp {one('item')} {y.rel(0.5, 0, 2.5)}")
    ctx.ask(f"clear {ME}")
    y.check("distracted", y.until(lambda: _has(y, "nether/distract_piglin"), 200, 5))
    ctx.ask("kill @e[type=!player]")
    me = y.get("UUID", ME).split(", ", 1)[-1].rstrip(")")
    y.ask(
        f"summon allay {y.rel(0.5, 1, 0.5)} {{{KEPT},CanPickUpLoot:1b,equipment:{{mainhand:{{id:cookie}}}},"
        f'Inventory:[{{id:cookie,count:1}}],Brain:{{memories:{{"minecraft:liked_player":{{value:{me}}}}}}}}}'
    )
    y.check("delivered", y.until(lambda: _has(y, "husbandry/allay_deliver_item_to_player"), 600, 10))
    ctx.ask(f"gamemode creative {ME}")
    ctx.ask(f"clear {ME}")


def _spreads(ctx: ScenarioContext) -> None:
    y = _begins(ctx)
    y.put(0, -1, 0, "sculk_catalyst")
    y.ask(f"summon zombie {y.rel(0.5, 0, 0.5)} {{{KEPT},NoAI:1b,Health:5f}}")
    ctx.step_ticks(2)
    y.ask(f"damage {one('zombie')} 100 player_attack by {ME}")
    ctx.step_ticks(3)
    y.check("spreads", _has(y, "adventure/kill_mob_near_sculk_catalyst"))


def _breath(ctx: ScenarioContext) -> None:
    """Dragon's breath in a bottle, as long as it is a dragon's."""
    y = _begins(ctx)
    _at(ctx, y, 0.5, 0, 0.5)
    y.ask(f"summon ender_dragon {y.rel(0.5, 30, 0.5)} {{NoAI:1b,DragonPhase:10}}")
    owner = y.get("UUID", one("ender_dragon")).split(", ", 1)[-1].rstrip(")")
    cloud = "Duration:2000,WaitTime:1000,Radius:3f"
    for name, more in (("nobodys", ""), ("dragons", f",Owner:{owner}")):
        y.ask(f"summon area_effect_cloud {y.rel(1.5, 0, 0.5)} {{{cloud}{more}}}")
        ctx.ask(f"clear {ME}")
        ctx.ask(f"item replace entity {ME} weapon.mainhand with glass_bottle")
        ctx.step_ticks(2)
        ctx.bot.events.clear()
        ctx.bot.send_use_item(0, 0, -60)
        ctx.step_ticks(2)
        ctx.bot.drain(0.05)
        kinds = [k for k in ("dragon_breath", "glass_bottle", "potion") if any("pass" in s.lower() for s in y.ask(f"execute if items entity {ME} container.* {k}"))]
        y.check(name, [kinds, y.get("Radius", one("area_effect_cloud")), sounds(ctx, "bottle")])
        y.ask("kill @e[type=area_effect_cloud]")
    y.ask("kill @e[type=!player]")


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Callable[[ScenarioContext], None]) -> Scenario:
        return Scenario(id=f"deeds_{name}", category="advancements", description=f"Deeds: {name}", run_fn=run)

    return [
        make("honey", _honey),
        make("soft", _soft),
        make("bees", _bees),
        make("brew", _brew),
        make("shoots", _shoots),
        make("looks", _looks),
        make("strider", _strider),
        make("gives", _gives),
        make("spreads", _spreads),
        make("breath", _breath),
    ]
