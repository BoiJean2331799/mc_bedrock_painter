//! Writes a world with this crate and reads it back with bedrock-world, a separate Bedrock
//! reader with its own LevelDB code. If both agree, the files follow the format, not just
//! our own idea of it.

use bedrock::{World, blocks};
use bedrock_world::{BedrockWorld, BlockPos, ChunkPos, Dimension, OpenOptions};

#[test]
fn bedrock_world_reads_our_blocks_and_heights() {
    let mut w = World::new("Independent check");
    let bedrock = w.id(&blocks::bedrock());
    let stone = w.id(&blocks::stone());
    let dirt = w.id(&blocks::dirt());
    let grass = w.id(&blocks::grass_block());
    let water = w.id(&blocks::water());
    for x in -20i32..20 {
        for z in -20i32..20 {
            let top = 64 + (x + z).rem_euclid(5);
            w.set(x, -64, z, bedrock);
            w.fill_column(x, z, -63, top - 4, stone);
            w.fill_column(x, z, top - 3, top - 1, dirt);
            w.set(x, top, z, grass);
        }
    }
    w.set(3, 80, 3, water);
    // A waterlogged slab: its subchunk gets a second layer, which must still read.
    let slab = w.id(&bedrock::Block::new("stone_block_slab"));
    w.set(5, 81, 5, slab);
    w.set_water(5, 81, 5, water);

    let dir = std::env::temp_dir().join(format!("bpaint-indep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    w.save_folder(&dir).unwrap();

    let world = BedrockWorld::open_blocking(&dir, OpenOptions::default()).expect("open world");
    let name_at = |x, y, z| {
        world
            .get_block_state_at_blocking(Dimension::Overworld, BlockPos { x, y, z })
            .expect("read block")
            .map(|b| b.name)
    };
    assert_eq!(name_at(0, -64, 0).as_deref(), Some("minecraft:bedrock"));
    assert_eq!(name_at(-20, 0, 19).as_deref(), Some("minecraft:stone"));
    // (-7 + -9) mod 5 = 4, so the top is 68 and dirt runs from 65 to 67.
    assert_eq!(name_at(-7, 67, -9).as_deref(), Some("minecraft:dirt"));
    // (x + z) mod 5 = (1 + 1) mod 5 = 2, so the grass sits at 66.
    assert_eq!(name_at(1, 66, 1).as_deref(), Some("minecraft:grass_block"));
    assert_eq!(name_at(3, 80, 3).as_deref(), Some("minecraft:water"));
    assert_eq!(
        name_at(5, 81, 5).as_deref(),
        Some("minecraft:stone_block_slab")
    );
    assert_eq!(name_at(1, 67, 1).as_deref(), Some("minecraft:air"));

    // Heights: top block + 1, read through bedrock-world's own Data3D parser.
    let pos = ChunkPos {
        x: 0,
        z: 0,
        dimension: Dimension::Overworld,
    };
    assert_eq!(world.get_height_at_blocking(pos, 1, 1).unwrap(), Some(67));
    // Chunk -2,-2 covers x and z from -32 to -17; column (-20, -20) is local (12, 12).
    let pos = ChunkPos {
        x: -2,
        z: -2,
        dimension: Dimension::Overworld,
    };
    let top = 64 + (-40i32).rem_euclid(5);
    assert_eq!(
        world.get_height_at_blocking(pos, 12, 12).unwrap(),
        Some((top + 1) as i16)
    );

    let level = world.read_level_dat_blocking().expect("level.dat");
    let text = format!("{level:?}");
    assert!(text.contains("Independent check"), "level.dat name missing");

    drop(world);
    std::fs::remove_dir_all(&dir).unwrap();
}
