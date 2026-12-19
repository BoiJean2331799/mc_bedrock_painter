# mc_bedrock_painter

A terrain painter for **Minecraft Bedrock Edition**, like WorldPainter but writing Bedrock
worlds directly. Bedrock add-ons can't change the shape of terrain, so the way to get a
hand-shaped world on Bedrock is to build the world file itself.

**Status:** phase 6 of the plan. The **Bedrock Painter** app opens a window with a map you can
paint on: raise, lower, smooth, flatten and add noise, paint ground types, biomes, trees and
plants, with undo and redo and a 3D view beside the map that updates while you paint, then
export a Bedrock world. Under it, a Rust library writes Bedrock worlds and the `bpaint`
command-line tool turns heightmap images into terrain.

## The app

### Download

Every push builds the app for Windows, Mac and Linux. On GitHub, open **Actions**, pick the
newest green **CI** run, and download from **Artifacts** at the bottom:

- **bedrock-painter-windows**: the installer (`Bedrock Painter_…_x64-setup.exe`)
- **bedrock-painter-macos**: a `.dmg` that runs on Intel and Apple Silicon Macs
- **bedrock-painter-linux**: a `.deb` and an `.AppImage`

The `bpaint` command-line tool is a separate download, **bpaint-command-line-…**; it runs in a
terminal, so open the app itself, not `bpaint`, to paint. The builds aren't signed yet, so the
first time: on a Mac, open the app, then go to System Settings > Privacy & Security and choose
**Open Anyway**; on Windows, choose **More info** > **Run anyway**.

### Use

1. **New** makes a project from a heightmap picture (the same options as `bpaint import`),
   from made-up land, or a flat world. **Generate** makes up the land: one big island, many
   islands, a continent, mountains or rolling hills, with a pattern number (each gives other
   land of the same kind), roughness, how much the mountains rise (**Mountains**), how wide
   they are (**Mountain size**), their shape from round to jagged (**Mountain shape**), size,
   lowest and highest y and sea level. A small picture shows the land as you change them.
   Hills and single mountains keep their size in blocks (about 230 across), so their sides
   stay near 45 degrees on any map, with sharp ridges, cliffs and ledges when the shape is
   craggy or jagged; big maps get longer ranges standing on raised ground. Move Mountain
   size left for smaller, steeper mountains.
   Islands and continents always
   fade into shallow sea before the map's edge, so no coast is cut off by the border.
   **Start from** sets every slider for a kind of place: Archipelago, Tropical atoll, Fjord
   coast, Alpine lakes, Volcanic island, River plains or Badlands mesas. The kinds of land also
   include an atoll (a ring of reef islands round a lagoon) and a volcano island with a crater.
   Folding groups under the picture give finer control:
   - **Islands and coast:** how many big, medium and small islands; land share (mostly sea
     to mostly land); islands in one chain or spread out; a smooth or ragged coastline with
     bays and fjords; beach width.
   - **Water:** how many lakes and how big (lakes sit in hollows, mountain lakes too, with
     their water above the sea); how many rivers and how wide; a shallow or deep sea floor.
   - **Land shape:** how much flat land; plateaus and mesas; where the mountains go (the
     middle, the coast, scattered or one long spine); valley depth.
   - **Painting:** paints the new map as it is made, with sliders for sand by the water,
     forests on the lower hills (oak and birch low down, spruce higher), bare stone on
     steep and high ground, and how far down snow comes. **Dry land** paints red sand,
     terracotta and acacia in the badlands biome instead. All of it is ordinary paint you
     can change after.
