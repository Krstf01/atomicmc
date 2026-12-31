"""Build the maps of examples/thebridge out of code: two arenas, a lobby, and what one sees while logging in.

    python tools/thebridge_maps.py --server target/release/atomic-server

writes them as schematics, lets the server make Worlds of them, and puts the terrain where the example Network has it.
`--schematics <folder>` only writes the `.schem` files, to look at them or to build on with WorldEdit.

Places are important: `examples/thebridge/network.toml` says where goals, cages and spawns are. The middle of a map is at
0, 0, its lowest block at y = 64, and the ground people walk on at FLOOR.
"""

import argparse
import gzip
import json
import math
from pathlib import Path
import random
import shutil
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
EXAMPLE = ROOT / "examples/thebridge"
LOWEST = 64
FLOOR = 84
DATA_VERSION = 4440
SIDES = {"north": (0, -1), "south": (0, 1), "west": (-1, 0), "east": (1, 0)}


class Build:
    """Blocks by place, and a few brushes."""

    def __init__(self, seed):
        self.blocks = {}
        self.random = random.Random(seed)

    def put(self, x, y, z, block):
        self.blocks[(x, y, z)] = block

    def air(self, x, y, z):
        self.blocks.pop((x, y, z), None)

    def has(self, x, y, z):
        return (x, y, z) in self.blocks

    def box(self, a, b, block):
        for x in range(min(a[0], b[0]), max(a[0], b[0]) + 1):
            for y in range(min(a[1], b[1]), max(a[1], b[1]) + 1):
                for z in range(min(a[2], b[2]), max(a[2], b[2]) + 1):
                    self.put(x, y, z, block)

    def pick(self, choices):
        """`{"stone": 3, "andesite": 1}`, or one block."""
        if isinstance(choices, str):
            return choices
        return self.random.choices(list(choices), list(choices.values()))[0]

    def island(self, cx, cz, a, b, depth, theme, power=2.6, rough=0.10, top=FLOOR, edge=None):
        """A floating island: flat on top, a ragged cone below. Gives back how far out each column of it is, 0 to 1."""
        waves = [(self.random.uniform(0, math.tau), n, rough / n**0.6) for n in (3, 5, 8, 13)]
        columns = {}
        for x in range(cx - a - 3, cx + a + 4):
            for z in range(cz - b - 3, cz + b + 4):
                dx, dz = (x - cx) / a, (z - cz) / b
                angle = math.atan2(dz, dx)
                r = (abs(dx) ** power + abs(dz) ** power) ** (1 / power)
                r /= 1 + sum(w * math.sin(n * angle + p) for p, n, w in waves)
                if r > 1:
                    continue
                columns[(x, z)] = r
                bumps = 0.8 * math.sin(x * 0.9 + cz) + 0.8 * math.sin(z * 1.1 + cx) + self.random.uniform(-0.8, 0.8)
                down = max(1, round(depth * (1 - r**1.7) ** 0.8 + bumps + 1))
                self.put(x, top, z, self.pick(edge if edge and r > 0.93 else theme["ground"]))
                for i in range(1, down + 1):
                    layer = "under" if i <= 2 else "rock" if i < depth * 0.55 else "deep"
                    if top - i >= LOWEST:
                        self.put(x, top - i, z, self.pick(theme[layer]))
        return columns

    def hang(self, columns, theme, chance):
        """Things that hang from the edge of an island."""
        for x, z in columns:
            low = min(y for y in range(LOWEST, FLOOR + 1) if self.has(x, y, z))
            if self.random.random() < chance:
                length = self.random.randint(1, 4)
                for i in range(1, length + 1):
                    if low - i >= LOWEST:
                        self.put(x, low - i, z, theme["hanging"](i == length))

    def tree(self, x, y, z, theme, height=5, spread=3):
        log, leaves = theme["log"], theme["leaves"]
        for i in range(height):
            self.put(x, y + i, z, log)
        top = y + height
        for dx in range(-spread, spread + 1):
            for dy in range(-2, 3):
                for dz in range(-spread, spread + 1):
                    r = math.sqrt(dx * dx + (dy * 1.5) ** 2 + dz * dz) + self.random.uniform(-0.35, 0.45)
                    if r <= spread and not self.has(x + dx, top + dy, z + dz):
                        self.put(x + dx, top + dy, z + dz, self.pick(leaves))

    def connect(self):
        """Fences, walls, panes and bars know their neighbours. Nothing does that for them in a finished map."""

        def solid(name):
            loose = ("air", "leaves", "carpet", "lantern", "torch", "flower", "grass", "slab", "stairs", "chain", "banner", "vine", "candle",
                     "roots", "azalea", "petals", "fungus", "sapling", "pot", "head", "rod", "button", "sign", "tulip", "poppy", "dandelion",
                     "allium", "fern", "bush")
            return not any(w in name for w in loose) or name.endswith("grass_block")

        for (x, y, z), block in list(self.blocks.items()):
            name = block.split("[")[0]
            kind = next((k for k in ("_wall", "_fence", "_pane", "iron_bars") if name.endswith(k)), None)
            if not kind:
                continue
            touches = {}
            for side, (dx, dz) in SIDES.items():
                other = self.blocks.get((x + dx, y, z + dz), "air").split("[")[0]
                touches[side] = other.endswith(kind) or solid(other)
            if kind == "_wall":
                covered = self.has(x, y + 1, z)
                straight = touches["north"] == touches["south"] != (touches["east"] == touches["west"] and touches["east"])
                line = (touches["north"] and touches["south"] and not touches["east"] and not touches["west"]) or (
                    touches["east"] and touches["west"] and not touches["north"] and not touches["south"])
                states = {s: ("tall" if covered else "low") if t else "none" for s, t in touches.items()}
                states["up"] = "false" if straight and line and not covered else "true"
            else:
                states = {s: str(t).lower() for s, t in touches.items()}
            self.blocks[(x, y, z)] = name + "[" + ",".join(f"{k}={v}" for k, v in sorted(states.items())) + "]"

    def size(self):
        """Half of the size to each side, so that the middle block stays at 0, 0."""
        w = max(abs(p[0]) for p in self.blocks)
        l = max(abs(p[2]) for p in self.blocks)
        return w, max(p[1] for p in self.blocks), l

    def schematic(self):
        """Version 2 of the Sponge format."""
        w, top, l = self.size()
        # The server puts the lowest block of a schematic at LOWEST.
        self.blocks.setdefault((0, LOWEST, 0), "barrier")
        palette = {"minecraft:air": 0}
        data = bytearray()
        for y in range(LOWEST, top + 1):
            for z in range(-l, l + 1):
                for x in range(-w, w + 1):
                    block = self.blocks.get((x, y, z), "air")
                    n = palette.setdefault("minecraft:" + block, len(palette))
                    while n > 127:
                        data.append(n & 127 | 128)
                        n >>= 7
                    data.append(n)

        def text(s):
            raw = s.encode()
            return struct.pack(">H", len(raw)) + raw

        def tag(kind, name, payload):
            return bytes([kind]) + text(name) + payload

        out = tag(3, "Version", struct.pack(">i", 2)) + tag(3, "DataVersion", struct.pack(">i", DATA_VERSION))
        for name, value in (("Width", 2 * w + 1), ("Height", top - LOWEST + 1), ("Length", 2 * l + 1)):
            out += tag(2, name, struct.pack(">h", value))
        out += tag(10, "Palette", b"".join(tag(3, name, struct.pack(">i", n)) for name, n in palette.items()) + b"\0")
        out += tag(7, "BlockData", struct.pack(">i", len(data)) + bytes(data))
        return gzip.compress(tag(10, "Schematic", out + b"\0"), mtime=0)


