// Bedrock .mcstructure files: read format versions 1 and 2 (plain or zlib-compressed), write version 1.
//
// Layout: little-endian NBT with format_version, size [x,y,z], structure_world_origin and a
// `structure` compound: block_indices (two layers of palette indices, -1 = structure void),
// entities, and palette.default { block_palette, block_position_data }.
// Version 2 (Bedrock 1.26.50+) stores each layer as an int array, may leave the second layer out,
// and since 1.26.60 can zlib-compress the whole `structure` compound into a byte array
// (`compression` = 1). Version 1 stores each layer as a list of ints and always has both layers.
// The game loads both, so this writes version 1, which every tool and older game version reads.
import { T, simplify, parseBedrockNbt, writeBedrockNbt, parseBedrockBlob, type Comp, type Tag } from './nbt.ts';
import { BEDROCK_BLOCK_VERSION, type BBlock, type BStates } from './blocks.ts';
import { upgradeBedrockState } from './upgrade.ts';

export type Vec3 = [number, number, number];

export interface McStructure {
  /** format_version of the file that was read (1 or 2). Writing always produces version 1. */
  formatVersion: number;
  /** Whether the `structure` compound was zlib-compressed in the file. */
  compressed: boolean;
  size: Vec3;
  origin: Vec3;
  /** Palette indices, x slowest and z fastest (see indexOf). -1 means structure void. Layer 1 holds water for waterlogged blocks. */
  layers: [Int32Array, Int32Array];
  /** Bedrock block states, upgraded to the version the tables use when the file was older. */
  palette: BBlock[];
  /** Extra data per block, keyed by block index as a string (block_entity_data, tick queues). Typed tags, kept exactly. */
  blockPositionData: Record<string, Comp>;
  /** Entity NBT, typed tags, kept exactly. */
  entities: Comp[];
  /** How many palette entries were upgraded from an older Bedrock version. */
  upgraded: number;
}

export const indexOf = (size: ArrayLike<number>, x: number, y: number, z: number) => (x * size[1] + y) * size[2] + z;
export function posOf(size: ArrayLike<number>, i: number): Vec3 {
  const Y = size[1], Z = size[2];
  return [Math.floor(i / (Y * Z)), Math.floor(i / Z) % Y, i % Z];
}

/** Bedrock states with typed tags -> plain values (bytes become booleans). */
export function tagsToStates(states: Comp | undefined): BStates {
  return Object.fromEntries(Object.entries(states ?? {}).map(([k, t]) => [k,
    t.type === 'byte' ? t.value !== 0 : t.type === 'string' ? t.value : Number(t.value)])) as BStates;
}
/** Plain Bedrock states -> typed tags (booleans become bytes, numbers ints). */
export function statesToTags(states: Record<string, any>): Comp {
  const out: Comp = {};
  for (const [k, v] of Object.entries(states)) {
    out[k] = typeof v === 'boolean' ? T.byte(v) : typeof v === 'number' ? T.int(v) : T.string(String(v));
  }
  return out;
}

/** A new empty structure (all structure void). */
export function emptyMcStructure(size: Vec3): McStructure {
  const n = size[0] * size[1] * size[2];
  return {
    formatVersion: 1, compressed: false, size: [...size] as Vec3, origin: [0, 0, 0],
    layers: [new Int32Array(n).fill(-1), new Int32Array(n).fill(-1)],
    palette: [], blockPositionData: {}, entities: [], upgraded: 0,
  };
}

function toLayer(t: any, n: number): Int32Array {
  const out = new Int32Array(n).fill(-1);
  if (!t) return out;
  const v: ArrayLike<number> = Array.isArray(t) || ArrayBuffer.isView(t) ? t : t.value; // int array, or list of ints
  out.set(v.length > n ? Array.prototype.slice.call(v, 0, n) : v);
  return out;
}

export interface ReadOptions {
  /** Upgrade block states saved by older Bedrock versions, the way the game does (default true). */
  upgrade?: boolean;
}

