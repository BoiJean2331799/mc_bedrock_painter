// Reads either file type into a flat block list for the 3D viewer.
import { simplify, parseJavaNbt } from './nbt.ts';
import { readBedrock } from './convert.ts';
import { bedrockCandidates, pickJava, javaToBedrock, type JProps, type BBlock } from './tables.ts';

export interface ViewBlock {
  x: number; y: number; z: number;
  /** Java block name and properties, used to pick a shape and colour */
  name: string; props: JProps;
  /** Bedrock block, when known */
  bedrock?: BBlock;
  /** Block with no vanilla match (add-on block) */
  custom?: boolean;
  /** Sits in water (waterlogged, or Bedrock's second layer) */
  water?: boolean;
}
export interface ViewModel { format: 'java' | 'bedrock'; size: [number, number, number]; blocks: ViewBlock[]; palettes: number }

const AIRS = new Set(['minecraft:air', 'minecraft:cave_air', 'minecraft:void_air', 'minecraft:structure_void']);

export function loadForView(bytes: Uint8Array, format: 'java' | 'bedrock'): ViewModel {
  return format === 'java' ? viewJava(bytes) : viewBedrock(bytes);
}

function viewJava(bytes: Uint8Array): ViewModel {
  const root = simplify(parseJavaNbt(bytes));
  const size = root.size as [number, number, number];
  const pal = root.palette ?? root.palettes?.[0] ?? [];
  const palette = pal.map((p: any) => {
    const name = p.Name ?? p.id;
    const props: JProps = Object.fromEntries(Object.entries(p.Properties ?? p.properties ?? {}).map(([k, v]) => [k, String(v)]));
    return { name, props, bedrock: javaToBedrock(name, props) };
  });
  const blocks: ViewBlock[] = [];
  for (const b of root.blocks ?? []) {
    const p = palette[b.state];
    if (!p || AIRS.has(p.name)) continue;
    const [x, y, z] = b.pos;
    const water = p.props.waterlogged === 'true' || /^minecraft:(kelp|kelp_plant|seagrass|tall_seagrass|bubble_column)$/.test(p.name);
    blocks.push({ x, y, z, name: p.name, props: p.props, bedrock: p.bedrock, custom: !p.bedrock, water });
  }
  return { format: 'java', size, blocks, palettes: root.palettes?.length ?? 1 };
}

function viewBedrock(bytes: Uint8Array): ViewModel {
  const { size, layers, palette } = readBedrock(bytes);
  const [X, Y, Z] = size;
  const l0 = layers[0] ?? [], l1 = layers[1] ?? [];
  const mapped = palette.map(bb => {
    const r = bedrockCandidates(bb.name, bb.states);
    if (!r.rows.length) return { name: bb.name, props: {} as JProps, custom: true };
    const j = pickJava(r.rows, bb.name);
    return { name: j.name, props: j.props, custom: false };
  });
  const isWater = (i: number) => i >= 0 && /(^|:)(flowing_)?water$/.test(palette[i]?.name ?? '');
  const blocks: ViewBlock[] = [];
  for (let i = 0; i < X * Y * Z; i++) {
    const p0 = l0[i] ?? -1, p1 = l1[i] ?? -1;
    const x = Math.floor(i / (Y * Z)), y = Math.floor(i / Z) % Y, z = i % Z;
    const water = isWater(p1);
    if (p0 < 0 || !palette[p0] || AIRS.has(palette[p0].name)) {
      if (water) blocks.push({ x, y, z, name: 'minecraft:water', props: {}, bedrock: palette[p1] });
      continue;
    }
    const m = mapped[p0];
    blocks.push({ x, y, z, name: m.name, props: m.props, bedrock: palette[p0], custom: m.custom, water: water || undefined });
  }
  return { format: 'bedrock', size: size as [number, number, number], blocks, palettes: 1 };
}