def vine(kind):
    return lambda last: kind if last else f"{kind}_plant"


def chain(_last):
    return "chain[axis=y]"


LEAF = "[persistent=true]"
THEMES = {
    # Cherry trees and quartz above the clouds.
    "skyreach": {
        "ground": {"grass_block": 1},
        "under": {"dirt": 3, "coarse_dirt": 1},
        "rock": {"stone": 5, "andesite": 2, "cobblestone": 1},
        "deep": {"stone": 2, "andesite": 1, "deepslate": 1},
        "rim": {"polished_diorite": 1},
        "floor": {"smooth_quartz": 1},
        "floor2": {"quartz_bricks": 3, "polished_diorite": 1},
        "wall": "quartz_bricks",
        "pillar": "quartz_pillar[axis=y]",
        "stairs": "quartz_stairs",
        "slab": "smooth_quartz_slab",
        "fence": "polished_blackstone_brick_wall",
        "lamp": "lantern[hanging=false]",
        "log": "cherry_log[axis=y]",
        "leaves": {f"cherry_leaves{LEAF}": 1},
        "plants": {"pink_petals[flower_amount=4]": 3, "pink_petals[flower_amount=2]": 2, "short_grass": 4, "azure_bluet": 1, "pink_tulip": 1},
        "hanging": chain,
        "hangs": 0.05,
    },
    # Blackstone over a glow from below.
    "ember": {
        "ground": {"crimson_nylium": 1},
        "under": {"netherrack": 1},
        "rock": {"blackstone": 4, "netherrack": 2, "basalt[axis=y]": 1},
        "deep": {"blackstone": 4, "magma_block": 1, "basalt[axis=y]": 2},
        "rim": {"polished_blackstone_bricks": 4, "cracked_polished_blackstone_bricks": 1},
        "floor": {"polished_blackstone": 1},
        "floor2": {"polished_blackstone_bricks": 4, "cracked_polished_blackstone_bricks": 1, "chiseled_polished_blackstone": 1},
        "wall": "polished_blackstone_bricks",
        "pillar": "polished_basalt[axis=y]",
        "stairs": "polished_blackstone_brick_stairs",
        "slab": "polished_blackstone_brick_slab",
        "fence": "nether_brick_fence",
        "lamp": "lantern[hanging=false]",
        "log": "crimson_stem[axis=y]",
        "leaves": {"nether_wart_block": 12, "shroomlight": 1},
        "plants": {"crimson_roots": 5, "crimson_fungus": 1},
        "hanging": vine("weeping_vines"),
        "hangs": 0.12,
        "blue": {
            "ground": {"warped_nylium": 1},
            "log": "warped_stem[axis=y]",
            "leaves": {"warped_wart_block": 12, "shroomlight": 1},
            "plants": {"warped_roots": 5, "warped_fungus": 1},
        },
    },
}