2. Paint with the left mouse button. Hold it still to keep working.
   - **Raise** and **Lower** add or remove ground; **Smooth** evens out bumps;
     **Flatten** levels to the height where the stroke started; **Noise** adds rough bumps;
     **Erode** rains on the ground under the brush, so water carves small gullies and steep
     bits crumble.
   - **Size** is the brush radius in blocks; **Strength** is how much each dab changes.
   - **Ground** paints a ground type (20 of them: grass, dirt, podzol, moss, mud, sand,
     red sand, gravel, clay, stone, terracotta, snow, packed ice and more). The top block and
     the soil under it change in the world.
   - **Biome** paints one of 36 biomes, which sets grass and water colours, weather and which
     animals spawn. Tick **Show painted biomes on the map** to see them.
   - **Trees** paints oak, birch, spruce, jungle, acacia, dark oak or cherry trees, or grass and
     flowers. Each stroke adds more; the dots on the map are the exact trees the world gets.
   - **Scatter** (or S) sprinkles stones, boulders, fallen logs and bushes on the ground, and
     moss or rocky patches that replace its top. Each object sits on the ground where it lands,
     and the dots on the map are the exact objects the world gets.
   - **Your own…**, under Trees or Scatter, makes a kind of your own from one or more
     `.mcstructure` files (pick several at once). Each one painted gets one of them, picked by
     its **Pick chance** slider in **Edit…**, which also sets how many there are at full
     density, whether each is turned a random way, and how far it sinks into the ground. They
     keep off water and structures, and their bottom reaches down to the ground on slopes.
   - While Trees, Scatter, Caves or Resources is picked, the rest of the map turns mostly grey
     and that tool's paint shows in a strong colour with a light edge, so even thin paint stands
     out.
   - **Presets** (or P) paints a mix in one stroke: a preset holds a ground type, a biome, and
     any trees, plants, scatter, your own kinds, caves or resources, each with its own density.
     **New…** and **Edit…** make and change them; Erase takes all of it away. Presets are saved
     in the project.
   - **Density**, for Trees, Scatter and Caves, is the most a stroke builds up to: 30% gives a
     sparse wood, 100% a thick forest. Painting over a thicker area thins it to the density.
   - **Caves** (or C) paints caves under the ground: **Caves** are wide winding tunnels
     that climb and dip, **Caverns** big open rooms with the odd pillar, **Chasms** deep cracks that open at the surface, and
     **Overhangs** hollow out the ground under a thin roof, for cliffs and ledges. Each stroke
     adds more, and the map shows striped areas where caves go. **Cave settings…** sets the
     deepest y, how many blocks of ground stay over them (0 lets them break through), where
     lava fills the bottom, how often a cave ends in an underground lake (lava lakes deep
     down, mostly water higher up, each in a stone basin so it doesn't run into the caves
     around it), a pattern number (another number gives other caves in the same
     places), and how many caves, caverns and chasms go under the whole map. Nothing opens up
     next to the sea, so it can't drain in.
   - **Resources** (or O) paints a place richer or poorer in ores: **More resources** up to
     four times the usual amount, **Fewer resources** down to none, by the brush's density.
     Every export already fills the underground the way the game does, painted or not: coal,
     copper, iron, gold, redstone, lapis and diamonds at the game's heights, emeralds inside
     mountains, pockets of dirt, gravel, granite, diorite, andesite and tuff, deepslate below
     y 0 and amethyst geodes. **Resource settings…** sets how much of each goes under the
     whole map (100% is like a normal world), turns deepslate off, and changes the pattern
     number. Ores only replace stone, so caves, lakes and the ground on top stay as painted.
   - Pick from the list under the tools. Tick **Erase** (or press X) to remove what you picked.
   - **Brush shape** works for every tool. Pick round, square or one of eight picture brushes
     (mountain, mountain range, crater, hills, plateau, rocks, dunes, spots). Round and square
     have an **Edge**: smooth, straight, hard, dome or spike. **Turn** rotates the brush, and
     the outline on the map shows its shape. **Add PNG…** makes a brush from any picture:
     white paints fully, black not at all. The app keeps its own copy, and **Remove** deletes
     that copy.
   - **Make…** opens the brush maker, to draw a brush of your own. Paint white and black on a
     square picture with a pen you set (size, softness, strength; the right mouse button paints
     black). Start from a circle, star, ridge, ring, crater, noise (bump size, roughness,
     pattern number) or the land in the middle of the map, which you zoom to take more or less
     of. **Invert**, **Blur** and **Fade edge** change the whole picture, and Ctrl+Z steps
     back. **Add to brushes** puts it in the list for next time too; **Save as PNG…** keeps a
     file to share.
3. **Erode…** (or R) erodes a whole area at once: what's on screen, or the whole map. Rain
   carves valleys and leaves the soil it carries lower down; **Carving** sets how deep it cuts.
   **Crumble steep slopes** lets ground steeper than the angle you pick slide down. The map
   shows the result while you move the sliders, **Rain again** tries other raindrops, and
   **Apply** keeps it as one undo step (**Cancel** puts it back). The edge of the area fades
   out over 12 blocks, so there is no step where it stops.
