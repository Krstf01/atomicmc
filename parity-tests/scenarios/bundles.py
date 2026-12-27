"""Bundles, what is left of things that held others, and harm to what does not live."""

from __future__ import annotations

import re
from typing import Callable

from harness.dsl import Scenario, ScenarioContext
from harness.registries import get_catalog
from scenarios.beasts import ME, sounds, yard
from scenarios.villagers import Yard


def _heard(ctx: ScenarioContext) -> list[str]:
    """What somebody else hears: who clicks makes the sounds itself."""
    ctx.bot2.drain(0.05)
    seen = [get_catalog().sound_name(e["sound"]) for e in ctx.bot2.events if e["type"] == "sound"]
    ctx.bot2.events.clear()
    return sorted(s for s in seen if s and "bundle" in s)


def _begin(ctx: ScenarioContext) -> Yard:
    y = yard(ctx, "stone")
    ctx.ask(f"gamemode survival {ME}")
    ctx.ask(f"tp {ME} {y.rel(0.5, 0, 0.5)} 0 0")
    ctx.ask(f"tp {ctx.bot2.username} {y.rel(3.5, 0, 0.5)}")
    ctx.step_ticks(3)
    ctx.bot2.drain(0.05)
    ctx.bot2.events.clear()
    return y


def _clicks(ctx: ScenarioContext, y: Yard, table: tuple) -> None:
    for name, slot, button, *mode in table:
        if name.startswith("pick"):
            ctx.bot.send_select_bundle_item(slot, button)
            continue
        ctx.bot.send_container_click(0, slot, button=button, mode=mode[0] if mode else 0)
        ctx.step_ticks(1)
        y.check(name, [ctx.snapshot_inventory(), _heard(ctx)])


def _fill(ctx: ScenarioContext, *stacks: str) -> None:
    for i, s in enumerate(stacks):
        ctx.ask(f"item replace entity {ME} hotbar.{i} with {s}")
    ctx.step_ticks(2)


def _onto(ctx: ScenarioContext) -> None:
    """Stacks clicked onto a bundle, and taken out of it."""
    y = _begin(ctx)
    _fill(ctx, "bundle", "stone 40", "ender_pearl 16", "stone 10", "diamond_sword", "shulker_box")
    _clicks(ctx, y, (
        ("take_stone", 37, 0), ("put_stone", 36, 0),
        ("take_pearls", 38, 0), ("put_pearls", 36, 0), ("back", 38, 0),
        ("take_more", 39, 0), ("full", 36, 0), ("back_too", 39, 0),
        ("out", 36, 1), ("in_a_slot", 40 + 2, 0), ("box", 41, 0), ("no_boxes", 36, 0), ("box_back", 41, 0),
        ("room", 39, 0), ("merges", 36, 0), ("sword", 40, 0), ("no_swords", 36, 0), ("sword_right", 36, 1),
    ))


def _with(ctx: ScenarioContext) -> None:
    """A bundle on the cursor sweeps up and lets go."""
    y = _begin(ctx)
    _fill(ctx, "red_bundle", "stone 40", "dirt 12", "cobblestone 30", "egg 16")
    _clicks(ctx, y, (
        ("holds", 36, 0), ("stone", 37, 0), ("dirt", 38, 0), ("some", 39, 0), ("full", 40, 0),
        ("lets_go", 37, 1), ("and_again", 38, 1), ("right_on_one", 39, 1),
    ))


def _picked(ctx: ScenarioContext) -> None:
    """The one pointed at comes out first."""
    y = _begin(ctx)
    _fill(ctx, "bundle[bundle_contents=[{id:stone,count:3},{id:dirt,count:4},{id:egg,count:2},{id:stick,count:5}]]")
    _clicks(ctx, y, (
        ("pick", 36, 2), ("third", 36, 1), ("put_down", 10, 0),
        ("pick", 36, 1), ("pick", 36, 1), ("twice_is_none", 36, 1), ("put_down_too", 11, 0),
        ("pick", 36, 9), ("out_of_range", 36, 1), ("last_down", 12, 0),
        ("pick", 36, 0), ("pick", 36, -1), ("up", 36, 0), ("down", 13, 0),
    ))


def _nested(ctx: ScenarioContext) -> None:
    y = _begin(ctx)
    _fill(ctx, "bundle", "blue_bundle[bundle_contents=[{id:stone,count:32}]]", "stone 64", "bee_nest[bees=[{entity_data:{id:bee},ticks_in_hive:0,min_ticks_in_hive:20}]]", "bundle")
    _clicks(ctx, y, (
        ("blue", 37, 0), ("in", 36, 0), ("stone", 38, 0), ("rest", 36, 0), ("rest_back", 38, 0),
        ("bees", 39, 0), ("weigh_all", 36, 0), ("alone", 40, 0), ("bees_back", 39, 0),
    ))


