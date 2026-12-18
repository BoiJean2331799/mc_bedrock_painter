// Java structure (.nbt) <-> Bedrock structure (.mcstructure).
import { T, clean, simplify, parseJavaNbt, writeJavaNbt, type Comp } from './nbt.ts';
import { readMcstructure, writeMcstructure } from '../../structure-editor/core/mcstructure.ts';
import {
  type JBlock, type BBlock, type BStates, javaToBedrock, bedrockCandidates, pickJava, findJava, javaHasProp,
  isJavaBlock, bedrockKey, javaKey, JAVA_DATA_VERSION, FACING6,
} from './tables.ts';
import { javaBlockEntityToBedrock, bedrockBlockEntityToJava, refineJavaBlock } from './blockentities.ts';
import { javaItemToBedrock, bedrockItemToJava } from './items.ts';
import { Report } from './report.ts';

/** Your own block mappings, for custom add-on blocks or to swap blocks on purpose. */
export interface CustomMap {
  /** Java block name (or name[props]) -> Bedrock block name or {name, states} */
  javaToBedrock?: Record<string, string | BBlock>;
  /** Bedrock block name -> Java block name or {name, props} */
  bedrockToJava?: Record<string, string | JBlock>;
}

/** Blocks a Java -> Bedrock run couldn't map, kept so a later Bedrock -> Java -> Bedrock trip restores them. */
export interface Sidecar {
  format: 'structure-converter-sidecar/1';
  size: number[];
  blocks: { pos: number[]; bedrock: BBlock; blockEntity?: any }[];
}

export interface Options {
  customMap?: CustomMap;
  /** Java block placed where a Bedrock block has no Java equivalent (default: leave the spot empty) */
  placeholder?: string;
  sidecar?: Sidecar;
}

const WATER: BBlock = { name: 'minecraft:water', states: { liquid_depth: 0 } };
// Java blocks that always sit in water; Bedrock keeps that water in the second layer.
const ALWAYS_WATER = new Set(['minecraft:kelp', 'minecraft:kelp_plant', 'minecraft:seagrass',
  'minecraft:tall_seagrass', 'minecraft:bubble_column']);
const FRAME_ENTITIES: Record<string, [string, string]> = {
  'minecraft:item_frame': ['minecraft:frame', 'ItemFrame'],
  'minecraft:glow_item_frame': ['minecraft:glow_frame', 'GlowItemFrame'],
};

// ---------------------------------------------------------------- Java -> Bedrock

