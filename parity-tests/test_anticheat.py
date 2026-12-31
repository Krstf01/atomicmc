"""Acceptance test of the plugin `anticheat`: honest clients never notice it, cheating ones get nowhere.

The honest ones move like the vanilla client: the same speed, friction, gravity and steps."""

import math
import select
import shutil
import subprocess
import time
import unittest
from pathlib import Path

import test_layout as layout
from harness import mc_protocol as mc

PLUGINS = Path(__file__).resolve().parent.parent / "plugins"
TARGET = "wasm32-unknown-unknown"
FLOOR = -60.0
EXPLODE, MOTION, MOVE_VEHICLE = 0x20, 0x5E, 0x32


class Body:
    """A client that knows the blocks of its lane and how players move among them."""

    def __init__(self, test, admin, n):
        self.name, self.boxes, self.pulled, self.highest = f"Mover{n}", [], 0, FLOOR
        self.x, self.y, self.z = n * 100 + 0.5, FLOOR, 0.5
        self.v, self.ground, self.speed, self.jump, self.sprints = [0.0] * 3, True, 0.1, 0.42, False
        self.admin, self.test, self.x0 = admin, test, n * 100
        self.bot = test.connect(self.name)
        self.bot.packet_tap = self
        self.mail, self.delay, self.answers = [], 0.0, False
        x = self.x0
        self.run(f"forceload add {x - 4} -16 {x + 4} 130", "forceload")
        self.run(f"effect give {self.name} resistance 1000 4 true", "effect")
        self.run(f"tp {self.name} {self.x} {self.y} {self.z} 0 0", "teleport")
        for z in range(-10, 130, 35):
            admin.send_command(f"fill {x - 4} -60 {z} {x + 4} -35 {z + 34} air")
        admin.drain(0.2)
        self.bot.drain(0.6)
        self.pulled = 0

    def run(self, command, expected):
        self.test.command(self.admin, command, expected)

    def box(self, y0, z0, y1, z1, block, slip=0.6, state="", solid=True):
        """Blocks across the lane, for the server and for the client."""
        x = self.x0
        self.admin.send_command(f"fill {x - 3} {math.floor(y0)} {z0} {x + 3} {math.ceil(y1) - 1} {z1 - 1} {block}{state}")
        self.admin.drain(0.05)
        if solid:
            self.boxes.append((y0, z0, y1, z1, slip))

    def add(self, pid, payload):
        r = mc.PacketReader(payload)
        if pid == mc.CB_PLAYER_POSITION:
            self.pulled += 1
            r.read_varint()
            self.x, self.y, self.z = r.read_f64(), r.read_f64(), r.read_f64()
            self.v = [0.0] * 3
            self.answers = True
        elif pid == MOTION and r.read_varint() == self.bot.entity_id:
            self.v = [r.read_i16() / 8000 for _ in range(3)]
        elif pid == EXPLODE:
            r.read_bytes(24)
            if r.read_bool():
                self.v = [a + r.read_f64() for a in self.v]
        elif pid == MOVE_VEHICLE:
            self.pulled += 1
            self.x, self.y, self.z = r.read_f64(), r.read_f64(), r.read_f64()
            self.v = [0.0] * 3
            self.bot.send_move_vehicle(self.x, self.y, self.z, on_ground=False)

    def solids(self):
        yield (-1000.0, -1e6, FLOOR, 1e6, 0.6)
        yield from self.boxes

    def collide(self, y, z, dy, dz):
        for y0, z0, y1, z1, _ in self.solids():
            if z + 0.3 > z0 + 1e-7 and z - 0.3 < z1 - 1e-7:
                if dy < 0 and y >= y1 - 1e-7:
                    dy = max(dy, y1 - y)
                elif dy > 0 and y + 1.8 <= y0 + 1e-7:
                    dy = min(dy, y0 - y - 1.8)
        y += dy
        for y0, z0, y1, z1, _ in self.solids():
            if y + 1.8 > y0 + 1e-7 and y < y1 - 1e-7:
                if dz > 0 and z + 0.3 <= z0 + 1e-7:
                    dz = min(dz, z0 - z - 0.3)
                elif dz < 0 and z - 0.3 >= z1 - 1e-7:
                    dz = max(dz, z1 - z + 0.3)
        return dy, dz

    def tick(self, ahead=1.0, sprint=True, jump=False):
        """One tick of `LivingEntity.travel`, straight to the south."""
        v = [0.0 if abs(a) < 0.003 else a for a in self.v]
        if sprint != self.sprints:
            self.sprints = sprint
            self.bot.send_player_command(1 if sprint else 2)
        slip = 1.0
        if self.ground:
            slip = next((s for y0, z0, y1, z1, s in reversed(list(self.solids())) if y0 <= self.y - 0.5 < y1 and z0 <= self.z < z1), 0.6)
            if jump:
                v[1] = max(v[1], self.jump)
                if sprint:
                    v[2] += 0.2
        speed = self.speed * (1.3 if sprint else 1.0)
        keys = speed * 0.21600002 / slip ** 3 if self.ground else 0.02 * (1.3 if sprint else 1.0)
        v[2] += ahead * 0.98 * keys
        dy, dz = self.collide(self.y, self.z, v[1], v[2])
        if abs(dz - v[2]) > 1e-9 and (self.ground or dy != v[1] and v[1] < 0):
            up, _ = self.collide(self.y, self.z, 0.6, 0.0)
            _, over = self.collide(self.y + up, self.z, 0.0, v[2])
            if abs(over) > abs(dz):
                down, _ = self.collide(self.y + up, self.z + over, -up, 0.0)
                dy, dz = up + down, over
        landed = dy != v[1] and v[1] < 0
        wall = abs(dz - v[2]) > 1e-9
        before = self.v
        self.x, self.y, self.z = self.x + v[0], self.y + dy, self.z + dz
        if dy != v[1]:
            v[1] = 0.0
        if wall:
            v[2] = 0.0
        self.v = [v[0] * slip * 0.91, (v[1] - 0.08) * 0.98, v[2] * slip * 0.91]
        self.ground = landed
        self.send()
        return before

    def send(self, wait=True):
        self.bot.send_move(self.x, self.y, self.z, on_ground=self.ground)
        self.bot.send_tick_end()

    def hear(self):
        """Reads what is there. Only for a connection that has something."""
        packet = self.bot._recv_packet(timeout=0.001)
        while packet is not None:
            self.mail.append((time.monotonic() + self.delay, packet))
            packet = self.bot._try_pop_packet()
        self.read()

    def read(self):
        """Takes in what has arrived. Like the game, it answers a teleport with a movement of its own."""
        while self.mail and self.mail[0][0] <= time.monotonic():
            self.bot._handle_play_packet(*self.mail.pop(0)[1])
            if self.answers:
                self.answers = False
                self.bot.send_move(self.x, self.y, self.z, 0.0, 0.0, on_ground=False)


