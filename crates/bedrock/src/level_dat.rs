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

/// The settings this tool chooses; everything else gets a sensible default.
#[derive(Debug, Clone)]
pub struct LevelSettings {
    pub name: String,
    pub spawn: (i32, i32, i32),
    pub game_mode: GameMode,
    pub seed: i64,
    /// Seconds since 1970, written as LastPlayed.
    pub last_played: i64,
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
        // Chunks we did not write stay empty: a flat world with the void preset.
        ("Generator".into(), i(2)),
        (
            "FlatWorldLayers".into(),
            Tag::string(
                r#"{"biome_id":1,"block_layers":[],"encoding_version":6,"preset_id":"TheVoid","structure_options":null,"world_version":"version.post_1_18"}"#,
            ),
        ),
        ("spawnMobs".into(), b(false)),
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
}
