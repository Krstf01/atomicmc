"""Hand-written Persistence, Save-All, Restart & Anvil .mca NBT scenarios (10 scenarios)."""

from __future__ import annotations

import re

from harness.dsl import Scenario, ScenarioContext


def _sc_persist_player_inventory_and_components(ctx: ScenarioContext) -> None:
    """Player inventory including enchanted sword + renamed stack persists identically across restart."""
    ctx.give("diamond_sword", 1)
    ctx.select_hotbar_item("diamond_sword")
    ctx.cmd(f"enchant {ctx.bot.username} sharpness 5")
    ctx.cmd(f"enchant {ctx.bot.username} unbreaking 3")
    ctx.give('apple[minecraft:custom_name=\'"SavedApple"\']', 12)
    ctx.give("shulker_box", 1)
    ctx.step_ticks(4)
    before = ctx.snapshot_inventory()
    ctx.restart_and_reconnect()
    after = ctx.snapshot_inventory()
    ctx.record_check("inventory_before_restart", before, kind="exact")
    ctx.record_check("inventory_after_restart", after, kind="exact")


def _sc_persist_player_vitals_xp_effects(ctx: ScenarioContext) -> None:
    """Player HP, food, XP level/points, and active potion effects survive server restart."""
    ctx.cmd(f"damage {ctx.bot.username} 7 minecraft:generic")
    ctx.cmd(f"xp set {ctx.bot.username} 15 levels")
    ctx.cmd(f"xp add {ctx.bot.username} 12 points")
    ctx.cmd(f"effect give {ctx.bot.username} speed 200 1 true")
    ctx.step_ticks(4)
    ctx.restart_and_reconnect()
    ctx.record_check("hp_after_restart", ctx.bot.health, kind="tolerance", eps=0.01)
    ctx.record_check("xp_after_restart", {"level": ctx.bot.xp_level, "total": ctx.bot.xp_total}, kind="exact")
    ctx.record_check("speed_effect_persisted", "minecraft:speed" in ctx.bot.active_effects, kind="exact")


def _sc_persist_flying(ctx: ScenarioContext) -> None:
    """Who flies in creative still does after a restart; survival takes it away."""
    name = ctx.bot.username
    query = f"data get entity {name} abilities.flying"
    flying = {}
    for mode in ("creative", "survival"):
        ctx.cmd("gamemode creative " + name)
        ctx.bot.send_abilities(flying=True)
        ctx.step_ticks(4)
        ctx.cmd(f"gamemode {mode} {name}")
        ctx.step_ticks(2)
        ctx.restart_and_reconnect()
        ctx.step_ticks(2)
        flying[mode] = {"client": ctx.bot.abilities & 2 != 0, "server": ctx.cmd(query)}
    ctx.record_check("flying_after_restart", flying, kind="exact")


