# Roadmap

Steps marked (you) need a real server or console. Tasks 1 to 23 are the first usable version.

## Phase 0: Set up
1. [x] Rust workspace with a library and a command-line tool
2. [ ] Pin one Bedrock version and load block names and states from a data file
3. [x] Unit tests and a build check on every change (GitHub Actions)

## Phase 1: Hello Bedrock (command line)
4. [x] LevelDB writer with Bedrock's raw-deflate compression
5. [x] Subchunk encoder (format 9) with round-trip tests and an independent reader check
6. [x] Chunk records: Version, Data3D, FinalizedState
7. [x] level.dat writer
8. [x] `.mcworld` export
9. [x] `bpaint hello`: test world with one hill
10. [x] (you) Load it on the Bedrock server and walk on it from the PS5

## Phase 2: Heightmap import
11. [x] Read 8 and 16-bit PNG heightmaps, show the value range, scale with smoothing
12. [x] Sea level water and surface rules
13. [x] Parallel export; test a 1024 x 1024 island
14. [x] (you) Load the island on the server

## Phase 3: Project data
15. [x] Tile store on disk (128 x 128 tiles), fixed-point height, layer masks
16. [x] Undo and redo
17. [x] Versioned project file

## Phase 4: The app window
18. [x] Tauri 2 app, Vite + TypeScript front end
19. [x] 2D map canvas with pan and zoom
20. [x] Brushes: raise, lower, smooth, flatten, noise
21. [x] Export dialog

## Phase 5: 3D preview
22. [x] three.js height mesh that updates while painting
23. [x] Block view near the camera (flat colours; textures from your own resource pack are for later)

## Phase 6: Layers
24. [x] Terrain type palette
25. [x] Biome painting
26. [x] Trees and plants

## Phase 7: Erosion
27. [x] Hydraulic erosion with live preview
28. [x] Thermal erosion

## Phase 8: Structures
29. [x] `.mcstructure` reader
30. [x] Placement with ground snapping and flattening

## Phase 9: Your add-on
31. [x] Custom blocks from a behavior pack
32. [x] Attach behavior and resource packs to the world
33. [ ] (you) Test the RPG world with the spell add-on

## Phase 10: Big maps and polish
34. [x] Re-export only changed chunks
35. [x] Cave and overhang volume layers
36. [x] Signed installers for Windows and Mac: kept unsigned for now (your choice, Dec 18, 2026). CI builds stay unsigned; the Mac asks once to allow the app, Windows shows "More info, Run anyway".
37. [x] Export big maps piece by piece: the world is built and written in strips, so a 16384 x 16384 map exports with little memory. The app shows a percentage while it exports. (Asked Dec 18, 2026)

## Backlog: ideas for later
Ideas suggested while building, worked on after the phases above.

- **Done Dec 18, 2026.** Heightmap generator: New > Generate (size, seed, shape, roughness, sea, live preview) and
  Export heightmap PNG from any project. (Suggested Dec 17, 2026) **Done:** five kinds of land
  (island, islands, continent, mountains, hills), pattern number, roughness, size, heights
  and sea level, with a live picture; Save as: Heightmap picture in Export world;
  `bpaint landscape`, `project new --generate` and `project heightmap`. Dec 18: islands now
  fade into sea before the map's edge, and mountains reach much higher (Highest y 256 by
  default, a Mountains setting, sharper ridges with wider valleys).
- Structure editor and converter: the structure editor already built (open, edit and save
  .mcstructure and Java .nbt) as a second window of the app. Same Vite, TypeScript and three.js
  stack, so it can come in nearly as is; saving moves to the app's save dialog, three.js goes to
  one version, and the pack folder picker needs a check on Mac. Placing a structure on the map
  and exporting it into the world came in phase 8. (Suggested Dec 17, 2026) **Done Dec 18,
  2026:** Editor… in the Structures panel opens it in a second window (`app/structure`), with
  the app's save dialog and a Use on the map button that adds the structure to the project.
  Still to check on a Mac: the Choose pack folder button.
- Brush shapes, like WorldPainter's: a brush picker for every tool. Round or square, a choice of
  edge fade (hard, smooth, spike), and custom brushes from a greyscale picture (mountain range,
  crater, rocks) that can be turned and resized, plus a few built-in ones. Today every tool uses
  one round brush (`brush::falloff`); a picture brush becomes another source for the weight
  per block. (Suggested Dec 17, 2026) **Done Dec 17, 2026:** `project::shape`, the Brush shape
  picker with 8 built-in pictures, Add PNG, edge fades and turning.
