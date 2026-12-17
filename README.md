# mc_bedrock_painter

A terrain painter for **Minecraft Bedrock Edition**, like WorldPainter but writing Bedrock
worlds directly. Bedrock add-ons can't change the shape of terrain, so the way to get a
hand-shaped world on Bedrock is to build the world file itself.

**Status:** phase 1 of the plan, a Rust library that writes Bedrock worlds and a small
command-line tool. The painting app comes later.

## Try it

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

## Load it on a Bedrock Dedicated Server

1. Stop the server.
2. Rename `hello.mcworld` to `hello.zip` and extract it into a new folder inside the server's
   `worlds` folder, for example `worlds/Bedrock Painter test/`. The folder must directly hold
   `level.dat`, `levelname.txt` and `db`.
3. In `server.properties`, set `level-name=Bedrock Painter test`.
4. Start the server and join.

On a Windows PC with Minecraft installed, double-clicking a `.mcworld` imports it into the game.

## Layout

```
crates/bedrock   library: NBT, subchunks, LevelDB, level.dat, World
crates/cli       bpaint command-line tool
```

The library writes:

- `level.dat`: 8-byte header, then little-endian NBT settings
- `db/`: LevelDB with Bedrock's raw-deflate compressor (id 4), holding per chunk
  `Version` (42), `FinalizedState` (2), `Data3D` (heights and biomes) and one
  `SubChunkPrefix` record per non-empty 16 x 16 x 16 subchunk (format 9)

## Tests

`cargo test` runs unit tests plus a check that reads our output with
[bedrock-world](https://crates.io/crates/bedrock-world), an independent Bedrock reader with
its own LevelDB code. It confirms blocks, heights and level.dat come back as written.

## Credits

The Bedrock format details follow the Minecraft Wiki's "Bedrock Edition level format" page and
[Arnis](https://github.com/louis-e/arnis) (Apache-2.0), whose Bedrock writer works in game.
The LevelDB compressor setup follows Arnis's approach.

## Roadmap

See `ROADMAP.md`.