export function readMcstructure(bytes: Uint8Array, opts: ReadOptions = {}): McStructure {
  const root = parseBedrockNbt(bytes).value;
  if (!root.size || !root.structure) throw new Error('This is not a .mcstructure file (no size or structure)');
  const formatVersion = Number(root.format_version?.value ?? 1);
  let structure: Tag = root.structure;
  const compressed = structure.type === 'byteArray';
  if (compressed) structure = parseBedrockBlob(Uint8Array.from(structure.value));
  const s = structure.value as Comp;
  const size = simplify(root.size).map(Number) as Vec3;
  const origin = (root.structure_world_origin ? simplify(root.structure_world_origin).map(Number) : [0, 0, 0]) as Vec3;
  const n = size[0] * size[1] * size[2];

  // block_indices: list of int lists (v1), list of int arrays (v2), or a single int array.
  const bi = s.block_indices;
  let raw: any[] = [];
  if (bi?.type === 'intArray') raw = [bi.value];
  else if (bi?.type === 'list') raw = bi.value.value;
  const layers: [Int32Array, Int32Array] = [toLayer(raw[0], n), toLayer(raw[1], n)];

  const def = (s.palette?.value as any)?.default?.value ?? {};
  let upgraded = 0;
  const upgrade = opts.upgrade ?? true;
  const palette: BBlock[] = (def.block_palette?.value?.value ?? []).map((p: any) => {
    const b: BBlock = { name: p.name.value, states: tagsToStates(p.states?.value) };
    const v = p.version?.value ?? 0;
    if (upgrade && v < BEDROCK_BLOCK_VERSION && b.name.startsWith('minecraft:')) {
      const u = upgradeBedrockState(b.name, b.states, v, new Set());
      if (u.changed) upgraded++;
      return { name: u.name, states: u.states as BStates };
    }
    return b;
  });
  const blockPositionData: Record<string, Comp> = {};
  for (const [k, t] of Object.entries<any>(def.block_position_data?.value ?? {})) blockPositionData[k] = t.value;
  const entities: Comp[] = s.entities?.value?.value ?? [];
  return { formatVersion, compressed, size, origin, layers, palette, blockPositionData, entities, upgraded };
}

export interface WriteInput {
  size: ArrayLike<number>;
  layers: [ArrayLike<number>, ArrayLike<number>?] | ArrayLike<number>[];
  palette: BBlock[];
  blockPositionData?: Record<string, Comp>;
  entities?: Comp[];
  origin?: ArrayLike<number>;
}

/** Write a version 1 .mcstructure (both layers, uncompressed). */
export function writeMcstructure(s: WriteInput): Uint8Array {
  const n = s.size[0] * s.size[1] * s.size[2];
  const layer = (l: ArrayLike<number> | undefined) => {
    if (l && l.length === n) return l;
    const out = new Int32Array(n).fill(-1);
    if (l) out.set(Array.prototype.slice.call(l, 0, n));
    return out;
  };
  const bpd: Comp = {};
  for (const [k, v] of Object.entries(s.blockPositionData ?? {})) bpd[k] = T.comp(v);
  return writeBedrockNbt({
    format_version: T.int(1),
    size: T.list('int', Array.from(s.size)),
    structure: T.comp({
      block_indices: { type: 'list', value: { type: 'list', value: [
        { type: 'int', value: layer(s.layers[0]) }, { type: 'int', value: layer(s.layers[1]) }] } },
      entities: T.comps(s.entities ?? []),
      palette: T.comp({ default: T.comp({
        block_palette: T.comps(s.palette.map(b => ({
          name: T.string(b.name), states: T.comp(statesToTags(b.states)), version: T.int(BEDROCK_BLOCK_VERSION) }))),
        block_position_data: T.comp(bpd),
      }) }),
    }),
    structure_world_origin: T.list('int', Array.from(s.origin ?? [0, 0, 0])),
  });
}
