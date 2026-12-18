// Block entities in both directions, plus the blocks whose look lives in a block entity on
// one edition and in the block name on the other (beds, banners, flower pots, heads, chests).
import { T, clean, plainText, type Comp } from './nbt.ts';
import {
  type JBlock, type BBlock, DYES, dyeIndex, BANNER_PATTERNS, BANNER_PATTERNS_REV, BE_IDS, BE_IDS_REV,
  JAVA_BE_TYPE, javaToBedrock, signColorToBedrock, signColorToJava, CLOCKWISE, COUNTER_CLOCKWISE,
  HORIZONTAL, FACING6, BEDROCK_BLOCK_VERSION, bedrockCandidates, pickJava, javaItemToBedrock as lookupJavaItem,
  bedrockItemToJava as lookupBedrockItem,
} from './tables.ts';
import { itemsToBedrock, itemsToJava, javaItemToBedrock, bedrockItemToJava } from './items.ts';
import type { Report } from './report.ts';
import { statesToTags } from '../../structure-editor/core/mcstructure.ts';
export { statesToTags };

const short = (n: string) => n.replace(/^minecraft:/, '');
const HEAD = /_(skull|head)$/;
const WALL_HEAD = /_wall_(skull|head)$/;
const loot = (j: any) => (typeof j.LootTable === 'string' ? T.string(`loot_tables/${short(j.LootTable)}.json`) : undefined);
const lootBack = (b: any) => (typeof b.LootTable === 'string'
  ? T.string('minecraft:' + b.LootTable.replace(/^loot_tables\//, '').replace(/\.json$/, '')) : undefined);

// ======================= Java -> Bedrock =======================

function signSideToBedrock(side: any, legacy?: any): Comp {
  let lines: string[], color = 'black', glow = 0;
  if (side) {
    lines = (side.messages ?? []).map(plainText);
    color = side.color ?? 'black';
    glow = side.has_glowing_text ?? 0;
  } else {
    lines = [1, 2, 3, 4].map(i => plainText(legacy?.[`Text${i}`]));
    color = legacy?.Color ?? 'black';
    glow = legacy?.GlowingText ?? 0;
  }
  while (lines.length && !lines[lines.length - 1]) lines.pop();
  return {
    Text: T.string(lines.join('\n')), SignTextColor: T.int(signColorToBedrock(color)),
    IgnoreLighting: T.byte(glow ? 1 : 0), HideGlowOutline: T.byte(0), PersistFormatting: T.byte(1),
    TextOwner: T.string(''),
  };
}

function bannerPatternsToBedrock(j: any, report: Report): Comp[] {
  const out: Comp[] = [];
  for (const p of j.patterns ?? []) {
    const id = typeof p.pattern === 'string' ? short(p.pattern) : undefined;
    const code = id && BANNER_PATTERNS[id];
    if (!code) { report.warn(`Banner pattern ${p.pattern} isn't known, left out`); continue; }
    out.push({ Color: T.int(15 - dyeIndex(p.color)), Pattern: T.string(code) });
  }
  for (const p of j.Patterns ?? []) out.push({ Color: T.int(15 - (p.Color ?? 0)), Pattern: T.string(p.Pattern) });
  return out;
}

function pottedPlant(potName: string): string | undefined {
  const s = short(potName);
  if (!s.startsWith('potted_')) return undefined;
  const plant = s.slice(7);
  if (plant === 'azalea_bush') return 'minecraft:azalea';
  if (plant === 'flowering_azalea_bush') return 'minecraft:flowering_azalea';
  return 'minecraft:' + plant;
}

/**
 * Block entity data for a Bedrock block made from a Java block.
 * `pos` is the local position; returns undefined when the block needs none.
 */
export function javaBlockEntityToBedrock(jb: JBlock, j: any, pos: number[], report: Report): Comp | undefined {
  const name = short(jb.name);
  const type = JAVA_BE_TYPE[jb.name] ?? (j?.id ? short(j.id) : undefined);
  const base = (id: string): Comp => ({
    id: T.string(id), isMovable: T.byte(1), x: T.int(pos[0]), y: T.int(pos[1]), z: T.int(pos[2]),
  });
  j = j ?? {};

  if (type === 'bed') {
    const color = dyeIndex(name.replace(/_bed$/, ''));
    return { ...base('Bed'), color: T.byte(color < 0 ? 14 : color) };
  }
  if (type === 'banner') {
    const color = dyeIndex(name.replace(/_wall_banner$|_banner$/, ''));
    const ominous = JSON.stringify(j.components ?? {}).includes('ominous_banner');
    return { ...base('Banner'), Base: T.int(15 - Math.max(color, 0)), Type: T.int(ominous ? 1 : 0),
      Patterns: T.comps(bannerPatternsToBedrock(j, report)) };
  }
  const plant = pottedPlant(jb.name);
  if (plant) {
    const pb = javaToBedrock(plant, {});
    if (!pb) { report.warn(`Flower pot plant ${plant} has no Bedrock equivalent`); return base('FlowerPot'); }
    return { ...base('FlowerPot'), PlantBlock: T.comp({
      name: T.string(pb.name), states: T.comp(statesToTags(pb.states)), version: T.int(BEDROCK_BLOCK_VERSION) }) };
  }
  if (type === 'skull' || HEAD.test(name)) {
    const rot = WALL_HEAD.test(name) ? 0 : Number(jb.props.rotation ?? 0) * 22.5;
    if (j.profile) report.warn('Player head skins can\'t be shown on Bedrock, kept as a plain head');
    return { ...base('Skull'), Rotation: T.float(rot), MouthMoving: T.byte(0), MouthTickCount: T.int(0) };
  }
  if (type === 'chest' || type === 'trapped_chest') {
    const out: Comp = { ...base('Chest'), Items: T.comps(itemsToBedrock(j.Items, report)) };
    const lt = loot(j); if (lt) { out.LootTable = lt; report.warn('Loot table names differ between editions; check them in Bedrock'); }
    if (j.CustomName) out.CustomName = T.string(plainText(j.CustomName));
    const t = jb.props.type, f = jb.props.facing;
    if ((t === 'left' || t === 'right') && f) {
      const d = HORIZONTAL[t === 'left' ? CLOCKWISE[f] : COUNTER_CLOCKWISE[f]];
      out.pairx = T.int(pos[0] + d[0]); out.pairz = T.int(pos[2] + d[1]);
      out.pairlead = T.byte(t === 'right' ? 1 : 0);
    }
    return out;
  }
  if (type === 'shulker_box') {
    return clean({ ...base('ShulkerBox'), facing: T.byte(Math.max(0, FACING6.indexOf(jb.props.facing ?? 'up'))),
      Items: T.comps(itemsToBedrock(j.Items, report)), CustomName: j.CustomName ? T.string(plainText(j.CustomName)) : undefined,
      LootTable: loot(j) });
  }
  if (type === 'sign' || type === 'hanging_sign') {
    const legacy = j.front_text ? undefined : j;
    return { ...base(type === 'sign' ? 'Sign' : 'HangingSign'),
      FrontText: T.comp(signSideToBedrock(j.front_text, legacy)),
      BackText: T.comp(signSideToBedrock(j.back_text ?? { messages: [] })),
      IsWaxed: T.byte(j.is_waxed ?? 0) };
  }
  if (name === 'piston' || name === 'sticky_piston') {
    // Bedrock keeps a piston's extended state in its block entity.
    const ext = jb.props.extended === 'true' ? 2 : 0;
    return { ...base('PistonArm'), State: T.byte(ext), NewState: T.byte(ext), Progress: T.float(ext ? 1 : 0),
      LastProgress: T.float(ext ? 1 : 0), Sticky: T.byte(name.startsWith('sticky') ? 1 : 0) };
  }
  if (name === 'note_block') return { ...base('Music'), note: T.byte(Number(jb.props.note ?? 0)) };
  if (type === 'mob_spawner') {
    const id = j.SpawnData?.entity?.id;
    return clean({ ...base('MobSpawner'), EntityIdentifier: id ? T.string(id) : undefined });
  }
  if (type === 'lectern') {
    const book = j.Book ? javaItemToBedrock(j.Book, report, false) : undefined;
    return clean({ ...base('Lectern'), hasBook: T.byte(book ? 1 : 0), book: book && T.comp(book),
      page: T.int(j.Page ?? 0) });
  }
  if (type === 'decorated_pot') {
    const sherds = (j.sherds ?? []).map((s: string) => lookupJavaItem(s)?.name ?? 'minecraft:brick');
    return { ...base('DecoratedPot'), sherds: T.list('string', sherds) };
  }
  if (type === 'jigsaw') {
    return { ...base('JigsawBlock'), name: T.string(j.name ?? 'minecraft:empty'), target: T.string(j.target ?? 'minecraft:empty'),
      pool: T.string(j.pool ?? 'minecraft:empty'), final_state: T.string(j.final_state ?? 'minecraft:air'),
      joint: T.string(j.joint ?? 'rollable') };
  }
  if (type === 'command_block') {
    report.warn('Command block commands were copied as-is; Java and Bedrock syntax can differ');
    return clean({ ...base('CommandBlock'), Command: T.string(j.Command ?? ''), auto: T.byte(j.auto ?? 0),
      TrackOutput: T.byte(j.TrackOutput ?? 1), CustomName: j.CustomName ? T.string(plainText(j.CustomName)) : undefined });
  }
  if (type === 'structure_block') {
    const modes: Record<string, number> = { DATA: 0, SAVE: 1, LOAD: 2, CORNER: 3 };
    return { ...base('StructureBlock'), data: T.int(modes[j.mode] ?? 0), dataField: T.string(j.metadata ?? ''),
      structureName: T.string(j.name ?? '') };
  }
  // Plain containers: keep items, name and loot table.
  const bid = type && BE_IDS[type];
  if (bid && (j.Items || j.CustomName || j.LootTable)) {
    return clean({ ...base(bid), Items: j.Items ? T.comps(itemsToBedrock(j.Items, report)) : undefined,
      CustomName: j.CustomName ? T.string(plainText(j.CustomName)) : undefined, LootTable: loot(j) });
  }
  const QUIET = /comparator|sculk|daylight_detector|bell|end_portal|end_gateway|enchanting_table|conduit|piston|creaking_heart/;
  if (j.id && Object.keys(j).length > 1 && !QUIET.test(j.id)) report.warn(`Data in ${j.id} isn't converted yet; the block keeps its default data`);
  return undefined;
}


// ======================= Bedrock -> Java =======================

function signSideToJava(side: any): Comp {
  const lines = String(side?.Text ?? '').split('\n');
  while (lines.length < 4) lines.push('');
  return {
    messages: T.comps(lines.slice(0, 4).map(l => ({ text: T.string(l) }))),
    color: T.string(signColorToJava(side?.SignTextColor ?? 0xFF000000)),
    has_glowing_text: T.byte(side?.IgnoreLighting ? 1 : 0),
  };
}

/**
 * Fix up the Java block chosen for a Bedrock block, using the Bedrock block entity
 * (bed colour, banner colour, potted plant, head rotation, chest halves, shulker facing, note).
 */
export function refineJavaBlock(jb: JBlock, bb: BBlock, be: any, cands: number[], report: Report,
  find: (cands: number[], name: string, props: Record<string, string>) => JBlock | undefined): JBlock {
  const b = short(bb.name);
  be = be ?? {};
  if (b === 'bed') {
    const dye = DYES[be.color ?? 14] ?? 'red';
    return find(cands, `minecraft:${dye}_bed`, jb.props) ?? jb;
  }
  if (b === 'standing_banner' || b === 'wall_banner') {
    const dye = DYES[15 - (be.Base ?? 0)] ?? 'white';
    return find(cands, `minecraft:${dye}${b === 'wall_banner' ? '_wall_banner' : '_banner'}`, jb.props) ?? jb;
  }
  if (b === 'flower_pot') {
    const p = be.PlantBlock;
    if (!p?.name) return find(cands, 'minecraft:flower_pot', {}) ?? jb;
    const pc = bedrockCandidates(p.name, p.states ?? {});
    if (!pc.rows.length) { report.warn(`Potted plant ${p.name} has no Java equivalent, pot left empty`); return find(cands, 'minecraft:flower_pot', {}) ?? jb; }
    const plant = short(pickJava(pc.rows, p.name).name);
    const potName = plant === 'azalea' ? 'potted_azalea_bush' : plant === 'flowering_azalea' ? 'potted_flowering_azalea_bush' : `potted_${plant}`;
    const got = find(cands, `minecraft:${potName}`, {});
    if (!got) report.warn(`Java has no potted ${plant}, pot left empty`);
    return got ?? find(cands, 'minecraft:flower_pot', {}) ?? jb;
  }
  if (HEAD.test(b) && !WALL_HEAD.test(b) && 'rotation' in jb.props) {
    const rot = Math.round((((be.Rotation ?? 0) % 360) + 360) % 360 / 22.5) % 16;
    return find(cands, jb.name, { ...jb.props, rotation: String(rot), powered: 'false' }) ?? jb;
  }
  if ('type' in jb.props && /chest$/.test(b) && be.pairx !== undefined && be.x !== undefined) {
    const dx = be.pairx - be.x, dz = be.pairz - be.z, f = jb.props.facing;
    let type = 'single';
    const left = HORIZONTAL[CLOCKWISE[f]], right = HORIZONTAL[COUNTER_CLOCKWISE[f]];
    if (left && dx === left[0] && dz === left[1]) type = 'left';
    else if (right && dx === right[0] && dz === right[1]) type = 'right';
    return find(cands, jb.name, { ...jb.props, type }) ?? jb;
  }
  if (b.endsWith('shulker_box') && typeof be.facing === 'number') {
    return find(cands, jb.name, { ...jb.props, facing: FACING6[be.facing] ?? 'up' }) ?? jb;
  }
  if ((b === 'piston' || b === 'sticky_piston') && typeof be.State === 'number') {
    return find(cands, jb.name, { ...jb.props, extended: be.State >= 1 ? 'true' : 'false' }) ?? jb;
  }
  if (b === 'lectern') return find(cands, jb.name, { ...jb.props, has_book: be.hasBook || be.book ? 'true' : 'false' }) ?? jb;
  if (b === 'jukebox') return find(cands, jb.name, { ...jb.props, has_record: be.RecordItem ? 'true' : 'false' }) ?? jb;
  if (b === 'noteblock' && typeof be.note === 'number') {
    return find(cands, jb.name, { ...jb.props, note: String(be.note), powered: 'false' }) ?? jb;
  }
  return jb;
}

/** Java block entity NBT for a Java block made from a Bedrock block (no x/y/z: structures don't keep them). */
export function bedrockBlockEntityToJava(jb: JBlock, be: any, report: Report): Comp | undefined {
  const type = JAVA_BE_TYPE[jb.name];
  const id = (t: string): Comp => ({ id: T.string('minecraft:' + t) });
  be = be ?? {};
  if (!type) {
    if (be.id && be.id !== 'Music' && be.id !== 'FlowerPot' && hasData(be)) report.warn(`Bedrock ${be.id} data has no Java block entity here, left out`);
    return undefined;
  }
  if (type === 'bed' || type === 'skull' || type === 'shelf' || type === 'copper_golem_statue') return id(type);
  if (type === 'piston') return undefined;
  if (type === 'banner') {
    const patterns = (be.Patterns ?? []).map((p: any) => {
      const pid = BANNER_PATTERNS_REV[p.Pattern];
      if (!pid) { report.warn(`Banner pattern ${p.Pattern} isn't known, left out`); return undefined; }
      return { color: T.string(DYES[15 - (p.Color ?? 0)] ?? 'white'), pattern: T.string('minecraft:' + pid) };
    }).filter(Boolean) as Comp[];
    const out: Comp = { ...id('banner'), patterns: T.comps(patterns) };
    if (be.Type === 1) out.components = T.comp({
      'minecraft:item_name': T.comp({ translate: T.string('block.minecraft.ominous_banner') }),
      'minecraft:rarity': T.string('uncommon') });
    return out;
  }
  if (type === 'sign' || type === 'hanging_sign') {
    return { ...id(type), front_text: T.comp(signSideToJava(be.FrontText ?? { Text: be.Text })),
      back_text: T.comp(signSideToJava(be.BackText)), is_waxed: T.byte(be.IsWaxed ?? 0) };
  }
  if (type === 'mob_spawner') {
    return be.EntityIdentifier
      ? { ...id(type), SpawnData: T.comp({ entity: T.comp({ id: T.string(be.EntityIdentifier) }) }) }
      : id(type);
  }
  if (type === 'lectern') {
    const book = be.book ? bedrockItemToJava(be.book, report, false) : undefined;
    return clean({ ...id(type), Book: book && T.comp(book), Page: book ? T.int(be.page ?? 0) : undefined });
  }
  if (type === 'decorated_pot') {
    const sherds = (be.sherds ?? []).map((s: string) => lookupBedrockItem(s, 0) ?? 'minecraft:brick');
    return { ...id(type), sherds: T.list('string', sherds) };
  }
  if (type === 'jigsaw') {
    return { ...id(type), name: T.string(be.name ?? 'minecraft:empty'), target: T.string(be.target ?? 'minecraft:empty'),
      pool: T.string(be.pool ?? 'minecraft:empty'), final_state: T.string(be.final_state ?? 'minecraft:air'),
      joint: T.string(be.joint ?? 'rollable'), placement_priority: T.int(0), selection_priority: T.int(0) };
  }
  if (type === 'command_block') {
    if (be.Command) report.warn('Command block commands were copied as-is; Java and Bedrock syntax can differ');
    return clean({ ...id(type), Command: T.string(be.Command ?? ''), auto: T.byte(be.auto ?? 0),
      TrackOutput: T.byte(be.TrackOutput ?? 1), CustomName: be.CustomName ? T.string(be.CustomName) : undefined });
  }
  if (type === 'structure_block') {
    const modes = ['DATA', 'SAVE', 'LOAD', 'CORNER'];
    return { ...id(type), mode: T.string(modes[be.data] ?? 'DATA'), metadata: T.string(be.dataField ?? ''),
      name: T.string(be.structureName ?? '') };
  }
  const out: Comp = id(type);
  if (Array.isArray(be.Items)) out.Items = T.comps(itemsToJava(be.Items, report));
  if (be.CustomName) out.CustomName = T.string(be.CustomName);
  const lt = lootBack(be); if (lt) { out.LootTable = lt; report.warn('Loot table names differ between editions; check them in Java'); }
  if (Object.keys(out).length === 1 && hasData(be) && !['Chest', 'Furnace', 'BrewingStand', 'Barrel', 'Hopper',
    'Dispenser', 'Dropper', 'Smoker', 'BlastFurnace', 'ShulkerBox', 'EnderChest'].includes(be.id)) {
    report.warn(`Data in Bedrock ${be.id} isn't converted yet; the block keeps its default data`);
  }
  return out;
}

const BASE_KEYS = new Set(['id', 'x', 'y', 'z', 'isMovable', 'CustomName', 'Findable', 'pairlead', 'pairx', 'pairz']);
function hasData(be: any) { return Object.keys(be).some(k => !BASE_KEYS.has(k)); }

export { BE_IDS_REV, lookupJavaItem };
