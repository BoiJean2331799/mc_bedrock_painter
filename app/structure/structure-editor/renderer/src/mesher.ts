// Turns a structure into triangle lists, 16x16x16 blocks at a time ("sections"), so an edit only
// rebuilds the sections it touches. Faces hidden by solid neighbours are left out, corners next to
// solid blocks are darkened (ambient occlusion), and each face gets the game's fixed side shading.
import { connect, type BlockState } from './shapes.ts';
import { BlockBook, DIR_BIT, type BlockLook } from './blocks.ts';
import { DIR_VEC, OPPOSITE, type BakedQuad } from './model.ts';
import type { Dir } from './pack.ts';
import type { Layer } from './shapes.ts';

/** The same layout the structure core uses for .mcstructure: index = (x * sizeY + y) * sizeZ + z. */
export interface RenderStructure {
  size: ArrayLike<number>;
  palette: BlockState[];
  /** layers[0]: blocks; layers[1]: the second block in a cell (water in waterlogged blocks). -1 is empty. */
  layers: ArrayLike<number>[];
}

export interface MeshArrays {
  /** x, y, z per corner, in blocks */
  position: Float32Array;
  /** u, v per corner, in the texture sheet (v from the top) */
  uv: Float32Array;
  /** r, g, b per corner: side shading x corner darkening x tint */
  color: Float32Array;
  index: Uint32Array;
}
export type SectionMesh = Record<Layer, MeshArrays | null> & { sx: number; sy: number; sz: number; quads: number };

export const SECTION = 16;
const AO_LEVEL = [0.45, 0.65, 0.82, 1];
const LAYERS: Layer[] = ['opaque', 'cutout', 'blend'];

/** Families whose look depends on the blocks around them when their saved states leave it out. */
function dependsOnNeighbours(b: BlockState): boolean {
  const n = b.name.replace(/^minecraft:/, '');
  const st = b.states ?? {};
  if (/^(flowing_)?(water|lava)$/.test(n)) return true;
  if (/_stairs$/.test(n)) return !('minecraft:corner' in st);
  if (/fence$|pane$|_bars$/.test(n)) return !('minecraft:connection_north' in st);
  if (/_wall$/.test(n)) return !('wall_connection_type_north' in st);
  if (n === 'redstone_wire') return !('redstone_north' in st);
  return false;
}

export class Mesher {
  readonly book: BlockBook;
  s: RenderStructure;
  /** cells above this height are left out, to see inside a build */
  maxY = Infinity;
  private looks: (BlockLook | null | undefined)[] = [];
  private needsNb: boolean[] = [];

  constructor(book: BlockBook, s: RenderStructure) {
    this.book = book; this.s = s;
  }

  get size(): [number, number, number] { return [this.s.size[0], this.s.size[1], this.s.size[2]]; }
  get sectionCounts(): [number, number, number] {
    const [x, y, z] = this.size;
    return [Math.ceil(x / SECTION), Math.ceil(y / SECTION), Math.ceil(z / SECTION)];
  }

  /** Call after the palette changes (entries edited, not only added). */
  paletteChanged() { this.looks = []; this.needsNb = []; }
  /** Use another structure (same book). */
  setStructure(s: RenderStructure) { this.s = s; this.paletteChanged(); }

  private paletteLook(i: number): BlockLook | null {
    let l = this.looks[i];
    if (l === undefined) {
      const b = this.s.palette[i];
      this.needsNb[i] = !!b && dependsOnNeighbours(b);
      l = b ? this.book.look(b) : null;
      this.looks[i] = l;
    }
    return l;
  }

  /** The block state in a cell (layer 0 by default), or null outside the structure or above the cut. */
  stateAt(x: number, y: number, z: number, layer = 0): BlockState | null {
    const [sx, sy, sz] = this.size;
    if (x < 0 || y < 0 || z < 0 || x >= sx || y >= sy || z >= sz || y > this.maxY) return null;
    const p = this.s.layers[layer]?.[(x * sy + y) * sz + z] ?? -1;
    return p < 0 ? null : this.s.palette[p] ?? null;
  }

  /** What a cell looks like, with connections worked out from its neighbours when needed. */
  lookAt(x: number, y: number, z: number, layer = 0): BlockLook | null {
    const [sx, sy, sz] = this.size;
    if (x < 0 || y < 0 || z < 0 || x >= sx || y >= sy || z >= sz || y > this.maxY) return null;
    const p = this.s.layers[layer]?.[(x * sy + y) * sz + z] ?? -1;
    if (p < 0) return null;
    const l = this.paletteLook(p);
    if (!l || l.invisible) return null;
    if (!this.needsNb[p]) return l;
    const b = connect(this.s.palette[p], {
      nb: (dx, dy, dz) => this.stateAt(x + dx, y + dy, z + dz),
      isFull: this.book.isFull,
    });
    return this.book.look(b);
  }

