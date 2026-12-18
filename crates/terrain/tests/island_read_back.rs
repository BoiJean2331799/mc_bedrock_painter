//! Builds a small island from a made-up heightmap, saves it, and reads it back with
//! bedrock-world, a separate Bedrock reader. Uniform subchunks (solid stone) and water
//! must both come back as written.

use bedrock_world::{BedrockWorld, BlockPos, ChunkPos, Dimension, OpenOptions};
use terrain::{Settings, generate, island::island};

#[test]
fn an_island_reads_back_with_an_independent_reader() {
    let map = island(128, 3);
    let (world, report) = generate(&map, &Settings::default()).unwrap();
    assert!(report.water > 0 && report.grass > 0, "{report:?}");

    let dir = std::env::temp_dir().join(format!("terrain-island-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    world.save_folder(&dir).unwrap();
    let reader = BedrockWorld::open_blocking(&dir, OpenOptions::default()).expect("open world");
    let name_at = |x, y, z| {
        reader
            .get_block_state_at_blocking(Dimension::Overworld, BlockPos { x, y, z })
            .expect("read block")
            .map(|b| b.name)
    };

    // The corner of the map (-64, -64) is open sea: water up to 62, air above it.
    assert_eq!(name_at(-64, 62, -64).as_deref(), Some("minecraft:water"));
    assert_eq!(name_at(-64, 63, -64).as_deref(), Some("minecraft:air"));
    assert_eq!(name_at(-64, -64, -64).as_deref(), Some("minecraft:bedrock"));
    // Below y 0 the stone is deepslate, as in the game (ores can sit anywhere, so look at a few).
    let deep: Vec<_> = (-60..-1).map(|y| name_at(-64, y, -64)).collect();
    assert!(
        deep.iter()
            .any(|n| n.as_deref() == Some("minecraft:deepslate")),
        "{deep:?}"
    );
    assert!(
        !deep.iter().any(|n| n.as_deref() == Some("minecraft:stone")),
        "{deep:?}"
    );

    // Every column agrees with the in-memory world, through bedrock-world's own Data3D parser.
    for (x, z) in [(-64, -64), (0, 0), (10, -30), (63, 63), (-5, 40)] {
        let top = world.top_y(x, z).unwrap();
        let pos = ChunkPos {
            x: x >> 4,
            z: z >> 4,
            dimension: Dimension::Overworld,
        };
        let height = reader
            .get_height_at_blocking(pos, (x & 15) as u8, (z & 15) as u8)
            .unwrap();
        assert_eq!(height, Some((top + 1) as i16), "column {x} {z}");
        let top_name = name_at(x, top, z).unwrap();
        let expected = world.block(world.get(x, top, z)).name.clone();
        assert_eq!(top_name, expected, "column {x} {z}");
    }

    // The spawn is on land, with air above it.
    let (sx, sy, sz) = report.spawn;
    assert_eq!(name_at(sx, sy, sz).as_deref(), Some("minecraft:air"));
    let ground = name_at(sx, sy - 1, sz).unwrap();
    assert!(
        ["minecraft:grass_block", "minecraft:sand", "minecraft:snow"].contains(&ground.as_str()),
        "{ground}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