def arena(name):
    b = Build(name)
    for side, team in ((-1, "red"), (1, "blue")):
        theme = THEMES[name] | THEMES[name].get(team, {})
        half(b, side, team, theme)
    bridge(b)
    # Something to look at. Nobody gets there: it is beyond where blocks can be placed.
    for i, (x, z, r) in enumerate(((-12, -29, 5), (14, -31, 6), (-15, 30, 6), (11, 29, 5), (-52, -22, 4), (53, 21, 4), (-50, 24, 5), (51, -24, 5))):
        theme = THEMES[name] | (THEMES[name].get("blue", {}) if x > 0 else {})
        top = FLOOR + (-3, 4, 1, -5, 6, 5, -2, -3)[i]
        columns = b.island(x, z, r, r, 7, theme, power=2.0, rough=0.16, top=top)
        b.tree(x, top + 1, z, theme, 4 + i % 3, 3)
        plants(b, columns, theme, 0.4, top)
    b.connect()
    return b


def bridge(b):
    """One block wide, and deep enough that nobody digs through it at once. Red, white and blue terracotta: the only
    blocks of the map that can be broken."""
    for x in range(-21, 22):
        block = "white_terracotta" if abs(x) <= 1 else "red_terracotta" if x < 0 else "blue_terracotta"
        # Like an arch: thin in the middle.
        depth = 4 + round(5 * (abs(x) / 21) ** 2.2)
        for i in range(depth):
            b.put(x, FLOOR - i, 0, block)