def _crafted(ctx: ScenarioContext) -> None:
    """What a workbench makes goes right into a bundle."""
    y = _begin(ctx)
    _fill(ctx, "bundle", "oak_log 3", "bundle[bundle_contents=[{id:stone,count:62}]]")
    _clicks(ctx, y, (
        ("logs", 37, 0), ("grid", 1, 0), ("holds", 36, 0), ("planks", 0, 0), ("more_planks", 0, 0), ("nothing_goes_there", 0, 1),
        ("bundle_down", 36, 0), ("full_one", 38, 0), ("no_room", 0, 0),
    ))


def _used(ctx: ScenarioContext) -> None:
    """Thrown out one after the other, faster after a while."""
    y = _begin(ctx)
    ids = ("stone", "dirt", "egg", "stick", "coal", "sand")
    _fill(ctx, "bundle[bundle_contents=[" + ",".join(f"{{id:{k},count:{n + 1}}}" for n, k in enumerate(ids)) + "]]")
    ctx.bot.send_set_held_slot(0)
    ctx.ask(f"tp {ME} {y.rel(0.5, 0, 0.5)} 0 -80")
    ctx.step_ticks(2)
    ctx.bot.send_use_item(0, 0, -80)
    l = []
    for _ in range(12):
        ctx.step_ticks(2)
        l.append(len(re.findall(r"count: ", y.get("SelectedItem", ME))))
    y.check("sounds", sorted(set(_heard(ctx))))
    y.check("ends_empty", l[-1])
    y.check("not_at_once", l[0] > l[-1] and l[4] == l[0])
    ctx.bot.send_dig(0, 0, 0, 5, 0)
    ctx.step_ticks(2)
    y.check("nothing_more", y.get("SelectedItem", ME))


def _left_behind(ctx: ScenarioContext) -> None:
    """Boxes and bundles that are destroyed give back what was in them."""
    y = yard(ctx, "obsidian")
    bundle = '{id:bundle,components:{"minecraft:bundle_contents":[{id:stone,count:3},{id:dirt,count:2}]}}'
    box = '{id:shulker_box,components:{"minecraft:container":[{slot:0,item:{id:stone,count:3}},{slot:5,item:{id:egg,count:1}}]}}'
    chest = '{id:chest,components:{"minecraft:container":[{slot:0,item:{id:stone,count:3}}]}}'
    stick = '{id:stick,components:{"minecraft:container":[{slot:0,item:{id:stone,count:3}}]}}'
    kinds = lambda: sorted(k for k in ("bundle", "stone", "dirt", "egg", "shulker_box", "chest", "stick") if y.count("item", f",nbt={{Item:{{id:'minecraft:{k}'}}}},distance=..30"))
    for name, item in (("bundle", bundle), ("box", box), ("chest", chest), ("stick", stick)):
        y.ask(f"summon item {y.rel(0.5, 0, 0.5)} {{Item:{item},PickupDelay:32767s}}")
        ctx.step_ticks(2)
        said = y.ask("damage @e[type=item,limit=1] 3")
        ctx.step_ticks(1)
        before = kinds()
        y.ask("damage @e[type=item,limit=1] 2")
        ctx.step_ticks(1)
        y.check(name, [said, before, kinds()])
        y.ask("kill @e[type=item]")
        ctx.step_ticks(2)
    y.ask(f"summon item {y.rel(0.5, 0, 0.5)} {{Item:{bundle},PickupDelay:32767s}}")
    y.ask(f"summon item {y.rel(0.5, 0, 0.5)} {{Item:{{id:nether_star}},PickupDelay:32767s}}")
    y.ask(f"summon experience_orb {y.rel(1.5, 0, 0.5)} {{Value:3}}")
    y.ask(f"summon experience_orb {y.rel(5.5, 0, 5.5)} {{Value:3}}")
    y.ask(f"summon tnt {y.rel(1.5, 0, 1.5)} {{fuse:2}}")
    ctx.step_ticks(4)
    y.check("blown_up", [kinds(), y.count("item"), y.count("experience_orb")])


