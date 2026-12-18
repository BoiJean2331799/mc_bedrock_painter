// Java .nbt in and out of the editor, through the structure converter (../../../structure-converter).
// The editor always edits Bedrock blocks: a Java file is turned into a .mcstructure when it opens,
// and turned back into Java when it is saved as .nbt. Anything the conversion can't carry is listed
// in `report`, one line per kind of problem.
import {
  bedrockCandidates, pickJava, writeMcstructure,
  type BBlock, type McStructure,
} from '../../core/index.ts';
import {
  javaToBedrockStructure, bedrockToJavaStructure, type CustomMap, type Sidecar,
} from '../../../structure-converter/src/convert.ts';
import { connect, type BlockState } from '../../renderer/src/shapes.ts';

export type { CustomMap, Sidecar };

export interface ConvertOptions {
  /** Java block put where a Bedrock block has no Java version (default: leave the spot empty) */
  placeholder?: string;
  /** your own block swaps */
  customMap?: CustomMap;
  /** the add-on block file saved with an earlier .nbt, to put those blocks back */
  sidecar?: Sidecar;
}

export interface JavaOpenResult {
  /** the structure as Bedrock blocks, ready for EditDoc.fromBytes */
  bytes: Uint8Array;
  report: string[];
  restored: number;
}

export interface JavaSaveResult {
  data: Uint8Array;
  report: string[];
  /** add-on blocks with no Java version, to keep next to the .nbt */
  sidecar?: Sidecar;
  stairsFilled: number;
}

const isJavaName = (n: string) => /\.nbt$/i.test(n);
/** Java .nbt files are gzip; .mcstructure files start with an NBT compound tag (10). */
export function looksJava(name: string, bytes: Uint8Array): boolean {
  if (isJavaName(name)) return true;
  if (/\.mcstructure$/i.test(name)) return false;
  return bytes[0] === 0x1f && bytes[1] === 0x8b;
}

export function openJava(bytes: Uint8Array, opts: ConvertOptions = {}): JavaOpenResult {
  const r = javaToBedrockStructure(bytes, { placeholder: opts.placeholder, customMap: opts.customMap, sidecar: opts.sidecar });
  return { bytes: r.data, report: r.report, restored: opts.sidecar?.blocks.length ?? 0 };
}

/** Saves the structure as Java .nbt. Stairs saved without their corner get it from the stairs around them first,
 *  the same way the 3D view draws them, so the Java file has the same corners. */
export function saveJava(s: McStructure, opts: ConvertOptions = {}): JavaSaveResult {
  const { structure, filled } = withStairCorners(s);
  const r = bedrockToJavaStructure(writeMcstructure(structure), { placeholder: opts.placeholder, customMap: opts.customMap });
  return { data: r.data, report: r.report, sidecar: r.sidecar, stairsFilled: filled };
}

/** A copy of the structure where stairs without `minecraft:corner` get the corner their neighbours give them. */
export function withStairCorners(s: McStructure): { structure: McStructure; filled: number } {
  const [X, Y, Z] = s.size;
  const l0 = s.layers[0];
  const needs = s.palette.map(b => /_stairs$/.test(b.name) && !('minecraft:corner' in (b.states ?? {})));
  if (!needs.some(Boolean)) return { structure: s, filled: 0 };
  const palette: BBlock[] = s.palette.map(b => ({ name: b.name, states: { ...b.states } }));
  const keyOf = (b: BBlock) => b.name + JSON.stringify(Object.entries(b.states).sort());
  const index = new Map(palette.map((b, i) => [keyOf(b), i]));
  const layer0 = Int32Array.from(l0);
  const at = (x: number, y: number, z: number): BlockState | null => {
    if (x < 0 || y < 0 || z < 0 || x >= X || y >= Y || z >= Z) return null;
    const p = l0[(x * Y + y) * Z + z];
    return p < 0 ? null : s.palette[p] ?? null;
  };
  let filled = 0;
  for (let x = 0; x < X; x++) for (let y = 0; y < Y; y++) for (let z = 0; z < Z; z++) {
    const i = (x * Y + y) * Z + z;
    const p = l0[i];
    if (p < 0 || !needs[p]) continue;
    const b = connect(s.palette[p], { nb: (dx, dy, dz) => at(x + dx, y + dy, z + dz), isFull: () => false }) as BBlock;
    const k = keyOf(b);
    let q = index.get(k);
    if (q === undefined) { q = palette.length; palette.push(b); index.set(k, q); }
    layer0[i] = q;
    filled++;
  }
  return { structure: { ...s, palette, layers: [layer0, s.layers[1]] }, filled };
}

/** What a Bedrock block is called in Java, for the side panel. Undefined: no Java version (add-on or Bedrock-only). */
export function javaNameOf(b: BBlock, map?: CustomMap): string | undefined {
  const c = map?.bedrockToJava?.[b.name];
  if (c) return typeof c === 'string' ? c : c.name + propsText(c.props ?? {});
  const r = bedrockCandidates(b.name, b.states ?? {});
  if (!r.rows.length) return undefined;
  const j = pickJava(r.rows, b.name);
  return j.name + propsText(j.props);
}
const propsText = (p: Record<string, string>) => {
  const e = Object.entries(p).filter(([k]) => k !== 'waterlogged');
  return e.length ? '[' + e.map(([k, v]) => `${k}=${v}`).join(',') + ']' : '';
};

/** Reads a JSON file the user gave the converter: an add-on block file, a block map, or something else. */
export function readConverterJson(text: string): { kind: 'sidecar'; sidecar: Sidecar } | { kind: 'map'; map: CustomMap } | { kind: 'other' } {
  let j: any;
  try { j = JSON.parse(text); } catch { return { kind: 'other' }; }
  if (j && j.format === 'structure-converter-sidecar/1' && Array.isArray(j.blocks)) return { kind: 'sidecar', sidecar: j };
  if (j && typeof j === 'object' && (j.javaToBedrock || j.bedrockToJava || j.toBedrock || j.toJava)) {
    // The converter's README spells the keys toBedrock / toJava; the code reads javaToBedrock / bedrockToJava. Take both.
    return { kind: 'map', map: { javaToBedrock: j.javaToBedrock ?? j.toBedrock, bedrockToJava: j.bedrockToJava ?? j.toJava } };
  }
  return { kind: 'other' };
}

/** Opens a structure file of either edition into Bedrock bytes for the editor. */
export function openAny(name: string, bytes: Uint8Array, opts: ConvertOptions = {}):
  { bytes: Uint8Array; java: boolean; report: string[]; restored: number } {
  if (looksJava(name, bytes)) return { ...openJava(bytes, opts), java: true };
  return { bytes, java: false, report: [], restored: 0 };
}
