# Large edits

Everything `atomic_sdk::edit` understands: actions, patterns, masks and formulas. The [reference](reference.md#large-edits) shows how to use it. The plugin [`worldedit`](../plugins.md#worldedit) takes the same patterns, masks and formulas in its commands. *Since 1.3.*

## Regions

| Region | What it is |
| --- | --- |
| `Region::cuboid(from, to)` | A box with both corners. |
| `Region::sphere(center, radius)`, `Region::Ellipsoid { center, radius: [x, y, z] }` | Half a block is added to the radius, as spheres of blocks look best. |
| `Region::Cylinder { center, radius: [x, z], min_y, max_y }` | Upright. |
| `Region::Polygon { corners: vec![(x, z)], min_y, max_y }` | Upright, with any number of corners. |
| `Region::Convex { corners }` | The smallest shape without dents that has all of these blocks. |
| `Region::Pyramid { base, size }` | |
| `Region::Blocks { blocks }` | Just these. |
| `Region::Found` | What the last `Action::Find` of the session found. |
| `region.shell()` | The outermost blocks of any of them. |

## Actions

| Action | What it does |
| --- | --- |
| `Set { pattern }`, `Replace { from, to }` | Also as `Action::set("stone")` and `Action::replace("dirt", "stone")`. Without `from`, everything but air. |
| `Overlay`, `Lay` | A pattern on top of the ground, or instead of its uppermost block. |
| `Walls`, `Faces`, `Center` | The outside of the region with or without top and bottom, and its middle. |
| `Hollow { thickness, pattern }` | Leaves a shell of the things in the region. |
| `Naturalize`, `Smooth`, `Fall`, `Flora`, `Forest`, `Pumpkins`, `Caves`, `Ores`, `Ore`, `Snow`, `Thaw`, `Green` | Landscapes. |
| `Line { points, pattern, radius, hollow, curve }` | Through all points, straight or bent. |
| `Move { by, .. }`, `Stack { by, times, .. }` | |
| `Regenerate { seed, biomes }` | As the generator of the World made it. |
| `Generate`, `GenerateBiome`, `Deform` | Shapes from a [formula](#formulas). |
| `SetBiome { biome }`, `Biomes` | Biomes come in cubes of 4 blocks. `Biomes` gives back which there are. |
| `Fill`, `Drain`, `FixFluid`, `Flood`, `Find`, `FloatingTree`, `Plant` | From one block on. They need no region. |
| `Morph`, `Blend`, `Height`, `Stencil`, `Layers`, `Splatter`, `Scatter`, `Shatter`, `Rock`, `Surface` | Brushes. They need no region. |
| `RemoveEntities { kinds, named, tamed }` | Undo brings them back. |
| `Count { mask }`, `Distribution { states }` | Change nothing and give back numbers. |
| `Copy`, `Cut`, `Paste`, `Rotate`, `Flip`, `ClearClipboard` | The clipboard. `Action::copy(origin)` and `Action::paste(at)` for the usual case. |
| `Save { file, overwrite }`, `Load { file }`, `DeleteFile { file }`, `Files` | Sponge schematics in the `schematics/` folder of the server. |
| `Undo { times }`, `Redo { times }`, `ClearHistory` | The history. |

## Patterns

What blocks become.

| Pattern | Example | What it sets |
| --- | --- | --- |
| Block | `oak_log[axis=x]` | This block. Numbers of 1.12 such as `35:14` work, too. |
| Several | `50%stone,30%dirt,andesite` | One of them by chance. |
| Data | `chest{Items:[{Slot:0b,id:"minecraft:stone",count:1}]}` | The block with this data. |
| Text | `oak_sign\|Hello_there\|you`, `player_head\|Alice`, `spawner\|zombie` | Signs, heads and spawners. |
| Tag | `##logs`, `##*slabs` | A block of a tag, with `*` in any state. |
| Any state | `*oak_stairs` | |
| Kind | `^birch_stairs` | Another block with the properties of the old one. |
| Properties | `^[waterlogged=true]` | The old block with other properties. |
| Group | `(stone,dirt)` | For use within others. |
| Formula | `=x%16` | The state with this number. |
| Clipboard | `#clipboard`, `#clipboard[@1,2,3]` | The clipboard over and over, shifted. |
| Nothing | `#existing` | What is there. |
| Noise | `#simplex[10][stone,dirt]` | Spots of this size. Also `#perlin`, `#voronoi`, `#rmf`. |
| In turn | `#linear[stone,dirt][2]` | One after the other. Also `#linear2d`, `#linearx`, `#lineary`, `#linearz`. |
| Shifted | `#offset[1][0][-1][#clipboard]` | A pattern from elsewhere. `#spread`, `#solidspread` and `#surfacespread` shift by chance. |
| Flat | `#nox[..]`, `#noy[..]`, `#noz[..]` | The same along an axis. |
| Depends | `#mask[>air][stone][dirt]` | The second if the mask fits, else the third. |
| Color | `#color[200][30][30]`, `#averagecolor[r][g][b]`, `#lighten[20]`, `#darken[20]`, `#saturate[50]`, `#desaturate[50]` | The full block with the nearest color, as maps show it. |

## Masks

Which blocks fit. Of several with commas between them, one has to; with spaces between them, all.

| Mask | Example | What fits |
| --- | --- | --- |
| Block | `stone`, `oak_stairs[half=top]` | With the properties that are said. |
| Tag | `##logs` | |
| Name | `*_wool` | Every block whose name looks like this. |
| Not | `!air` | |
| Above, below | `>grass_block`, `<#solid` | Blocks above grass, blocks below something solid. |
| Next to | `~water`, `~stone[2][4]` | Two to four of its sides touch stone. |
| Beside | `\|air` | The same for the four sides around it. |
| Properties | `^[waterlogged=true]` | |
| Slope | `/[30][60]` | Ground this steep, in degrees. |
| Chance | `%50` | Half of all blocks. |
| Formula | `=y>60` | Where it is true. |
| Biome | `$plains,desert` | |
| Kinds | `#existing`, `#air`, `#solid`, `#fullcube`, `#liquid`, `#hasentity`, `#true`, `#false` | |
| Place | `#surface`, `#wall`, `#ground`, `#region`, `#yrange[0][64]`, `#radius[x][y][z][min][max]` | |
| Light | `#light[0][7]`, `#skylight`, `#blocklight`, `#nolight`, `#opacity`, `#emittedlight` | |
| Noise | `#simplex[10][0][50]` | Size, least and most in percent. |
| Within others | `#not[..]`, `#offset[0][5][0][air]`, `#adjacent[stone][1][3]` | |

## Formulas

Numbers, `x`, `y`, `z`, variables of your own, `+ - * / % ^`, comparisons, `&&`, `||`, `!`, `a ? b : c`, and `if`, `while`, `for` and `return` as in Java. The last value counts.

Formulas run outside the tick. An edit fails with an error, and changes nothing, if a loop goes round 100,000 times for one block, or if its formulas take more than 10 seconds together, plus 2 seconds for every 10 million blocks.

- `Generate` sets blocks where the formula is above 0. `Deform` takes every block from where the formula puts `x`, `y` and `z`: `y-=0.2*sin(x*5)` makes waves.
- `Coordinates` say where 0 is and how long 1 is: `Unit` goes from -1 to 1 within the region, `World` has the coordinates of the world, `From(pos)` and `Center` count blocks from a place.
- Functions: `abs`, `sqrt`, `cbrt`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `sinh`, `cosh`, `tanh`, `exp`, `ln`, `log10`, `floor`, `ceil`, `round`, `rint`, `min`, `max`, `random`, `randint`, `perlin`, `voronoi`, `ridgedmulti`, `rotate`, `swap`, `query`, `queryAbs`, `queryRel`.

## What to know

- An edit sees the world as it was when its turn came. What players change meanwhile within the same sections of 16 x 16 x 16 blocks may be covered by it.
- Neighbours are not told: sand stays in the air, water does not flow until something touches it. Containers that are replaced drop nothing.
- No events fire. The mask is the way to keep an edit out of protected places.
- Patterns and masks with chance come out different every time, unless you give a `seed`.
- `structure_void` stands for gaps in the clipboard, so it is never pasted.

| What | Limit |
| --- | --- |
| Blocks an edit looks at | 2,048 million |
| Edits of a session that wait | 256 |
| Edits of a session that can be undone | 64, and 512 MB for all sessions of an Instance together |
| Clipboard, history | Until the Instance falls asleep or the server stops |