def _objects(ctx: ScenarioContext) -> None:
    """`damage` on whatever is not alive."""
    y = yard(ctx, "obsidian")
    ctx.ask("gamerule doEntityDrops false")
    y.ask(f"fill {y.rel(-3, 0, 2)} {y.rel(3, 3, 2)} obsidian")
    for name, line, amount, kind in (
        ("minecart", "summon minecart {}", 3, "generic"),
        ("boat", "summon oak_boat {}", 5, "generic"),
        ("cart_burns", "summon minecart {}", 5, "in_fire"),
        ("tnt_cart", "summon tnt_minecart {} {{explosion_power:0f}}", 1, "generic"),
        ("safe_cart", "summon minecart {} {{Invulnerable:1b}}", 9, "generic"),
        ("safe_cart_void", "summon minecart {} {{Invulnerable:1b}}", 9, "out_of_world"),
        ("orb", "summon experience_orb {} {{Value:3}}", 3, "generic"),
        ("orb_gone", "summon experience_orb {} {{Value:3}}", 5, "generic"),
        ("painting", "summon painting {} {{variant:kebab,facing:2b}}", 1, "generic"),
        ("frame", "summon item_frame {} {{Facing:2b,Item:{{id:stone}}}}", 1, "generic"),
        ("frame_blast", "summon item_frame {} {{Facing:2b,Item:{{id:stone}}}}", 1, "explosion"),
        ("frame_fixed", "summon item_frame {} {{Facing:2b,Fixed:1b}}", 1, "generic"),
        ("crystal_blast", "summon end_crystal {}", 1, "explosion"),
        ("arrow", "summon arrow {} {{NoGravity:1b}}", 1, "generic"),
        ("bullet", "summon shulker_bullet {}", 1, "generic"),
        ("fireball", "summon fireball {}", 1, "generic"),
        ("tnt", "summon tnt {} {{fuse:100}}", 1, "generic"),
        ("sand", "summon falling_block {} {{BlockState:{{Name:sand}},NoGravity:1b}}", 1, "generic"),
        ("display", "summon item_display {}", 1, "generic"),
        ("interaction", "summon interaction {}", 1, "generic"),
        ("marker", "summon marker {}", 1, "generic"),
        ("cloud", "summon area_effect_cloud {} {{Duration:100}}", 1, "generic"),
        ("star", "summon item {} {{Item:{{id:nether_star}}}}", 9, "explosion"),
        ("ingot", "summon item {} {{Item:{{id:netherite_ingot}}}}", 9, "lava"),
        ("ingot_blast", "summon item {} {{Item:{{id:netherite_ingot}}}}", 4, "explosion"),
    ):
        y.ask(line.format(y.rel(0.5, 1, 1.5)))
        ctx.step_ticks(1)
        ctx.bot.events.clear()
        said = y.ask(f"damage @e[type=!player,limit=1] {amount} {kind}")
        ctx.step_ticks(1)
        y.check(name, [said, y.count("!player"), sounds(ctx, "painting", "frame", "bullet", "explode")])
        y.ask("kill @e[type=!player]")
        ctx.step_ticks(2)
    ctx.ask("gamerule doEntityDrops true")


def _wills(ctx: ScenarioContext) -> None:
    """Effects that wait for the end of who has them, when that is a player."""
    y = yard(ctx, "stone")
    ctx.ask("gamerule showDeathMessages false")
    for name in ("oozing", "weaving", "wind_charged"):
        ctx.ask(f"gamemode survival {ME}")
        ctx.ask(f"tp {ME} {y.rel(0.5, 0, 0.5)}")
        ctx.ask(f"effect give {ME} {name} 100 0")
        ctx.step_ticks(2)
        ctx.bot.events.clear()
        ctx.ask(f"kill {ME}")
        ctx.step_ticks(10)
        before = [y.count("slime"), y.get("active_effects", ME)[-40:]]
        ctx.step_ticks(15)
        ctx.bot.drain(0.1)
        n = sum(any("pass" in s for s in y.ask(f"execute if block {y.rel(a, h, b)} cobweb")) for a in (-1, 0, 1) for b in (-1, 0, 1) for h in (0, 1))
        y.check(name, [before[0], before[1].count("id"), y.count("slime"), 2 <= n <= 3, sounds(ctx, "wind_burst")])
        ctx.bot.send_client_command(0)
        ctx.step_ticks(5)
        ctx.bot.drain(0.2)
        ctx.fill(-2, 0, -2, 2, 2, 2, "air")
        y.ask("kill @e[type=!player]")
        ctx.step_ticks(22)
    ctx.ask("gamerule showDeathMessages true")


def _infested(ctx: ScenarioContext) -> None:
    y = yard(ctx, "stone")
    ctx.ask(f"gamemode survival {ME}")
    ctx.ask(f"tp {ME} {y.rel(0.5, 0, 0.5)}")
    ctx.ask(f"effect give {ME} infested infinite 0")
    ctx.ask(f"effect give {ME} regeneration infinite 9")
    for _ in range(60):
        ctx.ask(f"damage {ME} 1")
        ctx.step_ticks(11)
        if y.count("silverfish"):
            break
    y.check("comes_out", y.count("silverfish") > 0)


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Callable[[ScenarioContext], None], **more) -> Scenario:
        return Scenario(id=f"bundles_{name}", category="bundles", description=f"Bundles and things: {name.replace('_', ' ')}", run_fn=run, **more)

    two = {"needs_second_bot": True}
    return [
        make("onto", _onto, **two),
        make("with", _with, **two),
        make("picked", _picked, **two),
        make("nested", _nested, **two),
        make("crafted", _crafted, **two),
        make("used", _used, **two),
        make("left_behind", _left_behind),
        make("objects", _objects),
        make("wills", _wills),
        make("infested", _infested),
    ]
