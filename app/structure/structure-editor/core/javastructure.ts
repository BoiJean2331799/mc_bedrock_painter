// Java structure files (.nbt, from structure blocks and jigsaws): gzipped big-endian NBT with
// DataVersion, size, palette (or palettes), blocks [{pos, state, nbt?}] and entities.
// Positions missing from `blocks` are structure void.
import { T, clean, parseJavaNbt, writeJavaNbt, type Comp } from './nbt.ts';
import type { JBlock, JProps } from './blocks.ts';
import type { Vec3 } from './mcstructure.ts';

export interface JavaStructure {
  dataVersion?: number;
  size: Vec3;
  /** One palette, or several variants (shipwrecks); blocks index into each the same way. */
  palettes: JBlock[][];
  /** Block entity NBT stays as typed tags so it is kept exactly. */
  blocks: { pos: Vec3; state: number; nbt?: Comp }[];
  /** Entity entries as typed tags: { pos, blockPos, nbt }. */
  entities: Comp[];
}

const toJBlock = (p: any): JBlock => {
  const props = (p.Properties ?? p.properties)?.value ?? {};
  return {
    name: (p.Name ?? p.id).value,
    props: Object.fromEntries(Object.entries<any>(props).map(([k, t]) => [k, String(t.value)])) as JProps,
  };
};
const ints = (t: any): number[] => Array.from(t?.type === 'list' ? t.value.value : t?.value ?? [], Number);

export function readJavaStructure(bytes: Uint8Array): JavaStructure {
  const root = parseJavaNbt(bytes).value as any;
  if (!root.size) throw new Error('This is not a Java structure file (no size)');
  const palettes: JBlock[][] = root.palette
    ? [root.palette.value.value.map(toJBlock)]
    : (root.palettes?.value.value ?? []).map((l: any) => l.value.map(toJBlock));
  return {
    dataVersion: root.DataVersion?.value,
    size: ints(root.size) as Vec3,
    palettes,
    blocks: (root.blocks?.value.value ?? []).map((b: any) => ({
      pos: ints(b.pos) as Vec3, state: Number(b.state.value), nbt: b.nbt?.value,
    })),
    entities: root.entities?.value.value ?? [],
  };
}

/** Write a Java structure. Palette entries use `id`/`properties`, as Java 26 saves them. */
export function writeJavaStructure(s: JavaStructure): Uint8Array {
  const pal = (p: JBlock[]) => p.map(b => clean({
    id: T.string(b.name),
    properties: Object.keys(b.props).length ? T.comp(Object.fromEntries(Object.entries(b.props).map(([k, v]) => [k, T.string(v)]))) : undefined,
  }));
  return writeJavaNbt(clean({
    DataVersion: s.dataVersion !== undefined ? T.int(s.dataVersion) : undefined,
    size: T.list('int', s.size),
    palette: s.palettes.length <= 1 ? T.comps(pal(s.palettes[0] ?? [])) : undefined,
    palettes: s.palettes.length > 1 ? { type: 'list', value: { type: 'list', value: s.palettes.map(p => ({ type: 'compound', value: pal(p) })) } } : undefined,
    blocks: T.comps(s.blocks.map(b => clean({ pos: T.list('int', b.pos), state: T.int(b.state), nbt: b.nbt && T.comp(b.nbt) }))),
    entities: T.comps(s.entities),
  }));
}