- Brush maker: make picture brushes inside the app instead of drawing a PNG elsewhere. A small
  square canvas to paint white and black with a soft or hard pen, plus quick starts: a shape
  (circle, star, ridge, ring), noise with size and roughness, or a piece of the current map's
  terrain picked up as a brush. Live preview, then save to the brush picker (the app data
  `brushes` folder) or as a PNG to share. (Suggested Dec 17, 2026) **Done Dec 18, 2026:**
  **Make…** under Brush shape: pen, quick starts (circle, star, ridge, ring, crater, noise,
  land from the map), Invert, Blur, Fade edge, step back, Add to brushes and Save as PNG.
- Natural caves, like WorldPainter's Caves, Caverns and Chasms layers: winding tunnels, big open
  caverns and deep cracks carved under the ground when the world is exported, made from 3D
  noise with a seed, so the same project always gives the same caves. Paint them as a layer
  (how many caves, how deep: between which heights, staying a few blocks under the surface or
  breaking through it) or turn them on for the whole map. Options: water or lava in the low
  parts, and keeping them away from the sea so it doesn't drain in. The 3D view shows them where
  it shows blocks. Bedrock only makes its own caves in chunks it generates, so a painted world
  has none today. Fits with task 35 (cave and overhang volume layers), which sculpts caves by
  hand. (Suggested Dec 17, 2026) **Done with task 35:** Caves, Caverns, Chasms and Overhangs
  layers, cave settings, lava, under-the-whole-map amounts. **Done Dec 18, 2026:** water in caves
  (Cave settings: water at or below a height, above the lava and lower than the ground around
  it) and caves cut out of the 3D view's blocks, with their water and lava. Reworked the same
  day after trying them: wider tunnels that climb and dip, bigger caverns with pillars, and
  underground lakes like the game's (some caves end in a lake in a stone basin, lava deep down,
  mostly water higher up) in place of water filling everything under a height.
- **Done Dec 18, 2026.** Density control and scattered objects: a Density setting for the Trees tool (and any layer
  painted the same way), so a stroke paints up to the amount you pick (sparse woods, thick
  forest) instead of always building up to full, and a higher top end for jungles. Plus a
  Scatter tool that sprinkles small objects with the same density brush: stones and boulders
  of a few sizes, moss or cobblestone patches, fallen logs, bushes, and later any custom
  structure from phase 8 (random turn, set on the ground the same way). (Suggested Dec 17, 2026)
  **Done:** Density slider for Trees, Scatter and Caves; jungles go twice as thick; Scatter tool
  (key S) with stones, boulders, fallen logs, bushes, moss patches and rocky patches. Custom
  structures in Scatter, and showing scattered objects in the 3D view, are still to do.
- Custom add-on blocks: use blocks from the user's own add-ons, not only vanilla ones. Keep them
  when a structure that holds them is imported and placed, and offer them in the Ground tool
  and later the Scatter tool, with their own colours on the map and in the 3D view. The block
  list and states come from the block dump run in the game, which also covers the newest
  vanilla blocks. (Suggested Dec 18, 2026)
- **Done Dec 18, 2026.** Export as .zip: a third choice in Export world beside .mcworld and a folder. The same world
  as a .zip, which browsers and file sharing keep as is, with an option to put it in a named
  folder inside the zip, ready to unzip into a server's `worlds` folder. Renaming the .zip to
  .mcworld still opens it in the game. (Suggested Dec 18, 2026)
- **Done Dec 18, 2026.** What lies beyond the map: a choice in Export world for the land the game makes past the
  edge of the painted map. Endless ocean is the example: the game's flat world setting with
  its layers set to bedrock, stone, sand and water up to sea level, so the map stands as an
  island in water that never ends. Other choices: empty void, a flat plain, or the game's
  normal terrain as now. Bedrock keeps this in level.dat (the flat generator and its layer
  list), so it only changes chunks the game makes later. (Suggested Dec 18, 2026)
- **Done Dec 18, 2026.** Ores and underground resources, like WorldPainter's Resources layer: today everything under
  the surface is plain stone. Fill it the way the game does: coal, copper, iron, gold,
  redstone, lapis and diamond at the heights where the game puts them, emerald under
  mountains, pockets of dirt, gravel, granite, diorite, andesite and tuff, and deepslate (with
  deepslate ores) below y 0. On for the whole map by default, with a Resources setting for how
  much of each, and a paintable layer to add more or less in one place (a rich mountain, an
  empty plain). Other underground extras that fit with the caves already done: amethyst
  geodes, underground water and lava pockets, and decorated caves (dripstone, lush caves with
  moss and glow berries). Ores are placed when the world is exported, from a seed, so the
  same project always gives the same ores. (Suggested Dec 18, 2026) **Done:** coal, copper,
  iron, gold, redstone, lapis, diamond and emerald (only in mountains) at the game's heights
  and amounts, pockets of dirt, gravel, granite, diorite, andesite and tuff, deepslate below
  y 0 (fading in up to y 8) with deepslate ores, and amethyst geodes. Resource settings…
  sets each one from 0 to 400% of the game's amount, deepslate on or off and a pattern
  number; the Resources tool (key O) paints a place richer or poorer, up to four times or
  none. Ores never go into caves, lakes or the soil on top. Still to do: decorated caves
  (dripstone, lush caves) and small water and lava pockets in the stone.