def half(b, side, team, theme):
    def put(u, y, v, block):
        b.put(side * u, y, v, block)

    outward = "west" if side < 0 else "east"
    concrete, glass, wool = f"{team}_concrete", f"{team}_stained_glass", f"{team}_wool"

    columns = b.island(side * 34, 0, 13, 12, 15, theme, edge=theme["rim"])
    b.hang(columns, theme, theme["hangs"])
    inside = {(side * x, z): r for (x, z), r in columns.items()}

    # The way from the bridge to the back, and a square around the goal.
    for u, v in inside:
        if inside[(u, v)] > 0.93:
            continue
        if u <= 33 and abs(v) <= 5 or 34 <= u <= 43 and abs(v) <= 6:
            put(u, FLOOR, v, b.pick(theme["floor2"] if (u + v) % 2 else theme["floor"]))
        if abs(v) in (6,) and u <= 34:
            put(u, FLOOR, v, concrete)
    for u in range(21, 34):
        if (u, 0) in inside:
            put(u, FLOOR, 0, concrete)
    # The landing of the bridge.
    for u in (21, 22):
        for v in range(-3, 4):
            put(u, FLOOR, v, concrete if abs(v) in (0, 3) else b.pick(theme["floor"]))
            put(u, FLOOR - 1, v, theme["wall"])

    # The goal: a shaft with light at the bottom. 28 is its middle, and it is two blocks wide to each side.
    for u in range(25, 32):
        for v in range(-3, 4):
            d = max(abs(u - 28), abs(v))
            corner = abs(u - 28) == 2 and abs(v) == 2
            if d == 3 or corner:
                for y in range(FLOOR - 6, FLOOR + 1):
                    put(u, y, v, concrete if y >= FLOOR - 1 else "black_concrete")
                if d == 3 and (abs(u - 28) == 3) == (abs(v) == 3):
                    put(u, FLOOR, v, "sea_lantern")
            else:
                for y in range(FLOOR - 4, FLOOR + 1):
                    b.air(side * u, y, v)
                put(u, FLOOR - 5, v, glass)
                put(u, FLOOR - 6, v, "sea_lantern")

    # The deck where players start: on arches, with stairs down to both sides.
    deck = FLOOR + 4
    for u in range(35, 43):
        for v in range(-4, 5):
            border = u in (35, 42) or abs(v) == 4
            put(u, deck, v, concrete if border else b.pick(theme["floor"] if (u + v) % 2 else theme["floor2"]))
            if border and not (abs(v) <= 1 or u in (38, 39)):
                put(u, deck - 1, v, f"{theme['slab']}[type=top]")
    for u in (35, 42):
        for v in (-4, 4):
            for y in range(FLOOR + 1, deck):
                put(u, y, v, theme["pillar"])
            put(u, deck + 1, v, theme["fence"])
            put(u, deck + 2, v, theme["lamp"])
    for v in (-1, 1):
        for y in range(FLOOR + 1, deck):
            put(42, y, v * 2, theme["pillar"])
    put(38, deck, 0, "sea_lantern")
    put(39, deck, 0, "sea_lantern")
    for s in (-1, 1):
        # From the deck down along its side.
        up = "south" if s < 0 else "north"
        for i in range(4):
            for u in (38, 39):
                put(u, deck - i, s * (5 + i), f"{theme['stairs']}[facing={up},half=bottom]")
                for y in range(FLOOR + 1, deck - i):
                    put(u, y, s * (5 + i), theme["wall"])
    for v in range(-4, 5):
        # A railing at the back.
        if abs(v) not in (4,):
            put(42, deck + 1, v, theme["fence"])

    # Behind it a gate in the color of the team, with a flag on each side.
    for v in (-6, 6):
        for y in range(FLOOR + 1, FLOOR + 14):
            put(44, y, v, theme["pillar"] if y < FLOOR + 12 else concrete)
        put(44, FLOOR + 14, v, theme["lamp"])
        for y in range(FLOOR + 6, FLOOR + 12):
            for i in range(1, 4):
                wave = 1 if (y + i) % 5 == 0 else 0
                if y - FLOOR - 6 >= (i - 1) * wave:
                    put(44, y, v - (i if v > 0 else -i), wool if (y - FLOOR) % 6 not in (1,) else "white_wool")
    for v in range(-5, 6):
        put(44, FLOOR + 12, v, concrete if abs(v) % 2 else theme["wall"])
        put(44, FLOOR + 13, v, f"{theme['stairs']}[facing={outward},half=bottom]" if abs(v) > 2 else theme["wall"])
    put(44, FLOOR + 14, 0, "sea_lantern")
    for u, v, height in ((29, -8, 5), (30, 8, 4), (36, -10, 0), (37, 10, 0), (43, -9, 6), (42, 9, 5)):
        if height and (u, v) in inside:
            b.tree(side * u, FLOOR + 1, v, theme, height, 3)
    # Lights along the edge of the way.
    for u in (23, 33):
        for v in (-6, 6):
            if (u, v) in inside:
                put(u, FLOOR + 1, v, theme["fence"])
                put(u, FLOOR + 2, v, theme["lamp"])
    plants(b, columns, theme, 0.22, FLOOR)


