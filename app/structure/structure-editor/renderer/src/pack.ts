// Loads a Bedrock resource pack that the user supplies (the vanilla pack from their own game)
// and answers "which picture goes on this face of this block?".
// Nothing from Mojang is bundled: every texture comes from the user's files at runtime.
import { readZip } from './zip.ts';

/** A pack's files by path inside the pack ("textures/blocks/stone.png"), read on demand. */
export type FileMap = Map<string, () => Promise<Uint8Array>>;

export type Dir = 'down' | 'up' | 'north' | 'south' | 'west' | 'east';
export const DIRS: Dir[] = ['down', 'up', 'north', 'south', 'west', 'east'];

/** One picture with the colour treatment terrain_texture.json gives it. */
export interface TextureRef {
  /** path without extension, e.g. "textures/blocks/grass_side" */
  path: string;
  /** colour for the pixels the alpha channel marks (grass sides) */
  overlay?: number;
  /** colour to multiply the whole picture by */
  tint?: number;
}

interface BlocksEntry { textures?: string | Record<string, string>; carried_textures?: unknown; isotropic?: unknown; sound?: string }
type TerrainValue = string | { path: string; overlay_color?: string; tint_color?: string } | { variations: { path: string }[] };
interface TerrainEntry { textures: TerrainValue | TerrainValue[] }

/** Removes line and block comments that Mojang's JSON files sometimes contain, without touching strings. */
export function parseLooseJson(text: string): any {
  let out = '', i = 0;
  const n = text.length;
  if (text.charCodeAt(0) === 0xfeff) i = 1;
  while (i < n) {
    const c = text[i];
    if (c === '"') {
      let j = i + 1;
      while (j < n && text[j] !== '"') j += text[j] === '\\' ? 2 : 1;
      out += text.slice(i, j + 1);
      i = j + 1;
    } else if (c === '/' && text[i + 1] === '/') {
      while (i < n && text[i] !== '\n') i++;
    } else if (c === '/' && text[i + 1] === '*') {
      i = text.indexOf('*/', i + 2);
      i = i < 0 ? n : i + 2;
    } else { out += c; i++; }
  }
  // trailing commas, which the game accepts
  return JSON.parse(out.replace(/,(\s*[}\]])/g, '$1'));
}

const hex = (s?: string) => s && /^#?[0-9a-f]{6}$/i.test(s) ? parseInt(s.replace('#', ''), 16) : undefined;

export class ResourcePack {
  /** blocks.json, keyed without "minecraft:" */
  readonly blocks = new Map<string, BlocksEntry>();
  /** terrain_texture.json texture_data */
  readonly terrain = new Map<string, TerrainEntry>();
  /** picture files by path without extension; later packs override earlier ones */
  readonly images = new Map<string, () => Promise<Uint8Array>>();
  /** names of the packs that were found, in the order they were layered */
  readonly roots: string[] = [];

  /**
   * Builds the pack from loose files. A folder can hold several packs (like the game's
   * resource_packs folder with vanilla, vanilla_1.14, ...): they are layered in version order.
   */
  static async fromFiles(files: FileMap): Promise<ResourcePack> {
    const pack = new ResourcePack();
    const rootSet = new Set<string>();
    for (const p of files.keys()) {
      const m = p.match(/^(.*?)(?:blocks\.json|textures\/terrain_texture\.json)$/i);
      if (m) rootSet.add(m[1]);
    }
    if (!rootSet.size) throw new Error('No blocks.json or textures/terrain_texture.json was found. Pick the vanilla resource pack folder or its zip.');
    const roots = [...rootSet].sort(compareRoots);
    const dec = new TextDecoder();
    const seen = new Map<string, { root: string; png: boolean }>();
    for (const root of roots) {
      pack.roots.push(root || '(top)');
      const bj = files.get(root + 'blocks.json');
      if (bj) {
        const json = parseLooseJson(dec.decode(await bj()));
        for (const [k, v] of Object.entries(json)) if (k !== 'format_version' && v && typeof v === 'object') pack.blocks.set(k.replace(/^minecraft:/, ''), v as BlocksEntry);
      }
      const tt = files.get(root + 'textures/terrain_texture.json');
      if (tt) {
        const json = parseLooseJson(dec.decode(await tt()));
        for (const [k, v] of Object.entries(json.texture_data ?? {})) pack.terrain.set(k, v as TerrainEntry);
      }
      for (const [p, read] of files) {
        if (!p.startsWith(root)) continue;
        const rel = p.slice(root.length);
        const m = rel.match(/^(textures\/.+)\.(png|tga|jpg|jpeg)$/i);
        if (!m) continue;
        const key = m[1];
        // inside one pack the game prefers .png, then .tga
        const png = /\.png$/i.test(p);
        const prev = seen.get(key);
        if (prev && prev.root === root && prev.png && !png) continue;
        seen.set(key, { root, png });
        pack.images.set(key, read);
      }
    }
    return pack;
  }

