// Block geometry: boxes ("elements") and loose quads in 1/16 block units, like Minecraft models,
// and the code that turns them into ready-to-draw quads with atlas texture coordinates.
import type { Dir } from './pack.ts';
import type { Tile } from './atlas.ts';

export type Vec3 = [number, number, number];
/** u0, v0, u1, v1 in pixels of a 16x16 picture */
export type UV = [number, number, number, number];

export interface FaceDef {
  /**
   * texture slot: a face name from blocks.json (up, down, north, ..., side) or "#terrain_key".
   * Left out: the side of the block this face ends up on once the model is turned.
   */
  tex?: string;
  uv?: UV;
  /** turns the picture clockwise by 90, 180 or 270 degrees */
  rot?: number;
  /** multiply by the block's tint colour (grass, leaves, water) */
  tint?: boolean;
  /** false: never hidden by the neighbour (default: hidden when it lies on the cell edge and the neighbour is a full block) */
  cull?: boolean;
}
export interface ElemRot { axis: 'x' | 'y' | 'z'; angle: number; origin: Vec3; rescale?: boolean }
export interface Elem { from: Vec3; to: Vec3; faces: Partial<Record<Dir, FaceDef>>; rot?: ElemRot; shade?: boolean }
/** A single flat quad; corners in order top-left, bottom-left, bottom-right, top-right as seen from its front. */
export interface QuadDef { pts: [Vec3, Vec3, Vec3, Vec3]; tex: string; uv?: UV; tint?: boolean; twoSided?: boolean }
export interface Model {
  elems?: Elem[];
  quads?: QuadDef[];
  /** whole-model turns in degrees (multiples of 90): first around X, then around Y (clockwise seen from above) */
  rx?: number; ry?: number;
  /** keep pictures lined up with the world as the model turns (stairs, fences) */
  uvlock?: boolean;
}

export interface BakedQuad {
  /** 4 corners, block units (0..1 inside the cell) */
  pos: number[];
  /** 4 corners of atlas coordinates */
  uv: number[];
  normal: Vec3;
  /** the cell side this quad lies flat on, if any: it can be hidden by that neighbour and gets corner shading */
  flush: Dir | null;
  tint: number;
  /** brightness from the face direction, like the game's fixed side shading */
  shade: number;
  tile: Tile;
}

export const DIR_VEC: Record<Dir, Vec3> = {
  down: [0, -1, 0], up: [0, 1, 0], north: [0, 0, -1], south: [0, 0, 1], west: [-1, 0, 0], east: [1, 0, 0],
};
export const OPPOSITE: Record<Dir, Dir> = { down: 'up', up: 'down', north: 'south', south: 'north', west: 'east', east: 'west' };

/** default texture area for a box face, matching how Minecraft maps a box onto a 16x16 picture */
function autoUV(d: Dir, f: Vec3, t: Vec3): UV {
  switch (d) {
    case 'down': return [f[0], 16 - t[2], t[0], 16 - f[2]];
    case 'up': return [f[0], f[2], t[0], t[2]];
    case 'north': return [16 - t[0], 16 - t[1], 16 - f[0], 16 - f[1]];
    case 'south': return [f[0], 16 - t[1], t[0], 16 - f[1]];
    case 'west': return [f[2], 16 - t[1], t[2], 16 - f[1]];
    case 'east': return [16 - t[2], 16 - t[1], 16 - f[2], 16 - f[1]];
  }
}

/** corners of a box face, top-left, bottom-left, bottom-right, top-right as seen from outside */
function faceCorners(d: Dir, f: Vec3, t: Vec3): Vec3[] {
  const [x0, y0, z0] = f, [x1, y1, z1] = t;
  switch (d) {
    case 'north': return [[x1, y1, z0], [x1, y0, z0], [x0, y0, z0], [x0, y1, z0]];
    case 'south': return [[x0, y1, z1], [x0, y0, z1], [x1, y0, z1], [x1, y1, z1]];
    case 'west': return [[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]];
    case 'east': return [[x1, y1, z1], [x1, y0, z1], [x1, y0, z0], [x1, y1, z0]];
    case 'up': return [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]];
    case 'down': return [[x0, y0, z1], [x0, y0, z0], [x1, y0, z0], [x1, y0, z1]];
  }
}

