//! `level.dat`: the world's settings. An 8-byte header (storage version, then the length of
//! the rest, both little-endian u32) followed by one little-endian NBT compound.

use crate::nbt::{self, Compound, Tag};

/// The game version the world says it was saved with: 1.21.120, the first with chunk
/// format 42. Newer games open it and upgrade it.
pub const SAVED_WITH_VERSION: [i32; 5] = [1, 21, 120, 0, 0];
const SAVED_WITH_PROTOCOL: i32 = 859;
const STORAGE_VERSION: i32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameMode {
    Survival,
    #[default]
    Creative,
    Adventure,
}

impl GameMode {
    fn id(self) -> i32 {
        match self {
            GameMode::Survival => 0,
            GameMode::Creative => 1,
            GameMode::Adventure => 2,
        }
    }
}

/// What the game makes in chunks the world does not hold, past the edge of the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Beyond {
    /// Nothing: empty space.
    #[default]
    Void,
    /// Ocean that never ends: water up to the sea level over a sand floor 18 blocks down.
    Ocean,
    /// Flat grass one block above the sea level.
    Plain,
    /// The game's own terrain, from the world's seed.
    Normal,
}

impl Beyond {
    pub const ALL: [Beyond; 4] = [Beyond::Void, Beyond::Ocean, Beyond::Plain, Beyond::Normal];

    /// The word used for this choice in project files and on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Beyond::Void => "void",
            Beyond::Ocean => "ocean",
            Beyond::Plain => "plain",
            Beyond::Normal => "normal",
        }
    }

    pub fn from_name(name: &str) -> Option<Beyond> {
        Beyond::ALL.into_iter().find(|b| b.name() == name)
    }
}

/// Water depth of the endless ocean.
const OCEAN_DEPTH: i32 = 18;
/// The lowest y of a flat world's first layer (worlds since 1.18).
const FLAT_BOTTOM: i32 = -64;

/// The settings this tool chooses; everything else gets a sensible default.
#[derive(Debug, Clone)]
pub struct LevelSettings {
    pub name: String,
    pub spawn: (i32, i32, i32),
    pub game_mode: GameMode,
    pub seed: i64,
    /// Seconds since 1970, written as LastPlayed.
    pub last_played: i64,
    pub beyond: Beyond,
    /// Where the endless ocean's water stops, and the plain's grass sits one block above.
    pub sea_level: i32,
}

/// The flat world layers, bottom up, as (block, top y) pairs: each layer runs from just
/// above the one below it up to its top. Layers that would be empty are left out.
fn flat_layers(beyond: Beyond, sea_level: i32) -> Vec<(&'static str, i32)> {
    let sea = sea_level.clamp(FLAT_BOTTOM + 8, 318);
    match beyond {
        Beyond::Ocean => vec![
            ("minecraft:bedrock", FLAT_BOTTOM),
            ("minecraft:stone", sea - OCEAN_DEPTH - 3),
            ("minecraft:sand", sea - OCEAN_DEPTH),
            ("minecraft:water", sea),
        ],
        Beyond::Plain => vec![
            ("minecraft:bedrock", FLAT_BOTTOM),
            ("minecraft:stone", sea - 3),
            ("minecraft:dirt", sea),
            ("minecraft:grass_block", sea + 1),
        ],
        Beyond::Void | Beyond::Normal => Vec::new(),
    }
}

