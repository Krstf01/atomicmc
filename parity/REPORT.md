# AtomicMC vs PaperMC 1.21.8 Behavioral Parity Report

- **Generated:** `2026-12-26T12:30:00.350805+00:00`
- **Target:** `atomic`
- **Reference Oracle:** `PaperMC 1.21.8` (`sha256:8de7c52c3b024035...`)
- **Oracle Self-Test (Paper vs Paper):** `12633/12674` (`99.68%`, clean=False)

## Headline Summary

| Metric | Passed | Failed | Total | Exact Match % |
| --- | ---: | ---: | ---: | ---: |
| **Overall (All Checks)** | 12626 | 54 | 12680 | **99.57%** |
| Hand-Written Scenarios (1101 total) | 8335 | 54 | 8389 | **99.36%** |
| Registry-Generated Checks | 4291 | 0 | 4291 | **100.00%** |

## Per-Category Breakdown

| Category | Scenarios (Pass/Total) | Checks Passed | Checks Failed | Total Checks | Match % |
| --- | ---: | ---: | ---: | ---: | ---: |
| `advancements` | 14/14 | 100 | 0 | 100 | **100.00%** |
| `beasts` | 40/42 | 176 | 2 | 178 | **98.88%** |
| `bees` | 9/9 | 56 | 0 | 56 | **100.00%** |
| `births` | 11/11 | 346 | 0 | 346 | **100.00%** |
| `blocks` | 19/19 | 63 | 0 | 63 | **100.00%** |
| `client_view` | 9/17 | 155 | 24 | 179 | **86.59%** |
| `combat` | 29/29 | 99 | 0 | 99 | **100.00%** |
| `command_blocks` | 6/7 | 121 | 1 | 122 | **99.18%** |
| `command_output` | 37/38 | 1795 | 1 | 1796 | **99.94%** |
| `commands` | 14/14 | 44 | 0 | 44 | **100.00%** |
| `completion` | 5/5 | 570 | 0 | 570 | **100.00%** |
| `components` | 26/26 | 128 | 0 | 128 | **100.00%** |
| `crafting` | 14/14 | 45 | 0 | 45 | **100.00%** |
| `dragons` | 5/6 | 69 | 7 | 76 | **90.79%** |
| `enchants` | 21/21 | 129 | 0 | 129 | **100.00%** |
| `entities` | 148/148 | 1015 | 0 | 1015 | **100.00%** |
| `entities_physics` | 14/14 | 33 | 0 | 33 | **100.00%** |
| `entity_use` | 120/120 | 516 | 0 | 516 | **100.00%** |
| `fishing` | 8/9 | 27 | 1 | 28 | **96.43%** |
| `fluids` | 12/12 | 36 | 0 | 36 | **100.00%** |
| `flying` | 19/19 | 89 | 0 | 89 | **100.00%** |
| `gen_blocks` | 15/15 | 1105 | 0 | 1105 | **100.00%** |
| `gen_damage_types` | 2/2 | 49 | 0 | 49 | **100.00%** |
| `gen_effects` | 3/3 | 78 | 0 | 78 | **100.00%** |
| `gen_enchantments` | 3/3 | 117 | 0 | 117 | **100.00%** |
| `gen_entities` | 4/4 | 151 | 0 | 151 | **100.00%** |
| `gen_foods` | 3/3 | 40 | 0 | 40 | **100.00%** |
| `gen_items` | 14/14 | 1415 | 0 | 1415 | **100.00%** |
| `gen_recipes` | 24/24 | 1336 | 0 | 1336 | **100.00%** |
| `hurting` | 15/15 | 346 | 0 | 346 | **100.00%** |
| `illagers` | 10/10 | 77 | 0 | 77 | **100.00%** |
| `inventory` | 18/18 | 43 | 0 | 43 | **100.00%** |
| `light` | 19/19 | 190 | 0 | 190 | **100.00%** |
| `loot` | 10/10 | 132 | 0 | 132 | **100.00%** |
| `lying` | 9/9 | 60 | 0 | 60 | **100.00%** |
| `machines` | 78/79 | 351 | 2 | 353 | **99.43%** |
| `maps` | 5/6 | 36 | 3 | 39 | **92.31%** |
| `mob_behavior` | 10/10 | 25 | 0 | 25 | **100.00%** |
| `mob_physics` | 22/22 | 66 | 0 | 66 | **100.00%** |
| `nether` | 26/26 | 135 | 0 | 135 | **100.00%** |
| `persistence` | 8/8 | 24 | 0 | 24 | **100.00%** |
| `pistons` | 6/6 | 117 | 0 | 117 | **100.00%** |
| `portals` | 6/7 | 43 | 1 | 44 | **97.73%** |
| `recipes` | 10/10 | 81 | 0 | 81 | **100.00%** |
| `redstone` | 18/18 | 53 | 0 | 53 | **100.00%** |
| `requests` | 9/9 | 90 | 0 | 90 | **100.00%** |
| `sculk` | 42/43 | 290 | 1 | 291 | **99.66%** |
| `stats` | 14/14 | 104 | 0 | 104 | **100.00%** |
| `trials` | 6/6 | 53 | 0 | 53 | **100.00%** |
| `villagers` | 35/38 | 153 | 4 | 157 | **97.45%** |
| `vitals` | 14/14 | 51 | 0 | 51 | **100.00%** |
| `wardens` | 7/9 | 37 | 5 | 42 | **88.10%** |
| `weather` | 7/7 | 92 | 0 | 92 | **100.00%** |
| `winds` | 10/11 | 60 | 1 | 61 | **98.36%** |
| `worldgen` | 14/15 | 14 | 1 | 15 | **93.33%** |