def plants(b, columns, theme, chance, top):
    grounds = tuple(theme["ground"])
    for x, z in columns:
        if b.blocks.get((x, top, z)) in grounds and not b.has(x, top + 1, z) and b.random.random() < chance:
            b.put(x, top + 1, z, b.pick(theme["plants"]))


def lobby():
    b = Build("lobby")
    theme = THEMES["skyreach"]
    columns = b.island(0, 0, 27, 27, 19, theme, power=2.2, rough=0.07)
    b.hang(columns, theme, 0.03)

    # A plaza with rings, and four ways out of it.
    for x, z in columns:
        r = math.hypot(x, z)
        if r <= 15.4:
            ring = int(r)
            block = "sea_lantern" if ring == 9 and (abs(x), abs(z)) in ((7, 6), (6, 7), (9, 0), (0, 9)) else (
                "polished_deepslate" if ring in (6, 14, 15) else b.pick(theme["floor"] if (x + z) % 2 else theme["floor2"]))
            b.put(x, FLOOR, z, block)
        elif min(abs(x), abs(z)) <= 1 and r < 23:
            b.put(x, FLOOR, z, b.pick({"stone_bricks": 3, "polished_andesite": 2, "andesite": 1}))
    # A star in red and blue under the feet of who arrives.
    for x in range(-4, 5):
        for z in range(-4, 5):
            if abs(x) + abs(z) <= 4:
                b.put(x, FLOOR, z, "white_concrete" if x == 0 else "red_concrete" if x < 0 else "blue_concrete")

    # The gate in the north, half red and half blue. Who wants to play talks to the figure in it.
    for x in range(-6, 7):
        side = "red" if x < 0 else "blue" if x > 0 else "white"
        height = FLOOR + 1 + round(9 * math.sqrt(max(0.0, 1 - (x / 6.6) ** 2)))
        inner = -1 if abs(x) >= 5 else FLOOR + 1 + round(7 * math.sqrt(max(0.0, 1 - (x / 4.9) ** 2)))
        for y in range(FLOOR + 1, height + 1):
            if y >= inner:
                b.put(x, y, -12, f"{side}_concrete")
                b.put(x, y, -13, theme["wall"])
        for y in range(FLOOR + 1, max(FLOOR, inner)):
            # Light behind the figure.
            b.put(x, y, -13, f"{side}_stained_glass")
    for x in (-7, 7):
        b.box((x, FLOOR + 1, -12), (x, FLOOR + 3, -12), theme["pillar"])
        b.put(x, FLOOR + 4, -12, theme["lamp"])
    b.box((-1, FLOOR, -11), (1, FLOOR, -9), "smooth_quartz")
    # A small bridge behind it, over a gap to an island of its own.
    b.island(0, -45, 7, 6, 8, theme, power=2.0, rough=0.12)
    b.tree(-3, FLOOR + 1, -46, theme, 5, 3)
    b.tree(3, FLOOR + 1, -44, theme, 4, 3)
    for z in range(-40, -25):
        block = "white_terracotta" if abs(z + 33) <= 1 else "red_terracotta" if z > -33 else "blue_terracotta"
        for i in range(3):
            b.put(0, FLOOR - i, z, block)

    # Frames for the boards at the left and right.
    for side in (-1, 1):
        x = side * 12
        for z in (-6, 4):
            b.box((x, FLOOR + 1, z), (x, FLOOR + 7, z), theme["pillar"])
            b.put(x, FLOOR + 8, z, theme["lamp"])
        b.box((x, FLOOR + 7, -5), (x, FLOOR + 7, 3), theme["wall"])
        b.box((x + side, FLOOR + 1, -6), (x + side, FLOOR + 7, 4), "gray_concrete")
        b.box((x, FLOOR + 1, -5), (x, FLOOR + 1, 3), f"{theme['slab']}[type=bottom]")
    # A basin with water where one arrives from.
    for x in range(-4, 5):
        for z in range(17, 24):
            r = math.hypot(x, z - 20)
            if r <= 3.4:
                b.put(x, FLOOR, z, "water[level=0]" if r <= 2.6 else theme["wall"])
                b.put(x, FLOOR - 1, z, "sea_lantern" if r <= 1 else "prismarine_bricks")
                if r > 2.6:
                    b.put(x, FLOOR + 1, z, f"{theme['slab']}[type=bottom]")
    b.box((0, FLOOR, 20), (0, FLOOR + 2, 20), theme["pillar"])
    b.put(0, FLOOR + 3, 20, "sea_lantern")

    for x, z, height, spread in ((-18, -12, 6, 4), (18, -13, 7, 4), (-19, 10, 5, 3), (19, 11, 6, 4), (-10, 20, 6, 4), (11, 20, 5, 3), (-7, -20, 5, 3), (8, -21, 6, 3)):
        b.tree(x, FLOOR + 1, z, theme, height, spread)
    for x, z in ((-11, -11), (11, -11), (-11, 11), (11, 11), (3, 15), (-3, 15)):
        b.put(x, FLOOR + 1, z, theme["fence"])
        b.put(x, FLOOR + 2, z, theme["fence"])
        b.put(x, FLOOR + 3, z, theme["lamp"])
    # Something to sit on.
    for z, facing in ((-9, "north"), (9, "south")):
        for x in (-7, -6, 6, 7):
            b.put(x, FLOOR + 1, z, f"cherry_stairs[facing={facing},half=bottom]")
    for i, (x, z, r) in enumerate(((-42, -18, 6), (43, -14, 5), (-39, 25, 5), (40, 26, 6))):
        top = FLOOR + (5, -4, -6, 3)[i]
        around = b.island(x, z, r, r, 8, theme, power=2.0, rough=0.16, top=top)
        b.tree(x, top + 1, z, theme, 5, 3)
        plants(b, around, theme, 0.4, top)
    plants(b, columns, theme, 0.28, FLOOR)
    b.connect()
    return b