def _sc_persist_placed_blocks_and_states(ctx: ScenarioContext) -> None:
    """Placed directional blocks (stairs, slab, redstone repeater, waterlogged slab) survive restart."""
    ctx.setblock(2, 0, 0, "oak_stairs[facing=east,half=top,shape=straight]")
    ctx.setblock(3, 0, 0, "oak_slab[type=double,waterlogged=false]")
    ctx.setblock(4, 0, 0, "repeater[facing=south,delay=3,locked=false,powered=false]")
    ctx.setblock(5, 0, 0, "oak_log[axis=x]")
    ctx.step_ticks(4)
    ctx.restart_and_reconnect()
    ctx.cmd(f"tp {ctx.bot.username} {ctx.ox + 0.5} {ctx.oy} {ctx.oz + 0.5}")
    ctx.bot.send_move(ctx.ox + 0.5, float(ctx.oy), ctx.oz + 0.5, 0.0, 0.0, True)
    ctx.bot.drain_until(lambda c: (ctx.ox // 16, ctx.oz // 16) in c.chunks, timeout=5.0)
    ctx.bot.drain(0.2)
    states = {
        "stairs": ctx.get_block(2, 0, 0),
        "slab": ctx.get_block(3, 0, 0),
        "repeater": ctx.get_block(4, 0, 0),
        "log": ctx.get_block(5, 0, 0),
    }
    ctx.record_check("blocks_after_restart", states, kind="exact")


def _sc_persist_block_entities_chest_furnace_sign(ctx: ScenarioContext) -> None:
    """Chest contents, furnace inventory, and sign text persist across restart."""
    cx, cy, cz = ctx.setblock(2, 0, 0, "chest")
    fx, fy, fz = ctx.setblock(3, 0, 0, "furnace[facing=north]")
    sx, sy, sz = ctx.setblock(4, 0, 0, "oak_sign")
    ctx.cmd(f"item replace block {cx} {cy} {cz} container.0 with diamond 16")
    ctx.cmd(f"item replace block {cx} {cy} {cz} container.5 with emerald 7")
    ctx.cmd(f"item replace block {fx} {fy} {fz} container.0 with raw_iron 8")
    ctx.cmd(f"item replace block {fx} {fy} {fz} container.2 with iron_ingot 4")
    ctx.cmd(f'data merge block {sx} {sy} {sz} {{front_text:{{messages:[\'\"Parity\"\',\'\"Oracle\"\',\'\"Test\"\',\'\"1.21.8\"\']}}}}')
    ctx.step_ticks(4)
    ctx.restart_and_reconnect()
    chest_items = ctx.query_data_get(f"block {cx} {cy} {cz}", "Items")
    furnace_items = ctx.query_data_get(f"block {fx} {fy} {fz}", "Items")
    sign_front = ctx.query_data_get(f"block {sx} {sy} {sz}", "front_text.messages")
    ctx.record_check("chest_items_after_restart", chest_items, kind="exact")
    ctx.record_check("furnace_items_after_restart", furnace_items, kind="exact")
    ctx.record_check("sign_text_after_restart", sign_front, kind="exact")


def _sc_persist_entities_nbt_and_health(ctx: ScenarioContext) -> None:
    """Named cow with custom health and NoAI survives server restart intact."""
    ctx.summon("cow", 3.5, 0.0, 0.5, '{NoAI:1b,PersistenceRequired:1b,Health:6.0f,CustomName:\'"Bessie"\'}')
    ctx.step_ticks(4)
    ctx.restart_and_reconnect()
    hp = ctx.query_data_get("@e[type=cow,limit=1,sort=nearest]", "Health")
    cname = ctx.query_data_get("@e[type=cow,limit=1,sort=nearest]", "CustomName")
    ctx.record_check("cow_health_after_restart", hp, kind="exact")
    ctx.record_check("cow_name_after_restart", cname, kind="exact")


def _sc_persist_mca_region_blocks_and_be_nbt(ctx: ScenarioContext) -> None:
    """Direct Anvil .mca disk verification: save-all flushes exact block states and chest NBT to region/r.x.z.mca."""
    cx, cy, cz = ctx.setblock(2, 0, 0, "chest[facing=north,type=single,waterlogged=false]")
    ctx.setblock(3, 0, 0, "diamond_block")
    ctx.setblock(4, 0, 0, "oak_slab[type=top,waterlogged=false]")
    ctx.cmd(f"item replace block {cx} {cy} {cz} container.0 with netherite_ingot 5")
    ctx.step_ticks(4)
    mca = ctx.observe_mca_box(2, 0, 0, 4, 0, 0)
    ctx.record_check("mca_files_present", mca["mca_present"], kind="exact")
    ctx.record_check("mca_blocks", mca["blocks"], kind="exact")
    ctx.record_check("mca_block_entities", mca["block_entities"], kind="exact")


def _sc_persist_mca_entities_region_nbt(ctx: ScenarioContext) -> None:
    """Direct Anvil entities/r.x.z.mca verification: summoned pig persists in entity region file."""
    ctx.summon("pig", 3.5, 0.0, 0.5, "{NoAI:1b,PersistenceRequired:1b,Health:8.0f}")
    ctx.step_ticks(4)
    mca = ctx.observe_mca_box(2, -1, -1, 5, 2, 2)
    pig_entries = [
        {"id": e.get("id"), "Health": e.get("Health"), "NoAI": e.get("NoAI")}
        for e in mca["entities"]
        if e.get("id") == "minecraft:pig"
    ]
    ctx.record_check("mca_pig_entities", pig_entries, kind="exact")


def _sc_persist_ender_chest_across_restart(ctx: ScenarioContext) -> None:
    """Items stored in player's Ender Chest survive server restart."""
    ctx.cmd(f"item replace entity {ctx.bot.username} enderchest.0 with diamond 32")
    ctx.step_ticks(4)
    ctx.restart_and_reconnect()
    ec = ctx.query_data_get(f"entity {ctx.bot.username}", "EnderItems")
    ctx.record_check("ender_chest_after_restart", ec, kind="exact")


def _sc_persist_running_redstone(ctx: ScenarioContext) -> None:
    """Clocks and repeating command blocks go on after a restart, and whatever was not finished gets finished."""

    def is_block(x: int, y: int, z: int, block: str) -> bool:
        px, py, pz = ctx.abs_pos(x, y, z)
        return "pass" in str(ctx.ask(f"execute if block {px} {py} {pz} {block}"))

    def changes(x: int, y: int, z: int, block: str) -> bool:
        seen = set()
        for _ in range(100):
            seen.add(is_block(x, y, z, block))
            if len(seen) == 2:
                return True
            ctx.bot.drain(0.05)
        return False

    def running() -> dict:
        px, py, pz = ctx.abs_pos(-6, 0, -6)
        last = str(ctx.ask(f"data get block {px} {py} {pz} LastExecution"))
        ctx.ticks(10)
        runs = str(ctx.ask(f"data get block {px} {py} {pz} LastExecution")) != last
        px, py, pz = ctx.abs_pos(1, 0, -5)
        return {
            "command_block": runs,
            "repeaters": changes(4, 0, 1, "repeater[powered=true]"),
            "comparator": changes(-2, 0, -4, "redstone_wire[power=15]"),
            "observers": changes(-6, 0, 0, "observer[powered=true]"),
            "chest": ctx.query_data_get(f"block {px} {py} {pz}", "OutputSignal"),
        }

    ctx.cmd("gamerule commandBlockOutput false")
    ctx.setblock(-6, 0, -6, 'repeating_command_block{auto:1b,Command:"execute if block ~ ~ ~ stone"}')
    for x in (4, 5):
        ctx.setblock(x, 0, 0, "redstone_wire")
        ctx.setblock(x, 0, 3, "redstone_wire")
        for z in (1, 2):
            ctx.setblock(x, 0, z, f"repeater[facing={'north' if x == 4 else 'south'},delay=4]")
    ctx.setblock(3, 0, 0, "redstone_block")
    ctx.ticks(5)
    ctx.setblock(3, 0, 0, "air")
    ctx.setblock(-2, 0, -6, "redstone_block")
    ctx.setblock(-2, 0, -5, "comparator[facing=north,mode=subtract]")
    for x, z in ((-2, -4), (-1, -4), (-1, -5)):
        ctx.setblock(x, 0, z, "redstone_wire")
    ctx.setblock(1, 0, -6, 'chest{Items:[{Slot:0b,id:"minecraft:stone",count:64},{Slot:1b,id:"minecraft:stone",count:64}]}')
    ctx.setblock(1, 0, -5, "comparator[facing=north]")
    ctx.setblock(1, 0, -4, "redstone_wire")
    ctx.setblock(-6, 0, 0, "observer[facing=east]")
    ctx.setblock(-5, 0, 0, "observer[facing=west]")
    ctx.ticks(10)
    ctx.record_check("before_restart", running(), kind="exact")
    # The world is saved while these wait for their turn.
    ctx.setblock(3, 0, 6, "repeater[facing=west,delay=4]")
    ctx.setblock(6, 3, 6, "water")
    ctx.setblock(-1, 0, 6, "sticky_piston[facing=up]")
    ctx.setblock(-1, 1, 6, "stone")
    ctx.cmd("tick freeze")
    ctx.setblock(2, 0, 6, "redstone_block")
    ctx.setblock(-2, 0, 6, "redstone_block")
    ctx.cmd("tick step 1")
    ctx.bot.drain(0.3)
    bot, server = ctx.bot, ctx.server
    bot.close()
    server.restart(timeout=240.0)
    ctx.bot = type(bot).connect(bot.host, bot.port, username=bot.username, virtual_host=bot.virtual_host, view_distance=4)
    ctx.bot.drain(1.0)
    ctx.record_check("after_restart", running(), kind="exact")
    ctx.ticks(40)
    done = {
        "repeater": is_block(3, 0, 6, "repeater[powered=true]"),
        "water": is_block(6, 0, 6, "water"),
        "piston": is_block(-1, 1, 6, "piston_head"),
        "pushed": is_block(-1, 2, 6, "stone"),
    }
    ctx.record_check("finished_after_restart", done, kind="exact")


def get_scenarios() -> list[Scenario]:
    return [
        Scenario(id="persist_player_inventory", category="persistence", description="Player inventory & item components survive restart", run_fn=_sc_persist_player_inventory_and_components, needs_fresh_server=True),
        Scenario(id="persist_player_vitals_xp_effects", category="persistence", description="Player HP, XP, and active effects survive restart", run_fn=_sc_persist_player_vitals_xp_effects, needs_fresh_server=True),
        Scenario(id="persist_flying", category="persistence", description="Flying in creative survives restart", run_fn=_sc_persist_flying, needs_fresh_server=True),
        Scenario(id="persist_placed_blocks", category="persistence", description="Placed block states survive restart", run_fn=_sc_persist_placed_blocks_and_states, needs_fresh_server=True),
        Scenario(id="persist_block_entities", category="persistence", description="Chest, furnace, and sign block entities survive restart", run_fn=_sc_persist_block_entities_chest_furnace_sign, needs_fresh_server=True),
        Scenario(id="persist_entities_nbt", category="persistence", description="Summoned mob health & custom name survive restart", run_fn=_sc_persist_entities_nbt_and_health, needs_fresh_server=True),
        Scenario(id="persist_mca_blocks_be", category="persistence", description="Direct Anvil .mca block & block-entity NBT verification", run_fn=_sc_persist_mca_region_blocks_and_be_nbt, needs_fresh_server=True),
        Scenario(id="persist_mca_entities", category="persistence", description="Direct Anvil entities/*.mca NBT verification", run_fn=_sc_persist_mca_entities_region_nbt, needs_fresh_server=True),
        Scenario(id="persist_ender_chest", category="persistence", description="Player Ender Chest contents survive restart", run_fn=_sc_persist_ender_chest_across_restart, needs_fresh_server=True),
        Scenario(id="persist_running_redstone", category="persistence", description="Clocks and command blocks go on after a restart, pistons and repeaters finish", run_fn=_sc_persist_running_redstone, needs_fresh_server=True, use_tick_freeze=False),
    ]