## World Generation Parity (Per Seed & Dimension)

Worldgen is reported as exact percentages (never collapsed to pass/fail).

| Seed | Dimension | Chunks | Block-State Match % | Biome Match % | Heightmap Match % | Heightmap MAE | Structures Matched |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `1` | `minecraft:overworld` | 4/4 | **99.97%** (393083/393216) | **100.00%** | **100.00%** | 0.00b | 3/4 |
| `1` | `minecraft:the_nether` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 2/2 |
| `1` | `minecraft:the_end` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 1/1 |
| `42` | `minecraft:overworld` | 4/4 | **99.96%** (393050/393216) | **100.00%** | **100.00%** | 0.00b | 2/4 |
| `42` | `minecraft:the_nether` | 4/4 | **99.99%** (262118/262144) | **100.00%** | **100.00%** | 0.00b | 1/2 |
| `42` | `minecraft:the_end` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 1/1 |
| `1337` | `minecraft:overworld` | 4/4 | **99.97%** (393106/393216) | **100.00%** | **100.00%** | 0.00b | 3/4 |
| `1337` | `minecraft:the_nether` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 1/2 |
| `1337` | `minecraft:the_end` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 1/1 |
| `42424242` | `minecraft:overworld` | 4/4 | **99.99%** (393187/393216) | **100.00%** | **99.41%** | 0.01b | 4/4 |
| `42424242` | `minecraft:the_nether` | 4/4 | **99.99%** (262123/262144) | **100.00%** | **100.00%** | 0.00b | 2/2 |
| `42424242` | `minecraft:the_end` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 0/1 |
| `-123456789` | `minecraft:overworld` | 4/4 | **100.00%** (393212/393216) | **100.00%** | **100.00%** | 0.00b | 2/4 |
| `-123456789` | `minecraft:the_nether` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 1/2 |
| `-123456789` | `minecraft:the_end` | 4/4 | **100.00%** (262144/262144) | **100.00%** | **100.00%** | 0.00b | 0/1 |

## Unsupported Commands & Missing Oracle Capabilities

Scenarios that depend on these commands fail honestly on AtomicMC (never skipped or worked around):

_None detected._

## Top 50 Mismatches (Distributed Across Categories)

