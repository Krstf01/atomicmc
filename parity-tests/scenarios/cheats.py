"""Clients that move as no honest one can, on a server that does not allow flight."""

from __future__ import annotations

import re
import time
from typing import Any, Callable

from harness.dsl import Scenario, ScenarioContext
from harness.mc_protocol import CB_PLAYER_POSITION, ProtocolClient

DISCONNECT = 0x1C
UP = 200.0


class Cheat:
    """A client of its own, high up in the air, that sends whatever it likes."""

    def __init__(self, ctx: ScenarioContext, n: int, ride: str | None = None, up: float = UP) -> None:
        self.ctx, self.name, self.kicked, self.pulled = ctx, f"Cheat{n}", None, 0
        self.bot = ProtocolClient.connect("127.0.0.1", ctx.server.port, username=self.name, virtual_host=ctx.server.tenant_host, view_distance=4)
        self.bot.packet_tap = self
        self.x, self.y, self.z = 1000.5 + n * 500, up, 0.5
        ctx.ask(f"gamemode survival {self.name}")
        ctx.ask(f"effect give {self.name} resistance 1000 4 true")
        ctx.ask(f"tp {self.name} {self.x} {self.y} {self.z} 0 0")
        self.bot.drain(0.8)
        self.ride = ride
        if ride:
            saddle = 'equipment:{saddle:{id:"saddle",count:1}},Tame:1b,' if "boat" not in ride else ""
            ctx.ask(f"execute at {self.name} run summon {ride} ~ ~ ~ {{{saddle}Tags:[\"{self.name}\"]}}")
            ctx.ask(f"ride {self.name} mount @e[tag={self.name},limit=1]")
        self.bot.drain(0.3)
        self.pulled = 0

    def add(self, pid: int, payload: bytes) -> None:
        if pid == DISCONNECT:
            self.kicked = re.search(rb"multiplayer\.[a-z._]+", payload)[0].decode()
        elif pid == CB_PLAYER_POSITION:
            self.pulled += 1

    def go(self, x: float, y: float, z: float = 0.0, ground: bool = False) -> None:
        """To a place seen from where it began."""
        if self.kicked:
            return
        try:
            to = (self.x + x, self.y + y, self.z + z)
            if self.ride:
                self.bot.send_move_vehicle(*to, on_ground=ground)
            else:
                self.bot.send_move(*to, on_ground=ground)
        except OSError:
            pass

    def hear(self) -> None:
        try:
            self.bot.drain(0.001)
        except (OSError, ConnectionError):
            pass


def _play(cheats: dict[str, tuple[Cheat, Callable[[Cheat, int], Any]]], ticks: int) -> None:
    start = time.monotonic()
    for i in range(ticks):
        for c, act in cheats.values():
            act(c, i)
            c.hear()
        time.sleep(max(0.0, start + (i + 1) * 0.05 - time.monotonic()))


def _hovers(ctx: ScenarioContext) -> None:
    """Who stays in the air, on foot or on something, and for how long."""
    still = lambda c, i: c.go(0, 0)  # noqa: E731
    dips = lambda c, i: c.go(0, -0.04 if i % 20 == 19 else 0)  # noqa: E731

    def falls(c: Cheat, i: int) -> None:
        c.go(0, -min(i * 0.8, 200.0))

    acts = [
        ("on_foot", None, still),
        ("says_it_stands", None, lambda c, i: c.go(0, 0, ground=True)),
        ("on_foot_dips", None, dips),
        ("on_foot_falls", None, falls),
        ("horse", "horse", still),
        ("horse_dips", "horse", dips),
        ("horse_falls", "horse", falls),
        ("boat", "oak_boat", still),
        ("boat_dips", "oak_boat", dips),
    ]
    cheats = {name: (Cheat(ctx, n, ride), act) for n, (name, ride, act) in enumerate(acts)}
    # What falls half as fast may stay up for twice as long.
    _play(cheats, 115)
    for name, (c, _) in cheats.items():
        ctx.record_check(f"{name}_six_seconds", c.kicked)
    _play(cheats, 85)
    for name, (c, _) in cheats.items():
        ctx.record_check(f"{name}_ten_seconds", c.kicked)
        c.bot.close()


def _walls(ctx: ScenarioContext) -> None:
    """Where those end up who go too far at once, or to the other side of a wall."""
    moves = [
        ("on_foot_far", None, 10.5, False),
        ("on_foot_near", None, 9.5, False),
        ("on_foot_wall", None, 4.0, True),
        ("horse_far", "horse", 20.5, False),
        ("horse_near", "horse", 15.0, False),
        ("horse_wall", "horse", 5.0, True),
        ("boat_far", "oak_boat", 20.5, False),
        ("boat_near", "oak_boat", 15.0, False),
        ("boat_wall", "oak_boat", 5.0, True),
    ]
    for n, (name, ride, far, wall) in enumerate(moves):
        c = Cheat(ctx, n + 20, ride)
        if wall:
            ctx.ask(f"execute at {c.name} run fill ~2 ~-3 ~-4 ~2 ~5 ~4 stone")
        # The first movement after a teleport is one to get over.
        c.go(0.1, 0)
        c.bot.drain(0.15)
        c.go(0, 0)
        c.bot.drain(0.15)
        c.go(far, 0)
        c.bot.drain(0.15)
        there = ctx.ask(f"execute positioned {c.x} {c.y} {c.z} if entity @a[name={c.name},distance=..4]")
        ctx.record_check(name, there)
        c.bot.close()


def get_scenarios() -> list[Scenario]:
    def make(name: str, run: Any) -> Scenario:
        return Scenario(id=f"cheats_{name}", category="cheats", description=f"Cheats: {name}", run_fn=run, use_tick_freeze=False, needs_fresh_server=True, meta={"allow_flight": False})

    return [make("hovers", _hovers), make("walls", _walls)]