def gate():
    """What everybody sees while they log in: a closed gate on an island at night. They hang in the air in the east of
    it."""
    b = Build("gate")
    theme = THEMES["skyreach"]
    columns = b.island(-9, 0, 11, 13, 13, theme, power=2.1, rough=0.12)
    b.hang(columns, theme, 0.08)
    for x, z in columns:
        # A round square in front of the gate, with a way that leads to it.
        r = math.hypot(x + 7, z)
        if r <= 6.4 or abs(z) <= 1 and x > -7:
            ring = 5.4 < r <= 6.4 and abs(z) > 1
            b.put(x, FLOOR, z, "polished_deepslate" if ring else b.pick(theme["floor"] if (x + z) % 2 else theme["floor2"]))
    for x in (-3, -7, -11):
        for z in (-1, 1):
            b.put(x, FLOOR, z, "sea_lantern")

    # The gate, filled with light.
    for z in range(-6, 7):
        height = FLOOR + 1 + round(10 * math.sqrt(max(0.0, 1 - (z / 6.6) ** 2)))
        inner = -1 if abs(z) >= 5 else FLOOR + 1 + round(8 * math.sqrt(max(0.0, 1 - (z / 4.9) ** 2)))
        for y in range(FLOOR + 1, height + 1):
            if y >= inner:
                b.put(-13, y, z, "chiseled_quartz_block" if y == height else theme["wall"])
                b.put(-14, y, z, theme["wall"])
        for y in range(FLOOR + 1, max(FLOOR, inner)):
            middle = abs(z) + abs(y - FLOOR - 4) <= 2
            b.put(-13, y, z, "white_stained_glass" if middle else "purple_stained_glass" if (y + z) % 2 else "magenta_stained_glass")
            b.put(-14, y, z, "sea_lantern")
    for z in (-7, 7):
        b.box((-13, FLOOR + 1, z), (-13, FLOOR + 4, z), theme["pillar"])
        b.put(-13, FLOOR + 5, z, theme["lamp"])
    for x, z in ((-3, -5), (-3, 5), (-9, -6), (-9, 6)):
        b.put(x, FLOOR + 1, z, theme["fence"])
        b.put(x, FLOOR + 2, z, theme["fence"])
        b.put(x, FLOOR + 3, z, theme["lamp"])
    for x, z, height, spread in ((-6, -9, 5, 3), (-8, 10, 6, 4), (-16, -8, 6, 3)):
        b.tree(x, FLOOR + 1, z, theme, height, spread)

    # Stones that lead over from where one hangs, and islands far away.
    for i, x in enumerate((6, 10, 14)):
        b.box((x, FLOOR, -1), (x + 1, FLOOR, 1), theme["wall"])
        b.box((x, FLOOR, 0), (x + 1, FLOOR, 0), "sea_lantern")
        b.put(x, FLOOR - 1, 0, theme["wall"])
        b.put(x, FLOOR - 2, 0, "chain[axis=y]")
    for i, (x, z, r) in enumerate(((-24, -27, 5), (-30, 25, 6), (-6, -34, 4), (-8, 33, 5), (-44, -8, 5))):
        top = FLOOR + (4, 7, -5, -3, -6)[i]
        around = b.island(x, z, r, r, 8, theme, power=2.0, rough=0.16, top=top)
        b.tree(x, top + 1, z, theme, 4 + i % 3, 3)
        b.put(x + 2, top + 1, z + 2, theme["lamp"])
        plants(b, around, theme, 0.4, top)
    plants(b, columns, theme, 0.3, FLOOR)
    b.connect()
    return b