/// The FlatWorldLayers text the game reads for a flat world.
fn flat_world_json(beyond: Beyond, sea_level: i32) -> String {
    let mut below = FLAT_BOTTOM - 1;
    let mut layers = Vec::new();
    for (block, top) in flat_layers(beyond, sea_level) {
        let top = top.max(below);
        let count = top - below;
        if count > 0 {
            layers.push(format!(r#"{{"block_name":"{block}","count":{count}}}"#));
        }
        below = top;
    }
    let (biome, preset) = match beyond {
        Beyond::Ocean => (0, ""),
        Beyond::Plain => (1, ""),
        _ => (1, r#""preset_id":"TheVoid","#),
    };
    format!(
        r#"{{"biome_id":{biome},"block_layers":[{}],"encoding_version":6,{preset}"structure_options":null,"world_version":"version.post_1_18"}}"#,
        layers.join(",")
    )
}

/// Builds the level.dat compound.
pub fn compound(s: &LevelSettings) -> Compound {
    let b = Tag::bool;
    let i = Tag::Int;
    let version_list = Tag::List(SAVED_WITH_VERSION.iter().map(|v| Tag::Int(*v)).collect());
    let mut c: Compound = vec![
        // Versions: the game checks these to decide whether it can open the world.
        ("StorageVersion".into(), i(STORAGE_VERSION)),
        ("NetworkVersion".into(), i(SAVED_WITH_PROTOCOL)),
        ("WorldVersion".into(), i(1)),
        ("InventoryVersion".into(), Tag::string("1.21.120")),
        ("lastOpenedWithVersion".into(), version_list.clone()),
        ("MinimumCompatibleClientVersion".into(), version_list),
        // Identity
        ("LevelName".into(), Tag::string(s.name.clone())),
        ("RandomSeed".into(), Tag::Long(s.seed)),
        // Spawn
        ("SpawnX".into(), i(s.spawn.0)),
        ("SpawnY".into(), i(s.spawn.1)),
        ("SpawnZ".into(), i(s.spawn.2)),
        // Game
        ("GameType".into(), i(s.game_mode.id())),
        ("Difficulty".into(), i(1)),
        ("ForceGameType".into(), b(false)),
        ("LastPlayed".into(), Tag::Long(s.last_played)),
        ("Time".into(), Tag::Long(6000)),
        ("currentTick".into(), Tag::Long(0)),
        ("commandsEnabled".into(), b(true)),
        ("cheatsEnabled".into(), b(true)),
        ("commandblocksenabled".into(), b(true)),
        ("commandblockoutput".into(), b(true)),
        // Multiplayer
        ("MultiplayerGame".into(), b(true)),
        ("MultiplayerGameIntent".into(), b(true)),
        ("LANBroadcast".into(), b(true)),
        ("LANBroadcastIntent".into(), b(true)),
        ("XBLBroadcastIntent".into(), i(3)),
        ("PlatformBroadcastIntent".into(), i(3)),
        ("Platform".into(), i(2)),
    ];
    // Chunks we did not write: the game's own terrain (generator 1), or a flat world
    // (generator 2) whose layers make the void, the endless ocean or the plain.
    if s.beyond == Beyond::Normal {
        c.push(("Generator".into(), i(1)));
    } else {
        c.push(("Generator".into(), i(2)));
        c.push((
            "FlatWorldLayers".into(),
            Tag::string(flat_world_json(s.beyond, s.sea_level)),
        ));
    }
    c.push(("spawnMobs".into(), b(false)));
    // Game rules, all at their usual values.
    for (name, on) in [
        ("dodaylightcycle", true),
        ("doweathercycle", true),
        ("domobspawning", true),
        ("domobloot", true),
        ("dotiledrops", true),
        ("doentitydrops", true),
        ("dofiretick", true),
        ("mobgriefing", true),
        ("naturalregeneration", true),
        ("pvp", true),
        ("keepinventory", false),
        ("sendcommandfeedback", true),
        ("showcoordinates", true),
        ("showdeathmessages", true),
        ("tntexplodes", true),
        ("respawnblocksexplode", true),
        ("projectilescanbreakblocks", true),
        ("drowningdamage", true),
        ("falldamage", true),
        ("firedamage", true),
        ("freezedamage", true),
        ("doinsomnia", true),
        ("doimmediaterespawn", false),
        ("dolimitedcrafting", false),
        ("recipesunlock", true),
        ("showtags", true),
        ("showrecipemessages", true),
        ("showbordereffect", true),
        ("showdaysplayed", false),
        ("tntexplosiondropdecay", true),
    ] {
        c.push((name.into(), b(on)));
    }
    c.extend([
        ("rainLevel".into(), Tag::Float(0.0)),
        ("rainTime".into(), i(100_000)),
        ("lightningLevel".into(), Tag::Float(0.0)),
        ("lightningTime".into(), i(100_000)),
        ("NetherScale".into(), i(8)),
        ("spawnradius".into(), i(0)),
        ("randomtickspeed".into(), i(1)),
        ("functioncommandlimit".into(), i(10_000)),
        ("maxcommandchainlength".into(), i(65_535)),
        ("serverChunkTickRange".into(), i(4)),
        ("playerssleepingpercentage".into(), i(100)),
        ("permissionsLevel".into(), i(0)),
        ("playerPermissionsLevel".into(), i(1)),
        ("daylightCycle".into(), i(0)),
        ("worldStartCount".into(), Tag::Long(0xFFFF_FFFE)),
        ("bonusChestEnabled".into(), b(false)),
        ("bonusChestSpawned".into(), b(false)),
        ("hasBeenLoadedInCreative".into(), b(true)),
        ("hasLockedBehaviorPack".into(), b(false)),
        ("hasLockedResourcePack".into(), b(false)),
        ("immutableWorld".into(), b(false)),
        ("isFromLockedTemplate".into(), b(false)),
        ("isFromWorldTemplate".into(), b(false)),
        ("isSingleUseWorld".into(), b(false)),
        ("isWorldTemplateOptionLocked".into(), b(false)),
        ("texturePacksRequired".into(), b(false)),
        ("useMsaGamertagsOnly".into(), b(false)),
        ("CenterMapsToOrigin".into(), b(false)),
        ("ConfirmedPlatformLockedContent".into(), b(false)),
        ("educationFeaturesEnabled".into(), b(false)),
        ("startWithMapEnabled".into(), b(false)),
        ("requiresCopiedPackRemovalCheck".into(), b(false)),
        ("SpawnV1Villagers".into(), b(false)),
        ("IsHardcore".into(), b(false)),
        ("isCreatedInEditor".into(), b(false)),
        ("isExportedFromEditor".into(), b(false)),
        ("isRandomSeedAllowed".into(), b(false)),
        ("HasUncompleteWorldFileOnDisk".into(), b(false)),
        ("PlayerHasDied".into(), b(false)),
        (
            "experiments".into(),
            Tag::Compound(vec![
                ("experiments_ever_used".into(), b(false)),
                ("saved_with_toggled_experiments".into(), b(false)),
            ]),
        ),
        ("editorWorldType".into(), i(0)),
        ("eduOffer".into(), i(0)),
        ("BiomeOverride".into(), Tag::string("")),
        ("prid".into(), Tag::string("")),
    ]);
    c
}

/// The bytes of the whole level.dat file, header included.
pub fn to_file_bytes(s: &LevelSettings) -> Vec<u8> {
    let body = nbt::to_bytes(&compound(s));
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&(STORAGE_VERSION as u32).to_le_bytes());
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_body_agree() {
        let s = LevelSettings {
            name: "Test".into(),
            spawn: (0, 70, 0),
            game_mode: GameMode::Creative,
            seed: 1,
            last_played: 0,
            beyond: Beyond::Void,
            sea_level: 62,
        };
        let bytes = to_file_bytes(&s);
        assert_eq!(&bytes[..4], &10u32.to_le_bytes());
        let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(len, bytes.len() - 8);
        let (_, root, _) = nbt::read_root(&bytes[8..]).unwrap();
        let root = Tag::Compound(root);
        assert_eq!(root.get("LevelName"), Some(&Tag::string("Test")));
        assert_eq!(root.get("SpawnY"), Some(&Tag::Int(70)));
    }

    /// The y of the top of each layer, from the JSON's counts.
    fn tops(json: &str) -> Vec<(String, i32)> {
        let mut y = FLAT_BOTTOM - 1;
        let mut out = Vec::new();
        for part in json.split(r#"{"block_name":""#).skip(1) {
            let name = part.split('"').next().unwrap().to_string();
            let count: i32 = part
                .split(r#""count":"#)
                .nth(1)
                .unwrap()
                .split('}')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            y += count;
            out.push((name, y));
        }
        out
    }

    #[test]
    fn the_ocean_reaches_the_sea_level_and_the_plain_sits_one_above() {
        let ocean = tops(&flat_world_json(Beyond::Ocean, 62));
        assert_eq!(
            ocean,
            vec![
                ("minecraft:bedrock".into(), -64),
                ("minecraft:stone".into(), 41),
                ("minecraft:sand".into(), 44),
                ("minecraft:water".into(), 62),
            ]
        );
        let plain = tops(&flat_world_json(Beyond::Plain, 62));
        assert_eq!(plain.last(), Some(&("minecraft:grass_block".into(), 63)));
        assert_eq!(plain[2], ("minecraft:dirt".into(), 62));
        // A sea level near the bottom drops the layers with no room, never going negative.
        let low = tops(&flat_world_json(Beyond::Ocean, -60));
        assert_eq!(low.last(), Some(&("minecraft:water".into(), -56)));
        assert!(flat_world_json(Beyond::Void, 62).contains(r#""block_layers":[]"#));
    }

    #[test]
    fn normal_terrain_uses_the_default_generator_and_no_layers() {
        let mut s = LevelSettings {
            name: "T".into(),
            spawn: (0, 70, 0),
            game_mode: GameMode::Creative,
            seed: 5,
            last_played: 0,
            beyond: Beyond::Normal,
            sea_level: 62,
        };
        let get = |s: &LevelSettings, key: &str| {
            let bytes = to_file_bytes(s);
            let (_, root, _) = nbt::read_root(&bytes[8..]).unwrap();
            Tag::Compound(root).get(key).cloned()
        };
        assert_eq!(get(&s, "Generator"), Some(Tag::Int(1)));
        assert_eq!(get(&s, "FlatWorldLayers"), None);
        s.beyond = Beyond::Ocean;
        assert_eq!(get(&s, "Generator"), Some(Tag::Int(2)));
        assert!(
            matches!(get(&s, "FlatWorldLayers"), Some(Tag::String(j)) if j.contains("minecraft:water"))
        );
    }
}