### 1. `beasts` / `beast_axolotl_finds_water` -> `swims` (`exact`)
- **Diff:** `$: expected=True actual=False`
- **Expected (Paper 1.21.8):** `true`
- **Actual (atomic):** `false`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter beast_axolotl_finds_water`

### 2. `client_view` / `client_view_tight` -> `slab` (`exact`)
- **Diff:** `$.watcher: key mismatch missing=['own'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"blocks\": {\"164,121,3\": 12118}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_event\": {\"action\": ..."`
- **Actual (atomic):** `"{\"self\": {\"blocks\": {\"164,121,3\": 12118}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_event\": {\"action\": ..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_tight`

### 3. `command_blocks` / `cblock_answers` -> `00_scoreboard players set a cb 5_count` (`exact`)
- **Diff:** `$[1]: expected='minecraft:comparator[facing=north,mode=compare,powered=true]' actual='minecraft:comparator[facing=north,mode=compare,powered=false]'`
- **Expected (Paper 1.21.8):** `[["commands.data.block.query(160, 120, 2, 1)"], "minecraft:comparator[facing=north,mode=compare,powered=true]"]`
- **Actual (atomic):** `[["commands.data.block.query(160, 120, 2, 1)"], "minecraft:comparator[facing=north,mode=compare,powered=false]"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter cblock_answers`

### 4. `command_output` / `cmd_output_scoreboard` -> `10_scoreboard players list` (`exact`)
- **Diff:** `$[0]: expected='commands.scoreboard.players.list.empty' actual='commands.scoreboard.players.list.success(1, OracleA)'`
- **Expected (Paper 1.21.8):** `["commands.scoreboard.players.list.empty"]`
- **Actual (atomic):** `["commands.scoreboard.players.list.success(1, OracleA)"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter cmd_output_scoreboard`

### 5. `dragons` / `dragons_end` -> `beams` (`exact`)
- **Diff:** `$: expected='arguments.nbtpath.nothing_found(beam_target)' actual='commands.data.entity.query(entity.minecraft.end_crystal, [I; 0, 128, 0])'`
- **Expected (Paper 1.21.8):** `"arguments.nbtpath.nothing_found(beam_target)"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.end_crystal, [I; 0, 128, 0])"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 6. `fishing` / `fishing_on_land` -> `wear` (`exact`)
- **Diff:** `$[0]: expected='arguments.nbtpath.nothing_found(SelectedItem.components)' actual='commands.data.entity.query(OracleA, {"minecraft:damage": 2})'`
- **Expected (Paper 1.21.8):** `["arguments.nbtpath.nothing_found(SelectedItem.components)"]`
- **Actual (atomic):** `["commands.data.entity.query(OracleA, {\"minecraft:damage\": 2})"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter fishing_on_land`

### 7. `machines` / `machine_hopper_pot_and_shulker` -> `after_0_10t` (`exact`)
- **Diff:** `$.blocks: key mismatch missing=['161,120,0'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"blocks\": {\"161,120,0\": 9992}, \"data get block ~0 ~-1 ~0 Items\": [\"commands.data.block.invalid\"], \"data get block ~0 ~0 ~0\": [\"commands.data.block.query(160, 120, 0, {z: 0, y: 120, id: \\\"minecraft:decorated_pot\\\", x: 160, item: {id: \\\"m..."`
- **Actual (atomic):** `"{\"blocks\": {}, \"data get block ~0 ~-1 ~0 Items\": [\"commands.data.block.invalid\"], \"data get block ~0 ~0 ~0\": [\"commands.data.block.query(160, 120, 0, {z: 0, y: 120, id: \\\"minecraft:decorated_pot\\\", x: 160, item: {id: \\\"minecraft:dirt\\\", ..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter machine_hopper_pot_and_shulker`

### 8. `maps` / `map_larger` -> `near_1` (`exact`)
- **Diff:** `$[18]: expected='0505050505050505050505052d2d2d2d2d2d2d2d2d0505050505050505050505' actual='0505050505050505050505062d2d2d2d2d2d2d2d2d0505050505050505050505'`
- **Expected (Paper 1.21.8):** `"[\"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050..."`
- **Actual (atomic):** `"[\"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050505050505050505050505050505050505\", \"0505050505050505050505050505050..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter map_larger`

### 9. `portals` / `portal_end` -> `plank` (`exact`)
- **Diff:** `$[0]: expected='commands.execute.conditional.pass_count(1)' actual='commands.execute.conditional.fail'`
- **Expected (Paper 1.21.8):** `["commands.execute.conditional.pass_count(1)"]`
- **Actual (atomic):** `["commands.execute.conditional.fail"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter portal_end`

### 10. `sculk` / `sculk_stepped_on` -> `sneaking` (`exact`)
- **Diff:** `$[1]: expected='15' actual='0'`
- **Expected (Paper 1.21.8):** `["1", "15"]`
- **Actual (atomic):** `["1", "0"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter sculk_stepped_on`

### 11. `villagers` / `villager_restock` -> `offer` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.villager.librarian, {buy: {id: "minecraft:paper", count: 24}, sell: {id: "minecraft:emerald", count: 1}, demand: -2, priceMultiplier: 0.05f, maxUses: 16})' actual='commands.data.entity.query(entity.minecraft.villager.librarian, {buy: {id: "minecraft:paper", count: 24}, sell: {id: "minecraft:emerald", count: 1}, demand: -32, priceMultiplier: 0.05f, maxUses: 16})'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.villager.librarian, {buy: {id: \"minecraft:paper\", count: 24}, sell: {id: \"minecraft:emerald\", count: 1}, demand: -2, priceMultiplier: 0.05f, maxUses: 16})"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.villager.librarian, {buy: {id: \"minecraft:paper\", count: 24}, sell: {id: \"minecraft:emerald\", count: 1}, demand: -32, priceMultiplier: 0.05f, maxUses: 16})"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter villager_restock`

### 12. `wardens` / `warden_smells` -> `suspects` (`exact`)
- **Diff:** `$: expected=0 actual=1`
- **Expected (Paper 1.21.8):** `0`
- **Actual (atomic):** `1`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter warden_smells`

### 13. `winds` / `winds_breeze_fights` -> `sounds` (`exact`)
- **Diff:** `$: len mismatch expected=5 actual=6`
- **Expected (Paper 1.21.8):** `["entity.breeze.charge", "entity.breeze.inhale", "entity.breeze.jump", "entity.breeze.shoot", "entity.breeze.slide"]`
- **Actual (atomic):** `["entity.breeze.charge", "entity.breeze.inhale", "entity.breeze.jump", "entity.breeze.land", "entity.breeze.shoot", "entity.breeze.slide"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter winds_breeze_fights`

### 14. `worldgen` / `worldgen_seed_42424242_overworld` -> `worldgen_snapshot` (`worldgen`)
- **Diff:** `blocks=99.99% biomes=100.00% heightmap=99.41% (MAE=0.01b)`
- **Expected (Paper 1.21.8):** `"{\"chunks\": {\"-1,-1\": {\"biomes\": [14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14,..."`
- **Actual (atomic):** `"{\"chunks\": {\"-1,-1\": {\"biomes\": [14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 0, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14, 14,..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter worldgen_seed_42424242_overworld`

### 15. `beasts` / `beast_allay_note` -> `one` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(block.minecraft.stone, {id: "minecraft:stone", count: 2})' actual='commands.data.entity.query(block.minecraft.stone, {id: "minecraft:stone", count: 1})'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(block.minecraft.stone, {id: \"minecraft:stone\", count: 2})"`
- **Actual (atomic):** `"commands.data.entity.query(block.minecraft.stone, {id: \"minecraft:stone\", count: 1})"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter beast_allay_note`

### 16. `client_view` / `client_view_swimming` -> `dry` (`exact`)
- **Diff:** `$.self.data.B: key mismatch missing=['6'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"attributes\": {\"B\": {\"22\": [0.1, [[\"minecraft:sprinting\", 0.3, 2]]]}}, \"blocks\": {\"163,120,3\": 0, \"163,120,4\": 0, \"163,120,5\": 0, \"163,121,3\": 0, \"163,121,4\": 0, \"163,121,5\": 0, \"163,122,3\": 0, \"163,122,4\": 0, \"163,122,5\": 0, \"..."`
- **Actual (atomic):** `"{\"self\": {\"attributes\": {\"B\": {\"22\": [0.1, [[\"minecraft:sprinting\", 0.3, 2]]]}}, \"blocks\": {\"163,120,3\": 0, \"163,120,4\": 0, \"163,120,5\": 0, \"163,121,3\": 0, \"163,121,4\": 0, \"163,121,5\": 0, \"163,122,3\": 0, \"163,122,4\": 0, \"163,122,5\": 0, \"..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_swimming`

### 17. `dragons` / `dragons_end` -> `gateways` (`exact`)
- **Diff:** `$: len mismatch expected=1 actual=2`
- **Expected (Paper 1.21.8):** `[2]`
- **Actual (atomic):** `[2, 18]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 18. `machines` / `machine_hopper_pot_and_shulker` -> `after_2_20t` (`exact`)
- **Diff:** `$.blocks: key mismatch missing=['161,120,0'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"blocks\": {\"160,119,0\": 10034, \"161,120,0\": 9993, \"163,119,0\": 10034}, \"data get block ~0 ~-1 ~0 Items\": [\"commands.data.block.query(160, 119, 0, [{Slot: 0b, id: \\\"minecraft:dirt\\\", count: 2}, {Slot: 1b, id: \\\"minecraft:stone\\\", count: ..."`
- **Actual (atomic):** `"{\"blocks\": {\"160,119,0\": 10034, \"163,119,0\": 10034}, \"data get block ~0 ~-1 ~0 Items\": [\"commands.data.block.query(160, 119, 0, [{Slot: 0b, id: \\\"minecraft:dirt\\\", count: 2}, {Slot: 1b, id: \\\"minecraft:stone\\\", count: 1}])\"], \"data get b..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter machine_hopper_pot_and_shulker`

### 19. `maps` / `map_larger` -> `near_2` (`exact`)
- **Diff:** `$[9]: expected='0505050505052d2d2d2d050505050505' actual='0505050505062d2d2d2d050505050505'`
- **Expected (Paper 1.21.8):** `"[\"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"0505050505052e2e2e2..."`
- **Actual (atomic):** `"[\"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"05050505050505050505050505050505\", \"0505050505052e2e2e2..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter map_larger`

### 20. `villagers` / `villager_restock` -> `restocks` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.villager.librarian, 1)' actual='commands.data.entity.query(entity.minecraft.villager.librarian, 0)'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.villager.librarian, 1)"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.villager.librarian, 0)"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter villager_restock`

### 21. `wardens` / `warden_comes_up` -> `can_be_hurt` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.warden, 450.0f)' actual='commands.data.entity.query(entity.minecraft.warden, 231.0f)'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.warden, 450.0f)"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.warden, 231.0f)"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter warden_comes_up`

### 22. `client_view` / `client_view_swimming` -> `pool` (`exact`)
- **Diff:** `$.self: key mismatch missing=['own'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"blocks\": {\"162,120,2\": 562, \"162,120,3\": 562, \"162,120,4\": 562, \"162,120,5\": 562, \"162,120,6\": 562, \"162,121,2\": 562, \"162,121,3\": 562, \"162,121,4\": 562, \"162,121,5\": 562, \"162,121,6\": 562, \"162,122,2\": 562, \"162,122,3\": 562, ..."`
- **Actual (atomic):** `"{\"self\": {\"blocks\": {\"162,120,2\": 562, \"162,120,3\": 562, \"162,120,4\": 562, \"162,120,5\": 562, \"162,120,6\": 562, \"162,121,2\": 562, \"162,121,3\": 562, \"162,121,4\": 562, \"162,121,5\": 562, \"162,121,6\": 562, \"162,122,2\": 562, \"162,122,3\": 562, ..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_swimming`

### 23. `dragons` / `dragons_end` -> `placed` (`exact`)
- **Diff:** `$: expected=3 actual=4`
- **Expected (Paper 1.21.8):** `3`
- **Actual (atomic):** `4`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 24. `maps` / `map_larger` -> `near_3` (`exact`)
- **Diff:** `$[6]: expected='05050505052d2d0505050505' actual='05050505062d2d0505050505'`
- **Expected (Paper 1.21.8):** `"[\"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"05050505052e2e0605050505\", \"05050505052d2d0505050505\", \"050505050504040405050505\", \"05050505050..."`
- **Actual (atomic):** `"[\"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"050505050505050505050505\", \"05050505052e2e0605050505\", \"05050505062d2d0505050505\", \"050505050404040405050505\", \"05050505050..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter map_larger`

### 25. `villagers` / `villager_gossip` -> `witness` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.villager.none, [{Type: "major_negative", Target: <uuid>, Value: 25}])' actual='commands.data.entity.query(entity.minecraft.villager.none, [{Type: "major_negative", Target: <uuid>, Value: 25}, {Type: "minor_negative", Target: <uuid>, Value: 5}])'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.villager.none, [{Type: \"major_negative\", Target: <uuid>, Value: 25}])"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.villager.none, [{Type: \"major_negative\", Target: <uuid>, Value: 25}, {Type: \"minor_negative\", Target: <uuid>, Value: 5}])"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter villager_gossip`

### 26. `wardens` / `warden_comes_up` -> `cannot_be_hurt` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.warden, 500.0f)' actual='commands.data.entity.query(entity.minecraft.warden, 333.0f)'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.warden, 500.0f)"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.warden, 333.0f)"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter warden_comes_up`

### 27. `client_view` / `client_view_swimming` -> `slow` (`exact`)
- **Diff:** `$.self.data.B: key mismatch missing=['6'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"attributes\": {\"B\": {\"22\": [0.1, []]}}, \"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:05\"}}, \"events\": []}, \"watcher\": {\"attributes\": {\"B\": {\"22\": [0.1, []]}}, \"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:00\"}}, \"events\": [], \"own\": {\"wayp`
- **Actual (atomic):** `{"self": {"attributes": {"B": {"22": [0.1, []]}}, "data": {"B": {"0": "0:00"}}, "events": []}, "watcher": {"attributes": {"B": {"22": [0.1, []]}}, "data": {"B": {"0": "0:00"}}, "events": []}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_swimming`

### 28. `dragons` / `dragons_end` -> `returns` (`exact`)
- **Diff:** `$: expected=False actual=True`
- **Expected (Paper 1.21.8):** `false`
- **Actual (atomic):** `true`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 29. `villagers` / `villager_golem` -> `remembered` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.villager.none, 1b)' actual='arguments.nbtpath.nothing_found(Brain.memories.minecraft:golem_detected_recently)'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.villager.none, 1b)"`
- **Actual (atomic):** `"arguments.nbtpath.nothing_found(Brain.memories.minecraft:golem_detected_recently)"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter villager_golem`

### 30. `wardens` / `warden_comes_up` -> `health` (`exact`)
- **Diff:** `$: expected='commands.data.entity.query(entity.minecraft.warden, 500.0f)' actual='commands.data.entity.query(entity.minecraft.warden, 379.0f)'`
- **Expected (Paper 1.21.8):** `"commands.data.entity.query(entity.minecraft.warden, 500.0f)"`
- **Actual (atomic):** `"commands.data.entity.query(entity.minecraft.warden, 379.0f)"`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter warden_comes_up`

### 31. `client_view` / `client_view_swimming` -> `up` (`exact`)
- **Diff:** `$.watcher.events: len mismatch expected=1 actual=0`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"events\": []}, \"watcher\": {\"events\": [[\"sound\", 1185, 7, [163.5, 121.875, 3.5], 0.005]], \"own\": {\"waypoints\": {\"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1\": \"116d696e6563726166743a64656661756c740001a3017903\"}}, \"state\": {\"B\": {\"pos\":..."`
- **Actual (atomic):** `{"self": {"events": []}, "watcher": {"events": [], "own": {"waypoints": {"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1": "116d696e6563726166743a64656661756c740001a3017903"}}, "state": {"B": {"pos": [163.5, 121.9, 3.5]}}}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_swimming`

### 32. `dragons` / `dragons_end` -> `shut` (`exact`)
- **Diff:** `$: expected=True actual=False`
- **Expected (Paper 1.21.8):** `true`
- **Actual (atomic):** `false`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 33. `wardens` / `warden_comes_up` -> `memories` (`exact`)
- **Diff:** `$: len mismatch expected=2 actual=1`
- **Expected (Paper 1.21.8):** `["dig_cooldown", "is_emerging"]`
- **Actual (atomic):** `["dig_cooldown"]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter warden_comes_up`

### 34. `client_view` / `client_view_gliding` -> `glides` (`exact`)
- **Diff:** `$.self.slots.0.6: expected='01ba0601000303' actual='01ba0601000304'`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"data\": {\"B\": {\"0\": \"0:80\", \"6\": \"21:01\"}}, \"events\": [], \"slots\": {\"0\": {\"6\": \"01ba0601000303\"}}}, \"watcher\": {\"data\": {\"B\": {\"0\": \"0:80\", \"6\": \"21:01\"}}, \"equipment\": {\"B\": {\"4\": \"01ba0601000302\"}}, \"events\": [], \"own\`
- **Actual (atomic):** `{"self": {"data": {"B": {"0": "0:80", "6": "21:01"}}, "events": [], "slots": {"0": {"6": "01ba0601000304"}}}, "watcher": {"data": {"B": {"0": "0:80", "6": "21:01"}}, "equipment": {"B": {"4": "01ba0601000303"}}, "events": []}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_gliding`

### 35. `dragons` / `dragons_end` -> `told_again` (`exact`)
- **Diff:** `$: len mismatch expected=0 actual=1`
- **Expected (Paper 1.21.8):** `[]`
- **Actual (atomic):** `[3001]`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 36. `client_view` / `client_view_gliding` -> `jumps` (`exact`)
- **Diff:** `$.watcher.own.waypoints.ba114a1d-e9cd-3c0f-9329-3719f41fd3c1: expected='116d696e6563726166743a64656661756c740001a3017803' actual='116d696e6563726166743a64656661756c740001a3017b03'`
- **Expected (Paper 1.21.8):** `{"self": {"events": []}, "watcher": {"events": [], "own": {"waypoints": {"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1": "116d696e6563726166743a64656661756c740001a3017803"}}, "state": {"B": {"pos": [163.5, 123.0, 3.5]}}}}`
- **Actual (atomic):** `{"self": {"events": []}, "watcher": {"events": [], "own": {"waypoints": {"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1": "116d696e6563726166743a64656661756c740001a3017b03"}}, "state": {"B": {"pos": [163.5, 123.0, 3.5]}}}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_gliding`

### 37. `dragons` / `dragons_end` -> `towers` (`exact`)
- **Diff:** `$: expected=3 actual=10`
- **Expected (Paper 1.21.8):** `3`
- **Actual (atomic):** `10`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter dragons_end`

### 38. `client_view` / `client_view_gliding` -> `lands` (`exact`)
- **Diff:** `$.watcher.equipment.B.4: expected='01ba0601000306' actual='01ba0601000307'`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:00\"}}, \"events\": []}, \"watcher\": {\"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:00\"}}, \"equipment\": {\"B\": {\"4\": \"01ba0601000306\"}}, \"events\": [[\"sound\", 1451, 7, [163.5, 120.0, 3.75], 0.15], [\"sound`
- **Actual (atomic):** `"{\"self\": {\"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:00\"}}, \"events\": []}, \"watcher\": {\"data\": {\"B\": {\"0\": \"0:00\", \"6\": \"21:00\"}}, \"equipment\": {\"B\": {\"4\": \"01ba0601000307\"}}, \"events\": [], \"own\": {\"waypoints\": {\"ba114a1d-e9cd-3c0f-9329-371`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_gliding`

### 39. `client_view` / `client_view_gliding` -> `sneaks` (`exact`)
- **Diff:** `$.self.slots.0.6: expected='01ba0601000306' actual='01ba0601000307'`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"data\": {\"B\": {\"0\": \"0:82\"}}, \"events\": [], \"slots\": {\"0\": {\"6\": \"01ba0601000306\"}}}, \"watcher\": {\"data\": {\"B\": {\"0\": \"0:82\"}}, \"equipment\": {\"B\": {\"4\": \"01ba0601000305\"}}, \"events\": [], \"own\": {\"waypoints\": {\"ba114a1d-e9cd-`
- **Actual (atomic):** `{"self": {"data": {"B": {"0": "0:82"}}, "events": [], "slots": {"0": {"6": "01ba0601000307"}}}, "watcher": {"data": {"B": {"0": "0:82"}}, "equipment": {"B": {"4": "01ba0601000306"}}, "events": []}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_gliding`

### 40. `client_view` / `client_view_riptide` -> `on` (`exact`)
- **Diff:** `$.watcher: key mismatch missing=[] extra=['state']`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"blocks\": {\"158,120,3\": 91, \"159,120,2\": 91, \"159,120,3\": 90, \"159,120,4\": 91, \"160,120,1\": 91, \"160,120,2\": 90, \"160,120,4\": 90, \"160,120,5\": 91, \"161,120,0\": 91, \"161,120,1\": 90, \"161,120,5\": 90, \"161,120,6\": 91, \"162,120,-1\"..."`
- **Actual (atomic):** `"{\"self\": {\"blocks\": {\"158,120,3\": 91, \"159,120,2\": 91, \"159,120,3\": 90, \"159,120,4\": 91, \"160,120,1\": 91, \"160,120,2\": 90, \"160,120,4\": 90, \"160,120,5\": 91, \"161,120,0\": 91, \"161,120,1\": 90, \"161,120,5\": 90, \"161,120,6\": 91, \"162,120,-1\"..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_riptide`

### 41. `client_view` / `client_view_riptide` -> `over` (`exact`)
- **Diff:** `$.self.events: len mismatch expected=3 actual=0`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"blocks\": {\"156,120,3\": 93, \"157,120,2\": 93, \"157,120,3\": 92, \"157,120,4\": 93, \"158,120,1\": 93, \"158,120,2\": 92, \"158,120,4\": 92, \"158,120,5\": 93, \"159,120,0\": 93, \"159,120,1\": 92, \"159,120,5\": 92, \"159,120,6\": 93, \"160,120,-1\"..."`
- **Actual (atomic):** `"{\"self\": {\"blocks\": {\"156,120,3\": 93, \"157,120,2\": 93, \"157,120,3\": 92, \"157,120,4\": 93, \"158,120,1\": 93, \"158,120,2\": 92, \"158,120,4\": 92, \"158,120,5\": 93, \"159,120,0\": 93, \"159,120,1\": 92, \"159,120,5\": 92, \"159,120,6\": 93, \"160,120,-1\"..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_riptide`

### 42. `client_view` / `client_view_riptide` -> `spins` (`exact`)
- **Diff:** `$.self.data.B: key mismatch missing=[] extra=['1']`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"data\": {\"B\": {\"6\": \"21:00\", \"8\": \"0:00\"}}, \"events\": [[\"sound_entity\", 1470, 7, \"B\", 1.0]], \"slots\": {\"0\": {\"36\": \"01f709020003010a011f02\"}}}, \"watcher\": {\"data\": {\"B\": {\"6\": \"21:00\", \"8\": \"0:00\"}}, \"equipment\": {\"B\": {\"0`
- **Actual (atomic):** `"{\"self\": {\"data\": {\"B\": {\"1\": \"1:ac02\", \"6\": \"21:00\", \"8\": \"0:00\"}}, \"events\": [[\"sound\", 1470, 7, [163.5, 120.0, 3.5], 1.0]], \"slots\": {\"0\": {\"36\": \"01f709020003010a011f02\"}}}, \"watcher\": {\"data\": {\"B\": {\"1\": \"1:ac02\", \"6\": \"21:00\", \`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_riptide`

### 43. `client_view` / `client_view_riptide` -> `trident` (`exact`)
- **Diff:** `$.watcher.events: len mismatch expected=4 actual=3`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"attributes\": {\"B\": {\"4\": [4.0, [[\"minecraft:base_attack_speed\", -2.9, 0]]]}}, \"blocks\": {\"163,120,3\": 86}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\"..."`
- **Actual (atomic):** `"{\"self\": {\"attributes\": {\"B\": {\"4\": [4.0, [[\"minecraft:base_attack_speed\", -2.9, 0]]]}}, \"blocks\": {\"163,120,3\": 86}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\"..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_riptide`

### 44. `client_view` / `client_view_stuck` -> `arrow` (`exact`)
- **Diff:** `$.self.events[1][3]: type mismatch expected='type6#1' actual=0`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"data\": {\"B\": {\"12\": \"1:01\", \"9\": \"3:41980000\"}}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_`
- **Actual (atomic):** `"{\"self\": {\"data\": {\"B\": {\"12\": \"1:01\", \"9\": \"3:41980000\"}}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_stuck`

### 45. `client_view` / `client_view_souls` -> `bare` (`exact`)
- **Diff:** `$.self: key mismatch missing=['blocks'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"attributes\": {\"B\": {\"0\": [0.0, []], \"1\": [0.0, []], \"21\": [0.0, []], \"22\": [0.1, []]}}, \"blocks\": {\"169,111,2\": 92}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\":..."`
- **Actual (atomic):** `"{\"self\": {\"attributes\": {\"B\": {\"0\": [0.0, []], \"1\": [0.0, []], \"21\": [0.0, []], \"22\": [0.1, []]}}, \"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\"..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_souls`

### 46. `client_view` / `client_view_souls` -> `soil` (`exact`)
- **Diff:** `$.self: key mismatch missing=['own'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"attributes\": {\"B\": {\"0\": [0.0, [[\"minecraft:armor.boots\", 2.0, 0]]], \"1\": [0.0, [[\"minecraft:armor.boots\", 0.0, 0]]], \"21\": [0.0, [[\"minecraft:enchantment.soul_speed/feet\", 1.0, 0]]], \"22\": [0.1, [[\"minecraft:enchantment.soul_..."`
- **Actual (atomic):** `"{\"self\": {\"attributes\": {\"B\": {\"0\": [0.0, [[\"minecraft:armor.boots\", 2.0, 0]]], \"1\": [0.0, [[\"minecraft:armor.boots\", 0.0, 0]]], \"21\": [0.0, [[\"minecraft:enchantment.soul_speed/feet\", 1.0, 0]]], \"22\": [0.1, [[\"minecraft:enchantment.soul_..."`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_souls`

### 47. `client_view` / `client_view_souls` -> `walks` (`exact`)
- **Diff:** `$.self.events: len mismatch expected=20 actual=0`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"events\": [[\"level_particles\", \"0000406467eb7b7a9cfd405e06666668000040125b7979d69540000000003dcccccdbe4ccccd3f8000000000000028\"], [\"level_particles\", \"000040646a5b7d877032405e0666666800004012f7a4163eb1a8000000003dcccccdbe4ccccd..."`
- **Actual (atomic):** `{"self": {"events": []}, "watcher": {"events": [], "own": {"waypoints": {"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1": "116d696e6563726166743a64656661756c740001a3017804"}}, "state": {"B": {"pos": [163.5, 120.0, 4.5]}}}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_souls`

### 48. `client_view` / `client_view_horse` -> `jumps` (`exact`)
- **Diff:** `$.watcher: key mismatch missing=['own'] extra=[]`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"events\": [[\"sound\", 773, 6, [163.5, 120.0, 3.5], 0.4]]}, \"watcher\": {\"events\": [[\"sound\", 773, 6, [163.5, 120.0, 3.5], 0.4]], \"own\": {\"waypoints\": {\"ba114a1d-e9cd-3c0f-9329-3719f41fd3c1\": \"116d696e6563726166743a64656661756c740..."`
- **Actual (atomic):** `{"self": {"events": [["sound", 773, 6, [163.5, 120.0, 3.5], 0.4]]}, "watcher": {"events": [["sound", 773, 6, [163.5, 120.0, 3.5], 0.4]]}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_horse`

### 49. `client_view` / `client_view_horse` -> `mounts` (`exact`)
- **Diff:** `$.self.events: len mismatch expected=4 actual=3`
- **Expected (Paper 1.21.8):** `"{\"self\": {\"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_event\": {\"action\": \"show_entity\", \"id\": \"minecraft:...`
- **Actual (atomic):** `"{\"self\": {\"events\": [[\"chat\", {\"color\": \"gray\", \"italic\": \"1\", \"translate\": \"chat.type.admin\", \"with\": [{\"click_event\": {\"action\": \"suggest_command\", \"command\": \"/tell OracleA\"}, \"hover_event\": {\"action\": \"show_entity\", \"id\": \"minecraft:...`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_horse`

### 50. `client_view` / `client_view_camel` -> `again` (`exact`)
- **Diff:** `$.self: key mismatch missing=[] extra=['blocks']`
- **Expected (Paper 1.21.8):** `{"self": {"events": [["sound", 237, 6, [163.5, 120.0, 3.5], 0.8]]}, "watcher": {"events": [["sound", 237, 6, [163.5, 120.0, 3.5], 0.8]]}}`
- **Actual (atomic):** `{"self": {"blocks": {"169,109,3": 89}, "events": [["sound", 237, 6, [163.5, 120.0, 3.5], 0.8]]}, "watcher": {"blocks": {"169,109,3": 89}, "events": [["sound", 237, 6, [163.5, 120.0, 3.5], 0.8]]}}`
- **Repro:** `python parity-tests/run.py --target atomic --compare --filter client_view_camel`
