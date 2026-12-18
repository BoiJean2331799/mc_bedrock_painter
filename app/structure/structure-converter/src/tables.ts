// Lookup tables the converter needs on top of the shared block mapping: items, colours, patterns,
// block entity ids. The block mapping itself lives in the shared core (structure-editor/core/blocks.ts).
import { DATA } from '../../structure-editor/core/data.ts';
export * from '../../structure-editor/core/blocks.ts';

// ---------- items ----------
const itemsData: Record<string, [string, number]> = DATA.items;
const itemReverse = new Map<string, string>();
for (const [j, [b, dmg]] of Object.entries(itemsData)) {
  const k = `${b}#${dmg}`;
  const prev = itemReverse.get(k);
  // prefer the Java item with the same name as the Bedrock one
  if (!prev || j === b) itemReverse.set(k, j);
}
export function javaItemToBedrock(id: string): { name: string; damage: number } | undefined {
  const m = itemsData[id];
  return m ? { name: m[0], damage: m[1] } : undefined;
}
export function bedrockItemToJava(name: string, damage: number): string | undefined {
  return itemReverse.get(`${name}#${damage}`) ?? itemReverse.get(`${name}#0`) ?? (itemsData[name] ? name : undefined);
}

// ---------- colours ----------
export const DYES = ['white', 'orange', 'magenta', 'light_blue', 'yellow', 'lime', 'pink', 'gray',
  'light_gray', 'cyan', 'purple', 'blue', 'brown', 'green', 'red', 'black'];
export const dyeIndex = (c: string) => DYES.indexOf(c);

/** Bedrock sign text colours (ARGB) for each dye. Undyed text is plain black, 0xFF000000. */
const BEDROCK_DYE_RGB = [0xF0F0F0, 0xF9801D, 0xC74EBD, 0x3AB3DA, 0xFED83D, 0x80C71F, 0xF38BAA, 0x474F52,
  0x9D9D97, 0x169C9C, 0x8932B8, 0x3C44AA, 0x835432, 0x5E7C16, 0xB02E26, 0x1D1D21];
export function signColorToBedrock(dye: string): number {
  if (!dye || dye === 'black') return 0xFF000000 | 0;
  const i = dyeIndex(dye);
  return i < 0 ? 0xFF000000 | 0 : (0xFF000000 | BEDROCK_DYE_RGB[i]) | 0;
}
export function signColorToJava(argb: number): string {
  const rgb = argb & 0xFFFFFF;
  if (rgb === 0) return 'black';
  let best = 'black', bestD = Infinity;
  BEDROCK_DYE_RGB.forEach((c, i) => {
    const d = ((c >> 16) - (rgb >> 16)) ** 2 + (((c >> 8) & 255) - ((rgb >> 8) & 255)) ** 2 + ((c & 255) - (rgb & 255)) ** 2;
    if (d < bestD) { bestD = d; best = DYES[i]; }
  });
  return best;
}

// ---------- banner patterns (Java id -> Bedrock code) ----------
export const BANNER_PATTERNS: Record<string, string> = {
  base: 'b', square_bottom_left: 'bl', square_bottom_right: 'br', square_top_left: 'tl', square_top_right: 'tr',
  stripe_bottom: 'bs', stripe_top: 'ts', stripe_left: 'ls', stripe_right: 'rs', stripe_center: 'cs',
  stripe_middle: 'ms', stripe_downright: 'drs', stripe_downleft: 'dls', small_stripes: 'ss', cross: 'cr',
  straight_cross: 'sc', triangle_bottom: 'bt', triangle_top: 'tt', triangles_bottom: 'bts', triangles_top: 'tts',
  diagonal_left: 'ld', diagonal_up_right: 'rd', diagonal_up_left: 'lud', diagonal_right: 'rud', circle: 'mc',
  rhombus: 'mr', half_vertical: 'vh', half_horizontal: 'hh', half_vertical_right: 'vhr',
  half_horizontal_bottom: 'hhb', border: 'bo', curly_border: 'cbo', gradient: 'gra', gradient_up: 'gru',
  bricks: 'bri', globe: 'glb', creeper: 'cre', skull: 'sku', flower: 'flo', mojang: 'moj', piglin: 'pig',
  flow: 'flw', guster: 'gus',
};
export const BANNER_PATTERNS_REV = Object.fromEntries(Object.entries(BANNER_PATTERNS).map(([k, v]) => [v, k]));