4. **Structures** (or 0) places your own builds. **Import…** reads a `.mcstructure` file
   (made with a structure block or a structure editor) and keeps a copy in the project.
   **Editor…** opens the structure editor in a window of its own: build a structure block by
   block, or open a Bedrock `.mcstructure` or a Java `.nbt`, and save it as either. It draws
   blocks with Minecraft's vanilla textures: **Download textures** under Files gets them once
   from Mojang's own bedrock-samples on GitHub (about 1.5 MB) and the editor remembers them,
   or pick your own copy of the pack's `.zip` or folder. **Use on the map** adds what you built to this list.
   Pick one in the list, and a dashed outline follows the mouse; click to place it. Click a
   placed one to pick it, drag it to move it, **Left** and **Right** (or , and .) turn it,
   **Mirror** (or M) flips it, and Delete takes it off. **Ground** decides what happens under
   it: **Fill under it** builds the ground up so nothing floats, **Flatten** levels a pad
   with a soft edge, and **As is** leaves the ground alone. **Sink** lowers it into the
   ground, and **Air in it clears the ground** empties rooms that would be full of dirt.
   Trees keep out of the way, and the 3D view shows the blocks. Chests keep what is in them,
   and old blocks such as `log` and `planks` keep the version they were saved with, so the
   game updates them itself.
5. **Add-ons** puts your own behavior and resource packs into the world. **Add…** reads a
   `.mcaddon`, `.mcpack` or `.zip` (packs inside packs too) and keeps a copy in the project,
   so every world you export has them turned on, ready to play. Custom blocks from a behavior
   pack show up at the end of the **Ground** list, coloured from their top texture, and paint
   the top block (the soil under it stays as the ground rules make it). Adding a newer
   version of a pack replaces the old one. **Remove** takes a pack out; ground painted with
   its blocks stays painted and comes back if you add it again.
6. Scroll to zoom. Drag with the right or middle button, or hold Space and drag, to move.
7. **3D view** opens a 3D picture of what the map shows, beside it. It follows the map as you
   move and zoom, and changes while you paint. Drag in it to turn, right-drag to move, scroll
   to zoom. It shows painted ground and trees too. **Blocks near the middle** shows the
   128 × 128 blocks around the middle as Minecraft-style blocks (flat colours, no textures),
   with painted caves cut out of them down to 64 blocks under the ground, and their water
   and lava shown.
8. **Open** opens a `.bpaint` project, or turns a Minecraft Bedrock world into a new project:
   pick its `.mcworld` file, a `.zip` with the world in it, or the `level.dat` inside a world
   folder. The project gets the world's land shape, its ground (grass, sand, stone, snow and
   so on), its biomes and its sea level. Trees, buildings, caves and everything under the
   ground are left out, so exporting it again gives the land without them. Only the
   overworld is read, up to 16384 × 16384 blocks.
