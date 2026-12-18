//! Rough colours for any block, by its name and states, for the map's top view of a
//! structure and the 3D view. Not exact textures: enough to tell a roof from a wall.

use bedrock::Block;
use bedrock::nbt::Tag;

/// The sixteen dye colours, by the names block states use.
const DYES: [(&str, [u8; 3]); 16] = [
    ("white", [233, 236, 236]),
    ("orange", [240, 118, 19]),
    ("magenta", [189, 68, 179]),
    ("light_blue", [58, 175, 217]),
    ("yellow", [248, 198, 39]),
    ("lime", [112, 185, 25]),
    ("pink", [237, 141, 172]),
    ("gray", [62, 68, 71]),
    ("silver", [142, 142, 134]),
    ("light_gray", [142, 142, 134]),
    ("cyan", [21, 137, 145]),
    ("purple", [121, 42, 172]),
    ("blue", [53, 57, 157]),
    ("brown", [114, 71, 40]),
    ("green", [84, 109, 27]),
    ("red", [161, 39, 34]),
];

/// Wood colours (planks), by the wood names in block names and states.
const WOODS: [(&str, [u8; 3]); 11] = [
    ("dark_oak", [66, 43, 20]),
    ("oak", [162, 130, 78]),
    ("spruce", [114, 84, 48]),
    ("birch", [196, 179, 123]),
    ("jungle", [160, 115, 80]),
    ("acacia", [168, 90, 50]),
    ("mangrove", [117, 54, 48]),
    ("cherry", [226, 178, 172]),
    ("bamboo", [194, 173, 80]),
    ("crimson", [101, 48, 70]),
    ("warped", [43, 104, 99]),
];

/// Colours by a word in the block's name, the first match winning.
const NAMED: [(&str, [u8; 3]); 52] = [
    ("water", [63, 118, 228]),
    ("lava", [207, 92, 20]),
    ("glass", [190, 220, 235]),
    ("leaves", [60, 120, 40]),
    ("grass", [96, 150, 58]),
    ("vine", [70, 120, 40]),
    ("moss", [89, 109, 45]),
    ("dirt", [134, 96, 67]),
    ("mud", [60, 57, 60]),
    ("podzol", [91, 63, 24]),
    ("mycelium", [111, 99, 105]),
    ("farmland", [110, 76, 50]),
    ("snow", [245, 250, 250]),
    ("ice", [145, 183, 253]),
    ("red_sand", [190, 102, 33]),
    ("sandstone", [216, 203, 155]),
    ("sand", [219, 207, 163]),
    ("gravel", [131, 127, 126]),
    ("clay", [160, 166, 179]),
    ("deepslate", [80, 80, 82]),
    ("blackstone", [42, 35, 40]),
    ("basalt", [80, 81, 86]),
    ("andesite", [136, 136, 137]),
    ("diorite", [188, 188, 188]),
    ("granite", [149, 103, 85]),
    ("tuff", [108, 109, 102]),
    ("calcite", [223, 224, 220]),
    ("mossy", [100, 118, 90]),
    ("cobble", [122, 122, 122]),
    ("brick", [150, 97, 83]),
    ("quartz", [235, 229, 222]),
    ("prismarine", [99, 171, 158]),
    ("purpur", [169, 125, 169]),
    ("end_stone", [219, 222, 158]),
    ("obsidian", [20, 18, 30]),
    ("netherrack", [97, 38, 38]),
    ("nether", [44, 21, 26]),
    ("amethyst", [133, 97, 191]),
    ("copper", [192, 107, 79]),
    ("gold", [246, 208, 61]),
    ("iron", [220, 220, 220]),
    ("diamond", [98, 237, 228]),
    ("emerald", [42, 203, 87]),
    ("lapis", [30, 67, 140]),
    ("redstone", [175, 24, 5]),
    ("coal", [16, 15, 15]),
    ("bookshelf", [117, 94, 59]),
    ("hay", [166, 136, 38]),
    ("pumpkin", [198, 118, 24]),
    ("melon", [111, 145, 30]),
    ("torch", [255, 200, 80]),
    ("lantern", [200, 150, 70]),
];