def play(bodies, ticks, act):
    """Lets everybody act once per tick. One wait is for all of them: on Windows even the shortest takes 15 ms."""
    socks = {b.bot.sock: b for b in bodies}
    start = time.monotonic()
    for i in range(ticks):
        for b in bodies:
            b.read()
            act(b, i)
            b.highest = max(b.highest, b.y)
        left = 0.0
        while True:
            for sock in select.select(list(socks), [], [], left)[0]:
                socks[sock].hear()
            left = start + (i + 1) * 0.05 - time.monotonic()
            if left <= 0:
                break
    took = (time.monotonic() - start) / ticks
    assert took < 0.07, f"a tick took {took * 1000:.0f} ms instead of 50, so this says nothing about the plugin"
    end = time.monotonic() + 0.2 + max(b.delay for b in bodies)
    while (left := end - time.monotonic()) > 0:
        for sock in select.select(list(socks), [], [], min(left, 0.02))[0]:
            socks[sock].hear()
        for b in bodies:
            b.read()


class AnticheatTest(layout.ServerTest):
    @classmethod
    def setUpClass(cls):
        subprocess.run(["cargo", "build", "--release", "--locked", "--target", TARGET, "-p", "anticheat"], cwd=PLUGINS, check=True)

    def begin(self, plugin=True, **config):
        """A flat server where Paper's own kick for hovering does not get in the way."""
        (self.root / "plugins").mkdir()
        shutil.copyfile(PLUGINS / "target" / TARGET / "release/anticheat.wasm", self.root / "plugins/anticheat.wasm")
        settings = "".join(f"{k} = {str(v).lower()}\n" for k, v in config.items())
        (self.root / "server.toml").write_text(
            f'bind = "{layout.HOST}:{layout.PORT}"\nmetrics_bind = "{layout.HOST}:{layout.METRICS}"\nonline_mode = false\n'
            f'plugins = {["anticheat"] if plugin else []}\n[gameplay]\n'
            f'level_type = "flat"\ndifficulty = "easy"\nspawn_monsters = false\nallow_flight = true\n'
            + (f"[plugin.anticheat.config]\n{settings}" if plugin else ""), encoding="utf-8")
        self.start()
        self.console(f"op {layout.ADMIN}", layout.ADMIN)
        admin = self.connect()
        self.command(admin, f"gamemode spectator {layout.ADMIN}", "gamemode")
        return admin

    def test_honest_players_do_not_notice(self):
        admin = self.begin()
        names = ["walk", "sprint_jump", "ice", "stairs", "fall", "hit", "blast", "fast", "lag", "wall", "ceiling", "slows"]
        bodies = {name: Body(self, admin, n + 1) for n, name in enumerate(names)}
        b = bodies["ice"]
        b.box(-61, -10, -60, 125, "blue_ice", 0.989)
        b = bodies["stairs"]
        for k in range(12):
            b.box(-60, 4 + 2 * k, -59.5 + k * 0.5, 6 + 2 * k, "stone_slab" if k == 0 else "stone")
        b.boxes.clear()
        for k in range(12):
            y, z = -60 + k // 2, 4 + 2 * k
            admin.send_command(f"fill {b.x0 - 3} -60 {z} {b.x0 + 3} -35 {z + 1} air")
            if k // 2:
                b.box(-60, z, y, z + 2, "stone")
            if k % 2 == 0:
                b.box(y, z, y + 0.5, z + 2, "stone_slab")
            else:
                b.box(y, z, y + 1, z + 2, "stone")
        b = bodies["fall"]
        b.run(f"tp {b.name} {b.x} 60 0.5 0 0", "teleport")
        b.bot.drain(0.3)
        b.ground = False
        b = bodies["fast"]
        b.run(f"effect give {b.name} speed 100 4 true", "effect")
        b.run(f"effect give {b.name} jump_boost 100 2 true", "effect")
        b.speed, b.jump = 0.1 * 2.0, 0.42 + 0.3
        bodies["wall"].box(-60, 8, -56, 9, "stone")
        bodies["ceiling"].box(-58, 0, -57, 125, "stone")
        for b in bodies.values():
            b.bot.drain(0.1)
            b.pulled = 0
        start = {name: b.z for name, b in bodies.items()}

        def act(b, i):
            name = next(k for k, v in bodies.items() if v is b)
            if name == "walk":
                b.tick(sprint=i > 40, ahead=0 if i % 50 > 40 else 1)
            elif name == "fall":
                b.tick(ahead=1 if i > 5 else 0)
            elif name in ("hit", "blast"):
                if i % 40 == 10:
                    if name == "hit":
                        admin.send_command(f"execute at {b.name} run summon wind_charge ~ ~1 ~-0.6 {{Motion:[0.0,-0.4,0.3]}}")
                    else:
                        admin.send_command(f"execute at {b.name} run summon tnt ~ ~ ~-1 {{fuse:1}}")
                b.tick(ahead=0.3)
            elif name == "lag":
                # The connection hangs for two seconds, then everything comes at once.
                if 30 <= i < 70:
                    return
                for _ in range(41 if i == 70 else 1):
                    b.tick(jump=True)
            elif name == "slows":
                b.tick(ahead=[1, 1, -1, 0][i // 7 % 4], sprint=i // 7 % 4 == 0, jump=i % 25 == 3)
            else:
                b.tick(jump=name != "stairs")

        play(list(bodies.values()), 160, act)
        admin.drain(0.1)
        log = (self.root / "test-console.log").read_text(encoding="utf-8")
        print({name: (b.pulled, round(b.z - start[name], 1), round(b.y, 1)) for name, b in bodies.items()})
        self.assertEqual({name: b.pulled for name, b in bodies.items()}, dict.fromkeys(names, 0), [x for x in log.splitlines() if "anticheat" in x])
        self.assertGreater(bodies["ice"].z, 60)
        self.assertGreater(bodies["stairs"].highest, FLOOR + 5)

    def test_honest_riders_climbers_and_swimmers(self):
        admin = self.begin()
        names = ["horse", "boat", "boat_falls", "ladder", "water", "slime", "glide", "levitation", "slow_falling"]
        bodies = {name: Body(self, admin, n + 1) for n, name in enumerate(names)}
        for name, kind in (("horse", "horse"), ("boat", "oak_boat"), ("boat_falls", "oak_boat")):
            b = bodies[name]
            if name == "boat":
                b.box(-61, -5, -60, 120, "water", solid=False)
            if name == "boat_falls":
                b.run(f"tp {b.name} {b.x} 40 0.5 0 0", "teleport")
                b.bot.drain(0.3)
            nbt = '{Tame:1b,equipment:{saddle:{id:"saddle",count:1}},attributes:[{id:"movement_speed",base:0.3375},{id:"jump_strength",base:1.0}],Tags:["%s"]}' % b.name
            b.run(f"execute at {b.name} run summon {kind} ~ ~ ~ {nbt}", "summon")
            b.run(f"ride {b.name} mount @e[tag={b.name},limit=1]", "ride")
        b = bodies["ladder"]
        b.box(-60, 2, -40, 3, "stone")
        b.box(-60, 1, -40, 2, "ladder", state="[facing=north]", solid=False)
        b = bodies["water"]
        b.box(-60, -5, -45, 60, "water", solid=False)
        b = bodies["slime"]
        b.box(-61, -5, -60, 60, "slime_block", solid=False)
        for name, height in (("slime", -40), ("glide", 100), ("slow_falling", -30)):
            b = bodies[name]
            b.run(f"tp {b.name} {b.x} {height} 0.5 0 0", "teleport")
        b = bodies["glide"]
        b.run(f"item replace entity {b.name} armor.chest with elytra", "item")
        bodies["levitation"].run(f"effect give {bodies['levitation'].name} levitation 100 1 true", "effect")
        bodies["slow_falling"].run(f"effect give {bodies['slow_falling'].name} slow_falling 100 0 true", "effect")
        for name, b in bodies.items():
            b.bot.drain(0.2)
            b.pulled, b.v, b.ground = 0, [0.0] * 3, b.y == FLOOR
        start = {name: b.z for name, b in bodies.items()}
        glides = bodies["glide"]

        def act(b, i):
            name = next(k for k, v in bodies.items() if v is b)
            v = b.v
            if name in ("horse", "boat", "boat_falls"):
                if name == "horse":
                    # Sprints at the speed of the fastest horses, and leaps as high as they can.
                    if b.y <= FLOOR:
                        v[1] = 1.0 if i % 30 == 5 else 0.0
                    v[2] = 0.73
                elif name == "boat":
                    v[2] = min(v[2] * 0.9 + 0.04, 0.4)
                b.y, b.z = max(b.y + v[1], FLOOR), b.z + v[2]
                if b.y > FLOOR:
                    v[1] = (v[1] - 0.08) * 0.98 if name == "horse" else v[1] - 0.04
                b.bot.send_move_vehicle(b.x, b.y, b.z, on_ground=b.y <= FLOOR)
            elif name == "ladder":
                b.z = min(b.z + 0.1, 1.5)
                b.y = min(b.y + (0.1176 if i < 90 else -0.15), -41) if b.z == 1.5 else b.y
                b.y, b.ground = max(b.y, FLOOR), False
                b.send()
            elif name == "water":
                # Swims at its best, then up and out of the water.
                b.y = min(b.y + 0.1, -45.2) if i % 60 > 20 else b.y
                b.z += 0.196
                b.send()
            elif name == "slime":
                if b.y + v[1] <= FLOOR and v[1] < 0:
                    b.y, v[1] = FLOOR, -v[1]
                    b.ground = True
                else:
                    b.y += v[1]
                    b.ground = False
                v[1] = (v[1] - 0.08) * 0.98
                b.send()
            elif name == "glide":
                if i == 2:
                    b.bot.send_player_command(6)
                if i > 3:
                    v[1], v[2] = max(v[1] - 0.05, -0.5), min(v[2] + 0.05, 1.7)
                else:
                    v[1] = (v[1] - 0.08) * 0.98
                b.y, b.z = b.y + v[1], b.z + v[2]
                b.send()
            elif name == "levitation":
                v[1] = (v[1] + (0.05 * 2 - v[1]) * 0.2) * 0.98
                b.y, b.ground = b.y + v[1], False
                b.send()
            else:
                v[1] = (v[1] - 0.01) * 0.98
                b.y = max(b.y + v[1], FLOOR)
                b.send()

        play(list(bodies.values()), 140, act)
        log = (self.root / "test-console.log").read_text(encoding="utf-8")
        print({name: (b.pulled, round(b.z - start[name], 1), round(b.y, 1)) for name, b in bodies.items()})
        self.assertEqual({name: b.pulled for name, b in bodies.items()}, dict.fromkeys(names, 0), [x for x in log.splitlines() if "anticheat" in x])

    def test_cheats_get_nowhere(self):
        admin = self.begin()
        names = ["flight", "flight_rests", "speed", "speed_a_little", "climbs", "timer", "leaps", "leaps_after_silence", "glides_down", "horse", "boat", "boat_flies"]
        bodies = {name: Body(self, admin, n + 1) for n, name in enumerate(names)}
        for name, b in bodies.items():
            ride = {"horse": "horse", "boat": "oak_boat", "boat_flies": "oak_boat"}.get(name)
            if ride:
                nbt = '{Tame:1b,equipment:{saddle:{id:"saddle",count:1}},Tags:["%s"]}' % b.name
                b.run(f"execute at {b.name} run summon {ride} ~ ~ ~ {nbt}", "summon")
                b.run(f"ride {b.name} mount @e[tag={b.name},limit=1]", "ride")
        for b in bodies.values():
            b.tick(ahead=0) if b.name not in [bodies[k].name for k in ("horse", "boat", "boat_flies")] else None
            b.bot.drain(0.2)
            b.pulled = 0
        far = dict.fromkeys(names, 0.0)

        def act(b, i):
            name = next(k for k, v in bodies.items() if v is b)
            b.ground = False
            if name == "flight":
                up = 0.4 if i < 20 else 0
                b.y += up
                b.z += 0.5
                b.y -= 0.0313 if i % 20 == 19 else 0
                b.send()
                b.y += 0.0313 if i % 20 == 19 else 0
            elif name == "flight_rests":
                if i < 3:
                    b.y += 0.4
                if i < 3 or i % 20 == 0:
                    b.send()
            elif name in ("speed", "speed_a_little"):
                b.ground = True
                b.z += 1.0 if name == "speed" else 0.45
                b.send()
            elif name == "climbs":
                b.y += 0.2
                b.send()
            elif name == "timer":
                for _ in range(2):
                    b.ground = True
                    b.tick(jump=False)
            elif name == "leaps":
                b.z += 8 if i % 10 == 0 else 0
                b.ground = True
                b.send()
            elif name == "leaps_after_silence":
                # Seldom enough for whoever forgets the movement before, and for the kick of those who hover.
                if i % 50 == 5:
                    b.y, b.z = b.y + 2, b.z + 6
                    b.send()
            elif name == "glides_down":
                b.y += 0.4 if i < 8 else -0.05
                b.y = max(b.y, FLOOR)
                b.z += 0.28
                b.send()
            else:
                b.z += {"horse": 9.0, "boat": 3.0}.get(name, 0.3)
                b.y += 0.3 if name == "boat_flies" and i < 10 else 0
                b.bot.send_move_vehicle(b.x, b.y, b.z, on_ground=False)
            far[name] = max(far[name], b.y - FLOOR)

        play(list(bodies.values()), 120, act)
        print({name: (b.pulled, round(b.z, 1), round(far[name], 1)) for name, b in bodies.items()})
        for name, b in bodies.items():
            with self.subTest(name):
                self.assertGreater(b.pulled, 0)
                # Six seconds of sprinting and jumping make 43 blocks.
                self.assertLess(b.z, 45)
                self.assertLess(far[name], 6)
        self.assertLess(bodies["leaps_after_silence"].z, 5)

    def test_it_lets_go(self):
        """Whoever went on for two seconds while they were put back can move as soon as they stop."""
        admin = self.begin()
        names = ["speed", "too_fast", "rises", "speed_and_rises", "timer", "far_away", "horse", "boat_rises"]
        bodies = {name: Body(self, admin, n + 1) for n, name in enumerate(names)}
        for name, kind in (("horse", "horse"), ("boat_rises", "oak_boat")):
            b = bodies[name]
            nbt = '{Tame:1b,equipment:{saddle:{id:"saddle",count:1}},Tags:["%s"]}' % b.name
            b.run(f"execute at {b.name} run summon {kind} ~ ~ ~ {nbt}", "summon")
            b.run(f"ride {b.name} mount @e[tag={b.name},limit=1]", "ride")
        for name, b in bodies.items():
            b.bot.drain(0.2)
            b.answers, b.pulled, b.ground = False, 0, True
            b.delay = 0.2 if name == "far_away" else 0.03

        def cheats(b, i):
            name = next(k for k, v in bodies.items() if v is b)
            b.ground = False
            if name == "timer":
                b.ground = True
                b.tick()
                b.tick()
                return
            b.z += {"speed": 1.5, "too_fast": 12.0, "speed_and_rises": 7.4, "far_away": 7.4, "horse": 6.0}.get(name, 0.0)
            b.y += 0.4 if name in ("rises", "speed_and_rises", "boat_rises") else 0.0
            b.bot.send_move_vehicle(b.x, b.y, b.z, on_ground=False) if name in ("horse", "boat_rises") else b.send()

        def plays(b, i):
            if b in (bodies["horse"], bodies["boat_rises"]):
                b.v[1] = b.v[1] - 0.04 if b.y > FLOOR else 0.0
                b.y, b.z = max(b.y + b.v[1], FLOOR), b.z + 0.2
                b.bot.send_move_vehicle(b.x, b.y, b.z, on_ground=b.y <= FLOOR)
            else:
                b.tick(jump=i % 20 == 10)

        caught, start = {}, {}

        def act(b, i):
            # All in one go, because a pause would help them out of it.
            if i == 40:
                caught[b.name] = b.pulled
            elif i == 55:
                # What was on its way has arrived.
                b.pulled, start[b.name] = 0, b.z
            (cheats if i < 40 else plays)(b, i)

        play(list(bodies.values()), 140, act)
        print({name: (caught[b.name], b.pulled, round(b.z - start[b.name], 1)) for name, b in bodies.items()})
        self.assertTrue(all(caught.values()), caught)
        self.assertEqual({name: b.pulled for name, b in bodies.items()}, dict.fromkeys(names, 0))
        for name, b in bodies.items():
            self.assertGreater(b.z - start[b.name], 12, name)

    def test_it_reports_and_kicks(self):
        admin = self.begin(pull_back=False, kick_after=3)
        b = Body(self, admin, 1)
        exempt = Body(self, admin, 2)
        self.console(f"rank grant {exempt.name} admin", exempt.name)
        admin.clear_capture()

        def act(b, i):
            if not b.gone:
                b.y += 0.2
                try:
                    b.send()
                except OSError:
                    b.gone = True

        b.gone = exempt.gone = False
        play([exempt], 60, act)
        self.assertEqual(exempt.pulled, 0)
        with self.assertRaises((ConnectionError, OSError)):
            play([b], 100, lambda b, i: (setattr(b, "y", b.y + 0.2), b.send()))
        self.assertEqual(b.pulled, 0)
        admin.drain(0.3)
        said = [x for x in admin.chat_log if "in a way players cannot" in x]
        self.assertTrue(any("and was kicked" in x for x in said), admin.chat_log)
        self.assertFalse([x for x in said if exempt.name in x])

    def test_nothing_happens_without_it(self):
        b = Body(self, self.begin(plugin=False), 1)
        play([b], 40, lambda b, i: (setattr(b, "y", b.y + 0.2), b.send()))
        self.assertEqual(b.pulled, 0)


if __name__ == "__main__":
    unittest.main(verbosity=2)