function rotatePoint(p: Vec3, axis: 'x' | 'y' | 'z', deg: number, o: Vec3, scale?: Vec3): Vec3 {
  const r = (deg * Math.PI) / 180, c = Math.cos(r), s = Math.sin(r);
  let x = p[0] - o[0], y = p[1] - o[1], z = p[2] - o[2];
  if (axis === 'x') [y, z] = [y * c - z * s, y * s + z * c];
  else if (axis === 'y') [x, z] = [x * c + z * s, -x * s + z * c];
  else[x, y] = [x * c - y * s, x * s + y * c];
  if (scale) { x *= scale[0]; y *= scale[1]; z *= scale[2]; }
  return [x + o[0], y + o[1], z + o[2]];
}

/**
 * Whole-model turns. rx: +Y goes to north for 90. ry: clockwise seen from above, so +X (east) goes to +Z (south) for 90.
 * Both are exact for multiples of 90, so nothing drifts.
 */
export function turn(p: Vec3, rx: number, ry: number): Vec3 {
  let [x, y, z] = p;
  for (let i = 0; i < (((rx / 90) % 4) + 4) % 4; i++) [y, z] = [z, 16 - y];
  for (let i = 0; i < (((ry / 90) % 4) + 4) % 4; i++) [x, z] = [16 - z, x];
  return [x, y, z];
}
const turnVec = (v: Vec3, rx: number, ry: number): Vec3 => {
  const a = turn([v[0] + 8, v[1] + 8, v[2] + 8], rx, ry);
  return [a[0] - 8, a[1] - 8, a[2] - 8];
};

const sideShade = (n: Vec3) => {
  const [x, y, z] = n;
  return x * x * 0.6 + z * z * 0.8 + y * y * (y > 0 ? 1 : 0.5);
};

function dirOf(n: Vec3): Dir | null {
  const e = 1e-4;
  for (const d of Object.keys(DIR_VEC) as Dir[]) {
    const v = DIR_VEC[d];
    if (Math.abs(v[0] - n[0]) < e && Math.abs(v[1] - n[1]) < e && Math.abs(v[2] - n[2]) < e) return d;
  }
  return null;
}

function normalOf(c: Vec3[]): Vec3 {
  const a = [c[1][0] - c[0][0], c[1][1] - c[0][1], c[1][2] - c[0][2]];
  const b = [c[3][0] - c[0][0], c[3][1] - c[0][1], c[3][2] - c[0][2]];
  // corners go counter-clockwise from the front, so (BL - TL) x (TR - TL) points out
  const n: Vec3 = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const l = Math.hypot(...n) || 1;
  return [n[0] / l, n[1] / l, n[2] / l];
}

export type TexResolver = (slot: string) => { tile: Tile; tint: number };

