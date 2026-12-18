// Turns block states into ready-to-draw quads, using the shape table and the texture sheet.
// Results are kept, so each different block state is worked out once.
import { DIRS, type Dir, type ResourcePack } from './pack.ts';
import type { Atlas, Tile } from './atlas.ts';
import { bake, type BakedQuad } from './model.ts';
import { shapeOf, type BlockState, type Layer, type Shape } from './shapes.ts';

export interface BlockLook {
  key: string;
  name: string;
  quads: BakedQuad[];
  layer: Layer;
  /** an opaque whole cube: hides neighbours' touching faces and darkens corners next to it */
  full: boolean;
  /** bit per side (order of DIRS) where a face covers the whole side with solid pixels */
  solid: number;
  cullSame: boolean;
  invisible: boolean;
  liquid?: 'water' | 'lava';
}

export const DIR_BIT: Record<Dir, number> = { down: 1, up: 2, north: 4, south: 8, west: 16, east: 32 };

/** A stable text key for a block state, e.g. "oak_stairs[upside_down_bit=0,weirdo_direction=2]" */
export function stateKey(b: BlockState): string {
  const name = b.name.replace(/^minecraft:/, '');
  const st = b.states;
  if (!st) return name;
  const keys = Object.keys(st).sort();
  if (!keys.length) return name;
  return name + '[' + keys.map(k => k + '=' + normalise(st[k])).join(',') + ']';
}
const normalise = (v: unknown) => (v === true ? 1 : v === false ? 0 : v);

export class BlockBook {
  readonly pack: ResourcePack;
  readonly atlas: Atlas;
  private cache = new Map<string, BlockLook>();

  constructor(pack: ResourcePack, atlas: Atlas) {
    this.pack = pack; this.atlas = atlas;
  }

  look(b: BlockState): BlockLook {
    const key = stateKey(b);
    let l = this.cache.get(key);
    if (!l) { l = this.make(b, key); this.cache.set(key, l); }
    return l;
  }

  isFull = (b: BlockState | null): boolean => !!b && this.look(b).full;

  /** The tile a texture slot of a block points to. */
  slotTile(shape: Shape, name: string, slot: string): Tile {
    let key: string | undefined;
    if (slot.startsWith('#')) key = slot.slice(1);
    else {
      const entry = this.pack.blockEntry(shape.tex ?? name);
      const t = entry?.textures;
      if (typeof t === 'string') key = t;
      else if (t && typeof t === 'object') {
        const faces = this.pack.faceKeys(shape.tex ?? name)!;
        key = slot === 'side' ? (t.side ?? faces.north) : (faces[slot as Dir] ?? t.side);
      } else key = name; // some blocks have a picture named after them but no blocks.json entry
    }
    if (!key) return this.atlas.missing;
    const v = shape.variant?.(key, slot) ?? 0;
    return this.atlas.tile(this.pack.terrainRef(key, v));
  }

  private make(b: BlockState, key: string): BlockLook {
    const name = b.name.replace(/^minecraft:/, '');
    const shape = shapeOf(b);
    const tiles = new Map<string, Tile>();
    const resolve = (slot: string) => {
      let t = tiles.get(slot);
      if (!t) { t = this.slotTile(shape, name, slot); tiles.set(slot, t); }
      return { tile: t, tint: t.tint ?? 0xffffff };
    };
    const quads: BakedQuad[] = [];
    for (const m of shape.models) quads.push(...bake(m, resolve, shape.tint ?? 0xffffff));
    let layer: Layer = shape.layer ?? (shape.full ? 'opaque' : quads.some(q => q.tile.cutout || q.tile.translucent) ? 'cutout' : 'opaque');
    if (shape.invisible) layer = 'opaque';
    const full = !!shape.full && layer === 'opaque' && !shape.invisible;
    let solid = 0;
    if (full) solid = 63;
    else if (layer === 'opaque') {
      for (const q of quads) if (q.flush && coversSide(q)) solid |= DIR_BIT[q.flush];
    }
    return { key, name, quads, layer, full, solid, cullSame: !!shape.cullSame, invisible: !!shape.invisible, liquid: shape.liquid };
  }
}

function coversSide(q: BakedQuad): boolean {
  const p = q.pos;
  const axis = q.flush === 'up' || q.flush === 'down' ? 1 : q.flush === 'north' || q.flush === 'south' ? 2 : 0;
  const a = (axis + 1) % 3, c = (axis + 2) % 3;
  let a0 = 1, a1 = 0, c0 = 1, c1 = 0;
  for (let i = 0; i < 4; i++) {
    a0 = Math.min(a0, p[i * 3 + a]); a1 = Math.max(a1, p[i * 3 + a]);
    c0 = Math.min(c0, p[i * 3 + c]); c1 = Math.max(c1, p[i * 3 + c]);
  }
  return a0 <= 1e-4 && c0 <= 1e-4 && a1 >= 1 - 1e-4 && c1 >= 1 - 1e-4;
}

export { DIRS };