fn state<'a>(block: &'a Block, key: &str) -> Option<&'a str> {
    block.states.iter().find_map(|(k, v)| match v {
        Tag::String(s) if k == key => Some(s.as_str()),
        _ => None,
    })
}

/// A block's colour and whether light shows through it (glass, leaves, water).
pub fn block_colour(block: &Block) -> ([u8; 3], bool) {
    let name = block.name.strip_prefix("minecraft:").unwrap_or(&block.name);
    let see_through = name.contains("glass")
        || name.contains("leaves")
        || name == "water"
        || name.contains("pane")
        || name.contains("torch")
        || name.contains("fence")
        || name.contains("door")
        || name.contains("flower");
    // Dyed blocks: in the name (red_wool) or a colour state (older names).
    let dyed = [
        "wool",
        "concrete",
        "terracotta",
        "carpet",
        "stained",
        "candle",
        "bed",
        "banner",
        "shulker",
    ];
    if dyed.iter().any(|d| name.contains(d)) {
        let dye = state(block, "color")
            .or_else(|| DYES.iter().map(|d| d.0).find(|d| name.starts_with(d)));
        if let Some(c) = dye.and_then(|d| DYES.iter().find(|x| x.0 == d)) {
            let mut rgb = c.1;
            if name.contains("terracotta") {
                rgb = rgb.map(|v| (u16::from(v) * 3 / 4 + 30) as u8);
            }
            return (rgb, see_through);
        }
        if name.contains("terracotta") {
            return ([152, 94, 67], false);
        }
        if name == "bed" {
            return (DYES[15].1, false);
        }
    }
    for key in ["wood_type", "old_log_type", "new_log_type"] {
        if let Some(w) = state(block, key)
            && let Some(c) = WOODS.iter().find(|x| x.0 == w)
        {
            return (log_or_planks(name, c.1), see_through);
        }
    }
    if let Some(c) = NAMED.iter().find(|x| name.contains(x.0)) {
        return (c.1, see_through);
    }
    if let Some(c) = WOODS.iter().find(|x| name.contains(x.0)) {
        return (log_or_planks(name, c.1), see_through);
    }
    if name.contains("wood")
        || name.contains("log")
        || name.contains("planks")
        || name.contains("chest")
    {
        return (log_or_planks(name, WOODS[1].1), see_through);
    }
    if name.contains("stone")
        || name.contains("slab")
        || name.contains("stairs")
        || name.contains("wall")
    {
        return ([125, 125, 125], see_through);
    }
    ([150, 140, 125], see_through)
}

/// Logs and wood show their darker bark.
fn log_or_planks(name: &str, planks: [u8; 3]) -> [u8; 3] {
    if (name.contains("log") || name.ends_with("wood") || name.contains("stem"))
        && !name.contains("stripped")
    {
        planks.map(|v| (u16::from(v) * 3 / 5) as u8)
    } else {
        planks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_follow_names_and_states() {
        let planks = Block::new("planks").with("wood_type", Tag::string("birch"));
        assert_eq!(block_colour(&planks).0, [196, 179, 123]);
        let red = Block::new("red_wool");
        assert_eq!(block_colour(&red).0, [161, 39, 34]);
        let old = Block::new("wool").with("color", Tag::string("blue"));
        assert_eq!(block_colour(&old).0, [53, 57, 157]);
        assert!(block_colour(&Block::new("glass")).1);
        assert!(!block_colour(&Block::new("stone")).1);
        let log = Block::new("log").with("old_log_type", Tag::string("oak"));
        assert!(block_colour(&log).0[0] < 162);
        assert_eq!(block_colour(&Block::new("dark_oak_stairs")).0, [66, 43, 20]);
    }
}