/** Turns a model into quads with atlas coordinates. */
export function bake(model: Model, resolve: TexResolver, blockTint: number): BakedQuad[] {
  const out: BakedQuad[] = [];
  const rx = model.rx ?? 0, ry = model.ry ?? 0;
  const emit = (corners: Vec3[], uv: UV, rot: number, slot: string | undefined, tinted: boolean, mayCull: boolean, shadeOn = true, turned = false) => {
    const c = turned ? corners : corners.map(p => turn(p, rx, ry));
    const normal = normalOf(c);
    const d = dirOf(normal);
    const { tile, tint } = resolve(slot ?? d ?? 'north');
    let flush: Dir | null = null;
    if (mayCull && d) {
      const axis = d === 'up' || d === 'down' ? 1 : d === 'north' || d === 'south' ? 2 : 0;
      const edge = d === 'up' || d === 'south' || d === 'east' ? 16 : 0;
      if (c.every(p => Math.abs(p[axis] - edge) < 1e-3)) flush = d;
    }
    // picture corners in the same order as the quad corners: TL, BL, BR, TR
    const du = tile.u1 - tile.u0, dv = tile.v1 - tile.v0;
    const U = (u: number) => tile.u0 + (u / 16) * du, V = (v: number) => tile.v0 + (v / 16) * dv;
    const cornersUV = [[U(uv[0]), V(uv[1])], [U(uv[0]), V(uv[3])], [U(uv[2]), V(uv[3])], [U(uv[2]), V(uv[1])]];
    const k = (((rot / 90) % 4) + 4) % 4;
    const uvs: number[] = [], pos: number[] = [];
    for (let i = 0; i < 4; i++) {
      const [u, v] = cornersUV[(i + k) % 4];
      uvs.push(u, v);
      pos.push(c[i][0] / 16, c[i][1] / 16, c[i][2] / 16);
    }
    out.push({ pos, uv: uvs, normal, flush, tint: tinted ? mul(tint, blockTint) : tint, shade: shadeOn ? sideShade(normal) : 1, tile });
  };

  for (const e of model.elems ?? []) {
    for (const [d, f] of Object.entries(e.faces) as [Dir, FaceDef][]) {
      if (!f) continue;
      if (model.uvlock && !(e.rot && e.rot.angle) && !f.uv && (rx || ry)) {
        // work out the face after turning, and map the picture from the world position
        const a = turn(e.from, rx, ry), b = turn(e.to, rx, ry);
        const tf: Vec3 = [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.min(a[2], b[2])];
        const tt: Vec3 = [Math.max(a[0], b[0]), Math.max(a[1], b[1]), Math.max(a[2], b[2])];
        const nd = dirOf(turnVec(DIR_VEC[d].map(v => v * 8) as Vec3, rx, ry).map(v => v / 8) as Vec3) ?? d;
        emit(faceCorners(nd, tf, tt), autoUV(nd, tf, tt), f.rot ?? 0, f.tex, !!f.tint, f.cull !== false, e.shade !== false, true);
        continue;
      }
      let corners = faceCorners(d, e.from, e.to);
      if (e.rot && e.rot.angle) {
        const a = Math.abs(e.rot.angle);
        const k = e.rot.rescale ? 1 / Math.cos((a * Math.PI) / 180) : 1;
        const scale: Vec3 | undefined = e.rot.rescale ? [e.rot.axis === 'x' ? 1 : k, e.rot.axis === 'y' ? 1 : k, e.rot.axis === 'z' ? 1 : k] : undefined;
        corners = corners.map(p => rotatePoint(p, e.rot!.axis, e.rot!.angle, e.rot!.origin, scale));
      }
      emit(corners, f.uv ?? autoUV(d, e.from, e.to), f.rot ?? 0, f.tex, !!f.tint, f.cull !== false && !(e.rot && e.rot.angle), e.shade !== false);
    }
  }
  for (const q of model.quads ?? []) {
    const uv = q.uv ?? [0, 0, 16, 16];
    emit(q.pts, uv, 0, q.tex, !!q.tint, false);
    if (q.twoSided) emit([q.pts[3], q.pts[2], q.pts[1], q.pts[0]], [uv[2], uv[1], uv[0], uv[3]], 0, q.tex, !!q.tint, false);
  }
  return out;
}

export function mul(a: number, b: number): number {
  if (a === 0xffffff) return b;
  if (b === 0xffffff) return a;
  const c = (s: number) => Math.round((((a >> s) & 255) * ((b >> s) & 255)) / 255);
  return (c(16) << 16) | (c(8) << 8) | c(0);
}

export { turnVec };