9. **Save** writes a `.bpaint` project. **Export world** writes a `.mcworld` file, a `.zip`
   file or a world folder for a server, with the world name, game mode, sea level and snow
   line. A `.zip` holds the same world as a `.mcworld` (rename it to open it in the game);
   tick **Put the world in a folder inside the zip** to get a folder named after the world,
   ready to unzip into a server's `worlds` folder. **Past the map edge** picks what the game
   makes beyond the painted map: an empty void (the default), an endless ocean (water up to
   the sea level over sand 18 blocks down), a flat grass plain one block above the sea, or
   Minecraft's own terrain. It is kept in the project; Update a world folder leaves the
   world's own choice as it was. **Save as: Heightmap picture** saves the ground height
   alone as a 16-bit grey PNG, for other tools or a new project; the message after says
   which y black and white stand for.
   **Update a world folder** goes back to a world folder you exported before (a server's
   world, or one in the game's `minecraftWorlds` folder) and rewrites only the chunks you
   changed since, so what players built everywhere else stays. Close the world or stop the
   server first.

| Keys | |
| --- | --- |
| Ctrl/Cmd + Z, Ctrl/Cmd + Shift + Z (or Y) | Undo, redo |
| Ctrl/Cmd + S, Ctrl/Cmd + Shift + S | Save, save as |
| Ctrl/Cmd + N, O, E | New, open, export |
| 1 to 5 | Raise, lower, smooth, flatten, noise |
| 6, 7, 8, 9, 0 | Ground, biome, trees, erode, structures |
| C, S, O | Caves, scatter, resources |
| R | Erode a whole area |
| X | Erase on or off |
| [ and ] | Smaller or bigger brush |
| , and . | Turn the brush 15° left or right (a structure: a quarter turn) |
| M, Delete, Esc | Structures: mirror, take off, let go of the picked one |
| F, + and − | Show the whole map, zoom in, zoom out |
| V | Show or hide the 3D view |
| B | Blocks near the middle of the 3D view, on or off |

The map is coloured by height (sand, grass, rock, snow; blue under the sea) and shaded as if
lit from the north-west. Starting the app with a `.bpaint` file's path, such as
`bedrock-painter island.bpaint`, opens that project.

### Build it yourself

You need Rust and Node.js 22. On Linux, also the WebKitGTK libraries
(`libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libxdo-dev libssl-dev`).

```
cd app
npm install
npx tauri dev      # run with live reload
npx tauri build    # make an installer
```

## The command-line tool

### Try it

You need Rust (https://rustup.rs).

```
cargo run --release -p bpaint -- hello --mcworld hello.mcworld
cargo run --release -p bpaint -- hello --out hello_world --chunks 8
cargo run --release -p bpaint -- check hello_world
```

`hello` writes a test world: grass, dirt and stone on bedrock, 8 x 8 chunks (128 x 128 blocks)
around x = 0, z = 0, with a hill in the middle and the spawn on top of it. Outside the
painted area the world is empty (void).

Options: `--chunks N` (1 to 64), `--name NAME`, `--survival` (default is creative).

### Import a heightmap

A heightmap is a grey image where brighter means higher. Each pixel becomes one column of
the world, and the middle of the image lands on x = 0, z = 0.

```
cargo run --release -p bpaint -- island island.png --size 1024 --seed 1
cargo run --release -p bpaint -- info island.png
cargo run --release -p bpaint -- import island.png --mcworld island.mcworld --name "Painter Island"
```

`island` draws a test island, so you can try this without a heightmap of your own. `info`
prints the image's size, bit depth and value range. `import` builds the world:

| Option | Default | What it does |
| --- | --- | --- |
| `--min-y Y`, `--max-y Y` | 30, 140 | Block heights of the darkest and brightest pixel |
| `--keep-range` | off | Map 0 and the image type's top value (255 or 65,535) to `--min-y` and `--max-y`, instead of the image's own darkest and brightest pixel |
| `--sea-level Y` | 62 | Water fills every column up to this height |
| `--snow-line Y` | 3/4 of the way from sea to `--max-y` | Ground this high is snow |
| `--scale F` or `--size WxH` | none | Resize first: bilinear when growing, averaging when shrinking |
| `--blur R` | 0 | Smooth the heights; 8-bit images often need 1 or 2 to hide steps |
| `--out DIR`, `--mcworld FILE` or `--zip FILE` (with `--zip-folder NAME` to put the world in a folder inside it) | `imported_world` folder | Where to save |
| `--name NAME`, `--survival` | file name, creative | World name and game mode |
| `--beyond void\|ocean\|plain\|normal` | void | What the game makes past the edge of the map |

16-bit grey PNGs give the smoothest slopes. 8-bit and colour PNGs work too; colour is read as
the average of red, green and blue.

Surface rules, from the column's height and its slope to the four next to it:

- under deep water (12 blocks or more): gravel; under shallow water: sand
- up to 2 blocks above the sea: beach sand
- 3 or more blocks above or below a neighbour: bare stone
- above the snow line: snow
- everywhere else: grass on 3 blocks of dirt

All columns sit on stone with bedrock at the bottom. Each chunk gets the ocean, beach or
plains biome, whichever covers most of it. A 1024 x 1024 island builds and saves in about
2 seconds on 4 cores, using about 200 MB of memory.

Big worlds are built and written in strips of about 4096 chunks, one after the other, so
the whole world is never in memory. Each strip runs the length of the map, in the order
the world file keeps its chunks, so writing stays fast. On 4 cores, a 4096 x 4096 world takes about 27
seconds and under 300 MB; 8192 x 8192 about 110 seconds; the largest map, 16384 x 16384
(a million chunks), about 8 minutes and under 400 MB.

## Projects

A project is the map you work on, saved as one `.bpaint` file, separate from the world it
exports to. The app opens and saves these, and `bpaint` can make one from a heightmap or
made-up land and export it.

```
cargo run --release -p bpaint -- project new island.bpaint --from island.png --name "Painter Island"
cargo run --release -p bpaint -- project new peaks.bpaint --generate mountains --seed 4 --size 2048x2048
cargo run --release -p bpaint -- project heightmap peaks.bpaint peaks.png
cargo run --release -p bpaint -- landscape islands.png --kind islands --seed 9
cargo run --release -p bpaint -- project info island.bpaint
cargo run --release -p bpaint -- project export island.bpaint --mcworld island.mcworld
cargo run --release -p bpaint -- project update island.bpaint "worlds/Painter Island"
```

`project update` rewrites only the chunks that changed since that folder was exported (every
export leaves a `bedrock_painter.txt` in the world with a fingerprint of each chunk). Chunks
players built in stay as they are, unless you painted over them.

`project new --generate` takes a kind of land (island, islands, continent, mountains, hills,
atoll or volcano) or a ready-made place (archipelago, fjords, alpine, river-plains, mesas, or
atoll and volcano with `--preset`), and `--seed`, `--size WxL`, `--min-y`, `--max-y`,
`--sea-level`, `--roughness 0-1`, `--mountains 0-1` and the finer settings listed by
`bpaint` (`--islands 2,5,20`, `--lakes 0.6`, `--place spine`, `--auto-paint`, `--dry` and more);
`landscape` saves the same land as a 16-bit heightmap instead. `project heightmap` saves a
project's ground as a heightmap and says which y black and white stand for.

`project new --from` takes the same options as `import`. Exporting a project builds exactly the same
blocks as importing the heightmap directly.

Inside, the map is split into tiles of 128 x 128 columns. Each column has a height kept to
1/256 of a block, so small brush strokes add up, and a strength from 0 to 255 for each paint
layer (layers will choose materials and plants later). A column can also be empty (void).

- **File:** a zip holding `project.json` (format version, export settings, layer names, tile
  list) and one `tiles/X_Z.tile` per tile. Opening reads only `project.json`; tiles load when
  first used, so large maps open at once. Saving writes a new file beside the old one and
  then swaps it in, so a crash never leaves a half-written project. Unchanged tiles are
  copied without being read.
- **Versions:** files from older versions are upgraded when opened; a file from a newer
  version of the app is refused with a message, rather than opened and damaged.
- **Undo and redo:** changes are grouped into steps, such as one brush stroke. Each step keeps
  a copy of every tile it changed, up to 512 MB of history, dropping the oldest steps first.

## Load it on a Bedrock Dedicated Server

1. Stop the server.
2. Export with **Save as: .zip file** and **Put the world in a folder inside the zip** (or
   `--zip hello.zip --zip-folder "Bedrock Painter test"`) and unzip it into the server's
   `worlds` folder. A `.mcworld` works too: rename it to `.zip` and extract it into a new
   folder inside the server's `worlds` folder, for example `worlds/Bedrock Painter test/`. The folder must directly hold
   `level.dat`, `levelname.txt` and `db`.
3. In `server.properties`, set `level-name=Bedrock Painter test`.
4. Start the server and join.

On a Windows PC with Minecraft installed, double-clicking a `.mcworld` imports it into the game.
Add-ons go with the world: they are inside it, in `behavior_packs` and `resource_packs`, so the
server loads them from the world folder. A pack that needs experiments turned on still needs
them, as it would without the app.

## Layout

```
crates/bedrock   library: NBT, subchunks, LevelDB, level.dat, World
crates/terrain   heightmaps, surface rules, parallel generation, test island
crates/project   projects: tiles, undo and redo, project file, export
crates/cli       bpaint command-line tool
app/             the Bedrock Painter app: Tauri 2 (app/src-tauri) and a TypeScript front end (app/src)
```

The library writes:

- `level.dat`: 8-byte header, then little-endian NBT settings
- `db/`: LevelDB with Bedrock's raw-deflate compressor (id 4), holding per chunk
  `Version` (42), `FinalizedState` (2), `Data3D` (heights and biomes) and one
  `SubChunkPrefix` record per non-empty 16 x 16 x 16 subchunk (format 9)

## Tests

`cargo test --workspace` runs unit tests plus a check that reads our output with
[bedrock-world](https://crates.io/crates/bedrock-world), an independent Bedrock reader with
its own LevelDB code. It confirms blocks, heights and level.dat come back as written, both
for a hand-built world and for an imported island with water.

## Credits

The Bedrock format details follow the Minecraft Wiki's "Bedrock Edition level format" page and
[Arnis](https://github.com/louis-e/arnis) (Apache-2.0), whose Bedrock writer works in game.
The LevelDB compressor setup follows Arnis's approach.

## Roadmap

See `ROADMAP.md`.