export function javaToBedrockStructure(input: Uint8Array, opts: Options = {}) {
  const report = new Report();
  const root = simplify(parseJavaNbt(input));
  const [X, Y, Z] = root.size as number[];
  const N = X * Y * Z;
  const at = (x: number, y: number, z: number) => (x * Y + y) * Z + z;

  let paletteRaw = root.palette;
  if (!paletteRaw && root.palettes) {
    paletteRaw = root.palettes[0];
    if (root.palettes.length > 1) report.warn(`This file has ${root.palettes.length} palette variants; only the first was converted`);
  }
  const jPalette: JBlock[] = (paletteRaw ?? []).map((p: any) => ({
    name: p.Name ?? p.id, props: Object.fromEntries(Object.entries(p.Properties ?? p.properties ?? {}).map(([k, v]) => [k, String(v)])),
  }));
  if (root.DataVersion && root.DataVersion !== JAVA_DATA_VERSION) {
    report.warn(`File is from Java data version ${root.DataVersion}; the tables are for ${JAVA_DATA_VERSION}. Re-save it in Java 26.3 if blocks come out wrong`);
  }

  const layer0 = new Int32Array(N).fill(-1);
  const layer1 = new Int32Array(N).fill(-1);
  const palette: BBlock[] = [];
  const palIndex = new Map<string, number>();
  const pal = (b: BBlock) => {
    const k = bedrockKey(b.name, b.states);
    let i = palIndex.get(k);
    if (i === undefined) { i = palette.length; palette.push(b); palIndex.set(k, i); }
    return i;
  };
  const posData = new Map<number, Comp>();
  let used1 = false;

  const custom = opts.customMap?.javaToBedrock ?? {};
  const mapBlock = (jb: JBlock): BBlock | undefined => {
    const c = custom[javaKey(jb.name, jb.props)] ?? custom[jb.name];
    if (c) return typeof c === 'string' ? { name: c, states: {} } : { name: c.name, states: c.states ?? {} };
    return javaToBedrock(jb.name, jb.props);
  };

  for (const b of root.blocks ?? []) {
    const [x, y, z] = b.pos;
    const jb = jPalette[b.state];
    if (!jb) continue;
    const i = at(x, y, z);
    const bb = mapBlock(jb);
    if (!bb) { report.warn(`Java block ${jb.name} has no Bedrock equivalent, left as air`); layer0[i] = pal({ name: 'minecraft:air', states: {} }); continue; }
    layer0[i] = pal(bb);
    if (jb.props.waterlogged === 'true' || ALWAYS_WATER.has(jb.name)) { layer1[i] = pal(WATER); used1 = true; }
    const be = isJavaBlock(jb.name) ? javaBlockEntityToBedrock(jb, b.nbt, [x, y, z], report) : undefined;
    if (be) posData.set(i, { block_entity_data: T.comp(be) });
  }

  // Item frames are entities in Java and blocks in Bedrock.
  for (const e of root.entities ?? []) {
    const id = e.nbt?.id;
    const frame = FRAME_ENTITIES[id];
    if (!frame) { report.warn(`Entity ${id} isn't converted yet, left out`); continue; }
    const [x, y, z] = e.blockPos;
    const i = at(x, y, z);
    if (layer0[i] !== -1 && palette[layer0[i]].name !== 'minecraft:air') { report.warn('Item frame overlaps a block, left out'); continue; }
    const item = e.nbt.Item ? javaItemToBedrock(e.nbt.Item, report, false) : undefined;
    layer0[i] = pal({ name: frame[0], states: {
      facing_direction: e.nbt.Facing ?? 2,
      item_frame_map_bit: /map$/.test(e.nbt.Item?.id ?? ''),
      item_frame_photo_bit: false,
    } });
    posData.set(i, { block_entity_data: T.comp(clean({
      id: T.string(frame[1]), isMovable: T.byte(1), x: T.int(x), y: T.int(y), z: T.int(z),
      Item: item && T.comp(item), ItemRotation: T.float((e.nbt.ItemRotation ?? 0) * 45),
      ItemDropChance: T.float(e.nbt.ItemDropChance ?? 1),
    })) });
  }

  // Put back Bedrock-only blocks saved by an earlier Bedrock -> Java run.
  if (opts.sidecar) {
    for (const s of opts.sidecar.blocks) {
      const [x, y, z] = s.pos;
      if (x >= X || y >= Y || z >= Z) continue;
      const i = at(x, y, z);
      layer0[i] = pal(s.bedrock);
      if (s.blockEntity) posData.set(i, { block_entity_data: T.comp(s.blockEntity) });
    }
  }

  const blockPositionData: Record<string, Comp> = {};
  for (const [i, v] of posData) blockPositionData[String(i)] = v;
  const data = writeMcstructure({ size: [X, Y, Z], layers: [layer0, layer1], palette, blockPositionData });
  return {
    data,
    report: report.lines,
    stats: { size: [X, Y, Z], palette: palette.length, blockEntities: posData.size, waterlogged: used1 },
  };
}

// ---------------------------------------------------------------- Bedrock -> Java

/** Reads a .mcstructure (version 1 or 2) with the shared core; block data comes back as plain values. */
export function readBedrock(input: Uint8Array) {
  const m = readMcstructure(input);
  const posData = simplify({ type: 'compound', value: Object.fromEntries(Object.entries(m.blockPositionData).map(([k, v]) => [k, T.comp(v)])) });
  const entities = m.entities.map(e => simplify(T.comp(e)));
  return { size: m.size as number[], layers: m.layers, palette: m.palette, posData, entities, upgraded: m.upgraded };
}