def maps():
    return {"skyreach": arena("skyreach"), "ember": arena("ember"), "lobby": lobby(), "gate": gate()}


PLACES = {
    "skyreach": EXAMPLE / "templates/skyreach/worlds/arena",
    "ember": EXAMPLE / "templates/ember/worlds/arena",
    "lobby": EXAMPLE / "services/lobby/instances/main/worlds/lobby",
    "gate": EXAMPLE / "services/auth/instances/main/worlds/gate",
}


def make_worlds(server, folder):
    """The server turns a schematic into terrain. Settings in `world.toml` are written by hand and stay as they are."""
    for name in PLACES:
        (folder / f"services/main/instances/{name}").mkdir(parents=True)
        (folder / f"services/main/instances/{name}/instance.toml").write_text('[gameplay]\nlevel_type = "empty"\n')
    (folder / "network.toml").write_text('bind = "127.0.0.1:0"\nmetrics_bind = "127.0.0.1:0"\nentry_service = "main"\n')
    (folder / "services/main/service.toml").write_text('routing = "fixed"\ninstance = "lobby"\n')
    asks = [{"do": "start", "root": str(folder)}]
    asks += [{"do": "console", "line": f"world schematic {n} {n}.schem --instance main/{n}"} for n in PLACES]
    asks += [{"do": "settle"}, {"do": "stop"}]
    run = subprocess.run([str(server), "test-host"], input="".join(json.dumps(a) + "\n" for a in asks), capture_output=True, text=True, encoding="utf-8")
    # Worlds that are ready later say so in between.
    answers = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{")]
    if len(answers) != len(asks) or any("error" in a for a in answers):
        raise SystemExit(f"The server could not make the Worlds: {answers}\n{run.stderr}")
    for name, place in PLACES.items():
        made = folder / f"services/main/instances/{name}/worlds/{name}/overworld.map"
        place.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(made, place / "overworld.map")
        print(f"{place.relative_to(ROOT)}: {made.stat().st_size >> 10} KiB")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server", type=Path, help="the program atomic-server")
    parser.add_argument("--schematics", type=Path, help="only write the schematics into this folder")
    args = parser.parse_args()
    if bool(args.server) == bool(args.schematics):
        parser.error("give either --server or --schematics")
    with tempfile.TemporaryDirectory() as work:
        folder = args.schematics or Path(work) / "schematics"
        folder.mkdir(parents=True, exist_ok=True)
        for name, build in maps().items():
            (folder / f"{name}.schem").write_bytes(build.schematic())
        if args.server:
            make_worlds(args.server.resolve(), Path(work))


if __name__ == "__main__":
    main()