// ---------- block entity ids ----------
export const BE_IDS: Record<string, string> = {
  chest: 'Chest', trapped_chest: 'Chest', ender_chest: 'EnderChest', barrel: 'Barrel', furnace: 'Furnace',
  blast_furnace: 'BlastFurnace', smoker: 'Smoker', hopper: 'Hopper', dispenser: 'Dispenser', dropper: 'Dropper',
  shulker_box: 'ShulkerBox', brewing_stand: 'BrewingStand', sign: 'Sign', hanging_sign: 'HangingSign',
  banner: 'Banner', bed: 'Bed', skull: 'Skull', decorated_pot: 'DecoratedPot', lectern: 'Lectern',
  chiseled_bookshelf: 'ChiseledBookshelf', campfire: 'Campfire', jukebox: 'Jukebox', mob_spawner: 'MobSpawner',
  beacon: 'Beacon', enchanting_table: 'EnchantTable', bell: 'Bell', conduit: 'Conduit', comparator: 'Comparator',
  daylight_detector: 'DaylightDetector', command_block: 'CommandBlock', structure_block: 'StructureBlock',
  jigsaw: 'JigsawBlock', piston: 'PistonArm', beehive: 'Beehive', crafter: 'Crafter', trial_spawner: 'TrialSpawner',
  vault: 'Vault', brushable_block: 'BrushableBlock', sculk_sensor: 'SculkSensor',
  calibrated_sculk_sensor: 'CalibratedSculkSensor', sculk_catalyst: 'SculkCatalyst', sculk_shrieker: 'SculkShrieker',
  end_gateway: 'EndGateway', end_portal: 'EndPortal', creaking_heart: 'CreakingHeart', flower_pot: 'FlowerPot',
};
export const BE_IDS_REV: Record<string, string> = {};
for (const [j, b] of Object.entries(BE_IDS)) if (!BE_IDS_REV[b]) BE_IDS_REV[b] = j;
BE_IDS_REV.MobSpawner = 'mob_spawner';

// Bedrock enchantment numeric ids
export const ENCHANTS = ['protection', 'fire_protection', 'feather_falling', 'blast_protection',
  'projectile_protection', 'thorns', 'respiration', 'depth_strider', 'aqua_affinity', 'sharpness', 'smite',
  'bane_of_arthropods', 'knockback', 'fire_aspect', 'looting', 'efficiency', 'silk_touch', 'unbreaking',
  'fortune', 'power', 'punch', 'flame', 'infinity', 'luck_of_the_sea', 'lure', 'frost_walker', 'mending',
  'binding_curse', 'vanishing_curse', 'impaling', 'riptide', 'loyalty', 'channeling', 'multishot', 'piercing',
  'quick_charge', 'soul_speed', 'swift_sneak', 'wind_burst', 'density', 'breach'];

// ---------- directions ----------
export const HORIZONTAL: Record<string, [number, number]> = { north: [0, -1], south: [0, 1], west: [-1, 0], east: [1, 0] };
export const CLOCKWISE: Record<string, string> = { north: 'east', east: 'south', south: 'west', west: 'north' };
export const COUNTER_CLOCKWISE: Record<string, string> = { north: 'west', west: 'south', south: 'east', east: 'north' };
export const FACING6 = ['down', 'up', 'north', 'south', 'west', 'east'];

/** Java block -> its block entity type (e.g. minecraft:red_bed -> bed). */
export const JAVA_BE_TYPE: Record<string, string> = DATA.javaBlockEntities;