export function bedrockToJavaStructure(input: Uint8Array, opts: Options = {}) {
  const report = new Report();
  const { size, layers, palette, posData, entities, upgraded } = readBedrock(input);
  if (upgraded) report.warn(`${upgraded} block states were saved by an older Bedrock version and were upgraded first`);
  const [X, Y, Z] = size;
  const N = X * Y * Z;
  const l0 = layers[0] ?? [], l1 = layers[1] ?? [];
  const at = (x: number, y: number, z: number) => (x * Y + y) * Z + z;
  if (entities.length) report.warn(`${entities.length} Bedrock entities aren't converted yet, left out`);

  const custom = opts.customMap?.bedrockToJava ?? {};
  const grid = new Map<number, JBlock>();
  const beData = new Map<number, any>();
  const frames: { pos: number[]; bb: BBlock; be: any }[] = [];
  const sidecar: Sidecar = { format: 'structure-converter-sidecar/1', size, blocks: [] };

  for (let i = 0; i < N; i++) {
    const p0 = l0[i] ?? -1, p1 = l1[i] ?? -1;
    const x = Math.floor(i / (Y * Z)), y = Math.floor(i / Z) % Y, z = i % Z;
    const water = p1 >= 0 && /(^|:)(flowing_)?water$/.test(palette[p1]?.name ?? '');
    if (p0 < 0 || p0 >= palette.length) {
      if (water) grid.set(i, { name: 'minecraft:water', props: { level: '0' } });
      continue;
    }
    const bb = palette[p0];
    const be = posData[String(i)]?.block_entity_data;
    if (bb.name === 'minecraft:frame' || bb.name === 'minecraft:glow_frame') { frames.push({ pos: [x, y, z], bb, be }); continue; }

    let jb: JBlock | undefined;
    const c = custom[bb.name];
    if (c) jb = typeof c === 'string' ? { name: c, props: {} } : { name: c.name, props: c.props ?? {} };
    let cands: number[] = [];
    if (!jb) {
      const r = bedrockCandidates(bb.name, bb.states);
      cands = r.rows;
      if (cands.length) {
        if (!r.exact) report.warn(`Bedrock ${bb.name} had states the tables don't know; used the closest match`);
        jb = refineJavaBlock(pickJava(cands, bb.name), bb, be, cands, report, findJava);
      }
    }
    if (!jb) {
      sidecar.blocks.push({ pos: [x, y, z], bedrock: bb, blockEntity: be });
      if (opts.placeholder) jb = { name: opts.placeholder, props: {} };
      report.warn(`Bedrock block ${bb.name} has no Java equivalent${opts.placeholder ? `, replaced with ${opts.placeholder}` : ', left empty'} (saved in the sidecar file)`);
      if (!jb) continue;
    }
    if (water && javaHasProp(jb.name, 'waterlogged')) jb = { name: jb.name, props: { ...jb.props, waterlogged: 'true' } };
    else if (p1 >= 0 && !water && palette[p1]) report.warn(`Second-layer block ${palette[p1].name} has no Java equivalent, left out`);
    grid.set(i, jb);
    if (be) beData.set(i, be);
  }

  fixNeighbours(grid, at, X, Y, Z);

  // Build the Java palette and block list.
  const jPal: JBlock[] = [];
  const jIdx = new Map<string, number>();
  const blocks: Comp[] = [];
  for (const [i, jb] of grid) {
    const k = javaKey(jb.name, jb.props);
    let s = jIdx.get(k);
    if (s === undefined) { s = jPal.length; jPal.push(jb); jIdx.set(k, s); }
    const x = Math.floor(i / (Y * Z)), y = Math.floor(i / Z) % Y, z = i % Z;
    const nbtOut = bedrockBlockEntityToJava(jb, beData.get(i), report);
    blocks.push(clean({ pos: T.list('int', [x, y, z]), state: T.int(s), nbt: nbtOut && T.comp(nbtOut) }));
  }

  const javaEntities: Comp[] = frames.map(({ pos: [x, y, z], bb, be }) => {
    const f = Number(bb.states.facing_direction ?? 2);
    const d = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]][f] ?? [0, 0, -1];
    const p = [x + 0.5 - d[0] * 0.46875, y + 0.5 - d[1] * 0.46875, z + 0.5 - d[2] * 0.46875];
    const item = be?.Item ? bedrockItemToJava(be.Item, report, false) : undefined;
    const id = bb.name === 'minecraft:glow_frame' ? 'minecraft:glow_item_frame' : 'minecraft:item_frame';
    return {
      pos: T.list('double', p), blockPos: T.list('int', [x, y, z]),
      nbt: T.comp(clean({
        id: T.string(id), Facing: T.byte(f), Pos: T.list('double', p), Motion: T.list('double', [0, 0, 0]),
        Rotation: T.list('float', [[0, 0, 180, 0, 90, 270][f], f === 0 ? 90 : f === 1 ? -90 : 0]),
        block_pos: T.intArray([x, y, z]),
        Item: item && T.comp(item), ItemRotation: T.byte(Math.round((be?.ItemRotation ?? 0) / 45) % 8),
        ItemDropChance: T.float(be?.ItemDropChance ?? 1), Fixed: T.byte(0), Invisible: T.byte(0),
      })),
    };
  });

  const out: Comp = {
    DataVersion: T.int(JAVA_DATA_VERSION),
    size: T.list('int', [X, Y, Z]),
    palette: T.comps(jPal.map(b => clean({
      id: T.string(b.name),
      properties: Object.keys(b.props).length ? T.comp(Object.fromEntries(Object.entries(b.props).map(([k, v]) => [k, T.string(v)]))) : undefined,
    }))),
    blocks: T.comps(blocks),
    entities: T.comps(javaEntities),
  };
  return {
    data: writeJavaNbt(out),
    report: report.lines,
    sidecar: sidecar.blocks.length ? sidecar : undefined,
    stats: { size: [X, Y, Z], palette: jPal.length, blocks: blocks.length, entities: javaEntities.length },
  };
}