- **Done Dec 18, 2026.** Open a world: the Open button also takes a Minecraft Bedrock world
  (a `.mcworld`, a `.zip` with the world in it, or a world folder's `level.dat`) and turns it
  into a new project with the world's land shape, ground types, biomes and sea level, ready
  to paint and export again. Trees, buildings, caves and the underground are left out, and
  only the overworld is read. (Asked Dec 18, 2026, when opening a .mcworld didn't work)
- **Done Dec 18, 2026.** Mountains on big generated maps: on a 4096 map the mountains came out as
  thin 500-block ridges with low land between them, so the land looked flat. Ranges now grow
  with the map (up to about 1000 blocks), stand on raised ground, and get spurs and gullies so
  their sides stay steep. New > Generate has two new sliders: **Mountain size** (small to
  huge) and **Mountain shape** (round, sharp ridges, jagged). (Suggested Dec 18, 2026)
- **Done Dec 18, 2026.** Steeper mountains: they still came out as long gentle slopes
  (about 15 degrees on a 4096 map). Each mountain now keeps its size (about 230 blocks) on
  any map with straight, steep sides up to a sharp crest, and craggy or jagged shapes add
  cliffs with ledges between them. Mountain sides are now about 45 degrees on 1024 and 4096
  maps. (Asked Dec 18, 2026, with a screenshot)
- **Done Dec 18, 2026.** Custom trees and scatter objects with variants: in Trees and Scatter, add your own trees or
  objects from .mcstructure files, set how dense they get, and import several variants of
  one kind (several oaks, several stones) that are mixed while painting, with a slider per
  variant for how often it is picked. (Suggested Dec 18, 2026) Built as **Your own…** and
  **Edit…**: a set of .mcstructure variants with a pick chance each, an amount, random turns
  and sink; saved in the project (file version 4).
- **Done Dec 18, 2026.** Easier-to-see brush highlight for Trees, Scatter, Caves and Resources: the painted areas
  are hard to tell apart on the map. (Suggested Dec 18, 2026) While one of these tools is
  picked, the rest of the map turns mostly grey and its paint shows in a strong colour
  (trees green, scatter orange, caves purple, resources gold or purple) with a light edge.
- **Done Dec 18, 2026.** Paint presets: one brush that paints a mix at once, such as a ground type, a biome, trees
  and scatter, saved as a preset to pick again. (Suggested Dec 18, 2026) Built as the
  **Presets** tool (key P): a ground type, a biome and any density paint (trees, plants,
  scatter, your own kinds, caves, resources) each with its own density; saved in the project
  (file version 5).
- **Done Dec 19, 2026.** Map generator controls (asked Dec 18, 2026; John picked all of these): land share; how
  many big, medium and small islands; islands in a chain or spread out; smooth or ragged
  coast; beach width; lakes (how many, how big, mountain lakes); rivers from the hills to the
  sea; sea floor (shallow lagoons or a quick drop); how much flat land; plateaus and mesas;
  where mountains go (middle, coast, scattered, one spine); valley depth; land presets
  (archipelago, atoll, fjords, alpine lakes, volcanic island, river plains, badlands); and
  auto paint on create (beaches, forests, cliffs, snow). Built in New > Generate: a Start from list with the 7
  places, atoll and volcano kinds, four folding groups of sliders, and painting as the map is
  made (sand, forests, bare stone, snow, and dry badlands). Lakes above the sea keep their own
  water level (a "Lake water" layer) in the world, on the map, in the preview and in the 3D
  view. Dec 19 after John's screenshot: lake shores follow the land with bays and points (no
  round cut with sheer walls), rivers no longer cut a channel through a lake bed, and rivers
  through high land run in a valley instead of a slot.
- **Done Dec 18, 2026.** Recheck resource amounts against Bedrock's own: at 100% ores, diorite, granite and
  andesite pockets and amethyst geodes still feel more common than in a vanilla world.
  (Suggested Dec 18, 2026) Checked against the Minecraft Wiki's ore tables: the veins per
  chunk, sizes and heights already matched, as did stone pockets and geodes (one in 24
  chunks). What was missing is the game's rule that some ores next to air are left out
  (most diamonds, lapis, gold and low coal), so cave walls showed far more ore than in
  vanilla. Added that, the missing diamond rows, Bedrock's iron vein size and its extra
  mountain coal.