  /** Builds one section. Coordinates in the result are in blocks from the structure's corner. */
  buildSection(sx: number, sy: number, sz: number): SectionMesh {
    const S = SECTION, P = S + 2;
    const x0 = sx * S, y0 = sy * S, z0 = sz * S;
    // looks for the section plus a one-block border, both layers
    const grid: (BlockLook | null)[][] = [new Array(P * P * P).fill(null), new Array(P * P * P).fill(null)];
    const at = (x: number, y: number, z: number) => ((x + 1) * P + (y + 1)) * P + (z + 1);
    for (let x = -1; x <= S; x++) for (let y = -1; y <= S; y++) for (let z = -1; z <= S; z++) {
      const i = at(x, y, z);
      grid[0][i] = this.lookAt(x0 + x, y0 + y, z0 + z, 0);
      grid[1][i] = this.s.layers.length > 1 ? this.lookAt(x0 + x, y0 + y, z0 + z, 1) : null;
    }
    const occludes = (x: number, y: number, z: number) => {
      const i = at(x, y, z);
      return !!(grid[0][i]?.full || grid[1][i]?.full);
    };

    const out: Record<Layer, Builder> = { opaque: new Builder(), cutout: new Builder(), blend: new Builder() };
    let quads = 0;
    const [SX, SY, SZ] = this.size;
    for (let x = 0; x < S; x++) for (let y = 0; y < S; y++) for (let z = 0; z < S; z++) {
      const wx = x0 + x, wy = y0 + y, wz = z0 + z;
      if (wx >= SX || wy >= SY || wz >= SZ) continue;
      for (let layer = 0; layer < 2; layer++) {
        const me = grid[layer][at(x, y, z)];
        if (!me) continue;
        for (const q of me.quads) {
          if (q.flush) {
            const v = DIR_VEC[q.flush];
            const ni = at(x + v[0], y + v[1], z + v[2]);
            if (hides(grid[0][ni], me, q.flush) || hides(grid[1][ni], me, q.flush)) continue;
          }
          out[me.layer].quad(q, wx, wy, wz, me.liquid ? null : (dx, dy, dz) => occludes(x + dx, y + dy, z + dz));
          quads++;
        }
      }
    }
    const res = { sx, sy, sz, quads } as SectionMesh;
    for (const l of LAYERS) res[l] = out[l].done();
    return res;
  }

  /** Sections to rebuild after cells in the box [x0..x1, y0..y1, z0..z1] changed (neighbours included). */
  sectionsTouching(x0: number, y0: number, z0: number, x1 = x0, y1 = y0, z1 = z0): [number, number, number][] {
    const [cx, cy, cz] = this.sectionCounts;
    const lo = (v: number) => Math.max(0, Math.floor((v - 1) / SECTION));
    const hi = (v: number, c: number) => Math.min(c - 1, Math.floor((v + 1) / SECTION));
    const out: [number, number, number][] = [];
    for (let a = lo(x0); a <= hi(x1, cx); a++) for (let b = lo(y0); b <= hi(y1, cy); b++) for (let c = lo(z0); c <= hi(z1, cz); c++) out.push([a, b, c]);
    return out;
  }

  /**
   * Finds the first block a ray hits. Origin and direction in blocks.
   * Returns the cell and the side of it that was hit, or null.
   */
  raycast(origin: [number, number, number], dir: [number, number, number], maxDist = 512): { x: number; y: number; z: number; face: Dir; dist: number } | null {
    let [x, y, z] = origin.map(Math.floor);
    const step = dir.map(d => (d > 0 ? 1 : d < 0 ? -1 : 0));
    const tDelta = dir.map(d => (d !== 0 ? Math.abs(1 / d) : Infinity));
    const tMax = dir.map((d, i) => {
      const o = origin[i], c = Math.floor(o);
      return d > 0 ? (c + 1 - o) / d : d < 0 ? (o - c) / -d : Infinity;
    });
    let face: Dir = 'up', t = 0;
    const names: [Dir, Dir][] = [['west', 'east'], ['down', 'up'], ['north', 'south']];
    for (let i = 0; i < 4096 && t <= maxDist; i++) {
      const l = this.lookAt(x, y, z, 0);
      if (l && l.quads.length) {
        const hit = rayBox(origin, dir, boundsOf(l), [x, y, z]);
        if (hit) return { x, y, z, face: hit.face, dist: hit.t };
      }
      const a = tMax[0] < tMax[1] ? (tMax[0] < tMax[2] ? 0 : 2) : (tMax[1] < tMax[2] ? 1 : 2);
      t = tMax[a];
      tMax[a] += tDelta[a];
      if (a === 0) x += step[0]; else if (a === 1) y += step[1]; else z += step[2];
      face = step[a] > 0 ? names[a][0] : names[a][1];
    }
    void face;
    return null;
  }
}

function hides(other: BlockLook | null, me: BlockLook, side: Dir): boolean {
  if (!other) return false;
  if (other.solid & DIR_BIT[OPPOSITE[side]]) return true;
  if (me.cullSame) {
    if (me.liquid) return other.liquid === me.liquid;
    return other.name === me.name;
  }
  return false;
}

