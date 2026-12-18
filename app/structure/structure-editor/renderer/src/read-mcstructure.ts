// A small .mcstructure reader for showing a file, with no other dependencies: it does not upgrade
// old block states the way the structure core does (use the core's readMcstructure for that; its
// result fits RenderStructure as it is).
import { parseNbt } from '../../core/nbt-codec.ts';
import { inflateZlib } from './inflate.ts';
import type { RenderStructure } from './mesher.ts';
import type { BlockState, StateValue } from './shapes.ts';

function ints(t: any): number[] {
  if (!t) return [];
  if (Array.isArray(t)) return t;
  if (Array.isArray(t.value)) return t.value; // int array tag
  return t.value?.value ?? []; // list of ints
}

export async function readStructureForView(bytes: Uint8Array): Promise<RenderStructure & { origin: number[] }> {
  const root = parseNbt(bytes, true).value;
  if (!root.size || !root.structure) throw new Error('This is not a .mcstructure file (no size or structure)');
  let s = root.structure;
  if (s.type === 'byteArray') s = parseNbt(await inflateZlib(Uint8Array.from(s.value as number[])), true);
  const st = s.value;
  const size = ints(root.size).map(Number);
  const n = size[0] * size[1] * size[2];
  const bi = st.block_indices;
  const raw: any[] = bi?.type === 'intArray' ? [bi.value] : bi?.type === 'list' ? bi.value.value : [];
  const layers = [0, 1].map(i => {
    const out = new Int32Array(n).fill(-1);
    const v = ints(raw[i]);
    out.set(v.length > n ? v.slice(0, n) : v);
    return out;
  });
  const def = st.palette?.value?.default?.value ?? {};
  const palette: BlockState[] = (def.block_palette?.value?.value ?? []).map((p: any) => ({
    name: p.name.value as string,
    states: Object.fromEntries(Object.entries<any>(p.states?.value ?? {}).map(([k, t]) =>
      [k, (t.type === 'byte' ? t.value !== 0 : t.type === 'string' ? t.value : Number(t.value)) as StateValue])),
  }));
  const origin = root.structure_world_origin ? ints(root.structure_world_origin).map(Number) : [0, 0, 0];
  return { size, layers, palette, origin };
}