/** Java keeps some shapes in the block that Bedrock works out by itself; rebuild them from neighbours. */
function fixNeighbours(grid: Map<number, JBlock>, at: (x: number, y: number, z: number) => number, X: number, Y: number, Z: number) {
  const get = (x: number, y: number, z: number) =>
    x < 0 || y < 0 || z < 0 || x >= X || y >= Y || z >= Z ? undefined : grid.get(at(x, y, z));
  const set = (i: number, jb: JBlock, props: Record<string, string>) => {
    const next = { name: jb.name, props: { ...jb.props, ...props } };
    if (javaToBedrock(next.name, next.props)) grid.set(i, next);
  };
  const short = (n?: string) => n?.replace(/^minecraft:/, '') ?? '';
  for (const [i, jb] of [...grid]) {
    const x = Math.floor(i / (Y * Z)), y = Math.floor(i / Z) % Y, z = i % Z;
    const n = short(jb.name);
    // Doors: Bedrock doesn't store "powered"; keep both halves the same.
    if (n.endsWith('_door') && jb.props.half === 'upper') {
      const below = get(x, y - 1, z);
      if (below?.name === jb.name) set(i, jb, { powered: below.props.powered });
    }
    // Plants with a separate "tip" block in Java.
    const above = short(get(x, y + 1, z)?.name), under = short(get(x, y - 1, z)?.name);
    if (n === 'kelp' || n === 'kelp_plant') grid.set(i, retype(jb, /^kelp/.test(above) ? 'kelp_plant' : 'kelp'));
    if (n === 'twisting_vines' || n === 'twisting_vines_plant') grid.set(i, retype(jb, /^twisting_vines/.test(above) ? 'twisting_vines_plant' : 'twisting_vines'));
    if (n === 'weeping_vines' || n === 'weeping_vines_plant') grid.set(i, retype(jb, /^weeping_vines/.test(under) ? 'weeping_vines_plant' : 'weeping_vines'));
    if (n === 'cave_vines' || n === 'cave_vines_plant') grid.set(i, retype(jb, /^cave_vines/.test(under) ? 'cave_vines_plant' : 'cave_vines'));
    // Snowy grass, podzol and mycelium.
    if ((n === 'grass_block' || n === 'podzol' || n === 'mycelium') && 'snowy' in jb.props) {
      set(i, jb, { snowy: above === 'snow' || above === 'snow_block' ? 'true' : 'false' });
    }
  }
}

function retype(jb: JBlock, newShort: string): JBlock {
  const name = 'minecraft:' + newShort;
  if (name === jb.name) return jb;
  const props: Record<string, string> = {};
  const target = javaToBedrock(name, {}) ? name : jb.name;
  for (const [k, v] of Object.entries(jb.props)) if (javaHasProp(target, k)) props[k] = v;
  return { name: target, props };
}

export { FACING6 };