  /** From a .zip / .mcpack file. */
  static async fromZip(bytes: Uint8Array): Promise<ResourcePack> {
    const files: FileMap = new Map();
    for (const e of readZip(bytes)) files.set(e.path, () => e.read());
    return ResourcePack.fromFiles(files);
  }

  /** From files picked in the browser (a folder picker gives webkitRelativePath). Zips inside are opened too. */
  static async fromBrowserFiles(list: Iterable<File>): Promise<ResourcePack> {
    const files: FileMap = new Map();
    for (const f of list) {
      const path = ((f as any).webkitRelativePath || f.name).replace(/\\/g, '/');
      if (/\.(zip|mcpack)$/i.test(path)) {
        const prefix = path.replace(/\.(zip|mcpack)$/i, '') + '/';
        for (const e of readZip(new Uint8Array(await f.arrayBuffer()))) files.set(prefix + e.path, () => e.read());
      } else files.set(path, async () => new Uint8Array(await f.arrayBuffer()));
    }
    return ResourcePack.fromFiles(files);
  }

  /** The block's textures from blocks.json, as terrain keys per face. */
  faceKeys(name: string): Record<Dir, string> | undefined {
    const e = this.blockEntry(name);
    if (!e) return undefined;
    const t = e.textures;
    if (typeof t === 'string') return { down: t, up: t, north: t, south: t, west: t, east: t };
    if (!t || typeof t !== 'object') return undefined;
    const side = t.side ?? t.north ?? t.south ?? t.east ?? t.west ?? t.up ?? t.down;
    const out = {} as Record<Dir, string>;
    for (const d of DIRS) out[d] = t[d] ?? (d === 'up' || d === 'down' ? t[d] ?? side : side) ?? side;
    return out;
  }

  /** blocks.json entry, trying older names the vanilla pack still uses. */
  blockEntry(name: string): BlocksEntry | undefined {
    const n = name.replace(/^minecraft:/, '');
    return this.blocks.get(n) ?? this.blocks.get(BLOCK_ALIASES[n] ?? '') ?? this.blocks.get(n.replace(/_double_slab$/, '_slab'))
      ?? (n.startsWith('hard_') ? this.blocks.get(n.slice(5)) : undefined);
  }

  hasBlock(name: string) { return !!this.blockEntry(name); }

  /** How many pictures a terrain key has (some keys hold several variants). */
  variantCount(key: string): number {
    const t = this.terrain.get(key)?.textures;
    return Array.isArray(t) ? t.length : t ? 1 : 0;
  }

  /** The picture a terrain key points to. `variant` picks from keys that list several. */
  terrainRef(key: string, variant = 0): TextureRef | undefined {
    const e = this.terrain.get(key);
    if (!e) {
      // a few blocks name a picture path directly
      if (this.images.has(key)) return { path: key };
      if (this.images.has('textures/blocks/' + key)) return { path: 'textures/blocks/' + key };
      return undefined;
    }
    let v: TerrainValue = Array.isArray(e.textures) ? e.textures[Math.min(Math.max(0, variant), e.textures.length - 1)] : e.textures;
    if (v && typeof v === 'object' && 'variations' in v) v = v.variations[0]?.path ?? '';
    if (typeof v === 'string') return { path: v };
    if (v && typeof v === 'object' && 'path' in v) return { path: v.path, overlay: hex(v.overlay_color), tint: hex(v.tint_color) };
    return undefined;
  }

  /** Every picture that terrain_texture.json names, for building the texture sheet. */
  allTerrainRefs(): TextureRef[] {
    const out: TextureRef[] = [];
    for (const k of this.terrain.keys()) for (let i = 0; i < this.variantCount(k); i++) {
      const r = this.terrainRef(k, i);
      if (r) out.push(r);
    }
    return out;
  }
}

/** Modern block ids whose blocks.json entry still uses an old name. */
export const BLOCK_ALIASES: Record<string, string> = {
  grass_block: 'grass', sea_lantern: 'seaLantern', iron_chain: 'chain', trip_wire: 'tripWire',
  underwater_torch: 'torch', piston_arm_collision: 'pistonArmCollision', sticky_piston_arm_collision: 'stickyPistonArmCollision',
  hard_glass: 'glass', hard_glass_pane: 'glass_pane', underwater_tnt: 'tnt',
};

/** vanilla < vanilla_1.14 < vanilla_1.20.50 ... ; anything else after. */
function compareRoots(a: string, b: string): number {
  const ver = (s: string) => (s.match(/(\d+(?:\.\d+)+)\/?$/)?.[1] ?? '').split('.').map(Number);
  const va = ver(a), vb = ver(b);
  for (let i = 0; i < Math.max(va.length, vb.length); i++) {
    const d = (va[i] ?? -1) - (vb[i] ?? -1);
    if (d) return d;
  }
  return a.length - b.length || a.localeCompare(b);
}