const boundsCache = new WeakMap<BlockLook, [number, number, number, number, number, number]>();
function boundsOf(l: BlockLook) {
  let b = boundsCache.get(l);
  if (!b) {
    b = [1, 1, 1, 0, 0, 0];
    for (const q of l.quads) for (let i = 0; i < 12; i++) {
      const a = i % 3;
      b[a] = Math.min(b[a], q.pos[i]); b[a + 3] = Math.max(b[a + 3], q.pos[i]);
    }
    // thin things (flat plants, rails) still get something to click
    for (let a = 0; a < 3; a++) if (b[a + 3] - b[a] < 0.125) { const m = (b[a] + b[a + 3]) / 2; b[a] = Math.max(0, m - 0.0625); b[a + 3] = Math.min(1, m + 0.0625); }
    boundsCache.set(l, b);
  }
  return b;
}
function rayBox(o: number[], d: number[], b: number[], c: number[]): { t: number; face: Dir } | null {
  let t0 = -Infinity, t1 = Infinity, face: Dir = 'up';
  const names: [Dir, Dir][] = [['west', 'east'], ['down', 'up'], ['north', 'south']];
  for (let a = 0; a < 3; a++) {
    const lo = c[a] + b[a], hi = c[a] + b[a + 3];
    if (d[a] === 0) { if (o[a] < lo || o[a] > hi) return null; continue; }
    let ta = (lo - o[a]) / d[a], tb = (hi - o[a]) / d[a];
    let f: Dir = names[a][0];
    if (ta > tb) { [ta, tb] = [tb, ta]; f = names[a][1]; }
    if (ta > t0) { t0 = ta; face = f; }
    t1 = Math.min(t1, tb);
  }
  return t0 <= t1 && t1 >= 0 ? { t: Math.max(0, t0), face } : null;
}

/** Grows typed arrays as quads are added. */
class Builder {
  private pos: number[] = [];
  private uv: number[] = [];
  private col: number[] = [];
  private idx: number[] = [];

  quad(q: BakedQuad, x: number, y: number, z: number, occ: ((dx: number, dy: number, dz: number) => boolean) | null) {
    const base = this.pos.length / 3;
    const tr = ((q.tint >> 16) & 255) / 255, tg = ((q.tint >> 8) & 255) / 255, tb = (q.tint & 255) / 255;
    const ao = [1, 1, 1, 1];
    if (occ) aoFor(q, occ, ao);
    for (let i = 0; i < 4; i++) {
      this.pos.push(x + q.pos[i * 3], y + q.pos[i * 3 + 1], z + q.pos[i * 3 + 2]);
      this.uv.push(q.uv[i * 2], q.uv[i * 2 + 1]);
      const k = q.shade * ao[i];
      this.col.push(tr * k, tg * k, tb * k);
    }
    // split along the brighter diagonal so corner shading doesn't look creased
    if (ao[0] + ao[2] < ao[1] + ao[3]) this.idx.push(base + 1, base + 2, base + 3, base + 1, base + 3, base);
    else this.idx.push(base, base + 1, base + 2, base, base + 2, base + 3);
  }

  done(): MeshArrays | null {
    if (!this.idx.length) return null;
    return { position: new Float32Array(this.pos), uv: new Float32Array(this.uv), color: new Float32Array(this.col), index: new Uint32Array(this.idx) };
  }
}

/** Corner darkening, the usual way: look at the two side blocks and the corner block beyond each corner. */
function aoFor(q: BakedQuad, occ: (dx: number, dy: number, dz: number) => boolean, out: number[]) {
  const n = q.normal;
  const axis: number = Math.abs(n[0]) > 0.99 ? 0 : Math.abs(n[1]) > 0.99 ? 1 : Math.abs(n[2]) > 0.99 ? 2 : -1;
  if (axis < 0) return;
  // flush faces look at the next layer of cells; inner faces (a slab's top) at their own layer
  const off = [0, 0, 0];
  if (q.flush) off[axis] = Math.sign((n as number[])[axis]);
  const a = (axis + 1) % 3, b = (axis + 2) % 3;
  for (let i = 0; i < 4; i++) {
    const pa = q.pos[i * 3 + a], pb = q.pos[i * 3 + b];
    const sa = pa < 0.5 ? -1 : 1, sb = pb < 0.5 ? -1 : 1;
    const d1 = [...off], d2 = [...off], d3 = [...off];
    d1[a] += sa; d2[b] += sb; d3[a] += sa; d3[b] += sb;
    // only corners on the cell's edge pick up shade from beyond it
    const edgeA = pa < 0.01 || pa > 0.99, edgeB = pb < 0.01 || pb > 0.99;
    const s1 = edgeA && occ(d1[0], d1[1], d1[2]) ? 1 : 0;
    const s2 = edgeB && occ(d2[0], d2[1], d2[2]) ? 1 : 0;
    const c = edgeA && edgeB && occ(d3[0], d3[1], d3[2]) ? 1 : 0;
    out[i] = AO_LEVEL[s1 && s2 ? 0 : 3 - (s1 + s2 + c)];
  }
}
