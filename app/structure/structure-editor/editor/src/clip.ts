// Turning and mirroring a copied piece (a Clip from EditDoc.copy): the cells move, and every
// direction state turns with them, so stairs, logs, doors and signs still face the right way.
//
// Turning is clockwise seen from above: north becomes east. The game's axes: x east, z south.
import type { BBlock, BStates } from '../../core/index.ts';
import { indexOf } from '../../core/index.ts';
import type { Clip } from './doc.ts';

export type ClipOp = 'cw' | 'mirrorX' | 'mirrorZ';

type Dir = 'north' | 'east' | 'south' | 'west';
const CW: Record<Dir, Dir> = { north: 'east', east: 'south', south: 'west', west: 'north' };
const MX: Record<Dir, Dir> = { north: 'north', east: 'west', south: 'south', west: 'east' };
const MZ: Record<Dir, Dir> = { north: 'south', east: 'east', south: 'north', west: 'west' };
const MOVE: Record<ClipOp, Record<Dir, Dir>> = { cw: CW, mirrorX: MX, mirrorZ: MZ };

/** Direction states that use numbers, each number's compass direction. */
const NUMBERED: Record<string, Partial<Record<number, Dir>>> = {
  weirdo_direction: { 0: 'east', 1: 'west', 2: 'south', 3: 'north' },
  direction: { 0: 'south', 1: 'west', 2: 'north', 3: 'east' },
  facing_direction: { 2: 'north', 3: 'south', 4: 'west', 5: 'east' },
  coral_direction: { 0: 'west', 1: 'east', 2: 'north', 3: 'south' },
};
/** Bit flags, each bit's compass direction (vines, glow lichen and sculk veins). */
const BITS: Record<string, Partial<Record<Dir, number>>> = {
  vine_direction_bits: { south: 1, west: 2, north: 4, east: 8 },
  multi_face_direction_bits: { south: 4, west: 8, north: 16, east: 32 },
};
/** States whose words are compass directions, alone or joined by "_" (lever_direction: up_north_south). */
const WORDY = new Set([
  'minecraft:cardinal_direction', 'minecraft:facing_direction', 'minecraft:block_face', 'torch_facing_direction',
  'lever_direction', 'orientation',
]);
/** Wall sides: wall_connection_type_north and so on. */
const SIDES: Dir[] = ['north', 'east', 'south', 'west'];

function moveWords(v: string, m: Record<Dir, Dir>, op: ClipOp): string {
  // lever_direction keeps the order of its pair ("up_north_south", "down_east_west"), so swap the pair as a whole
  if (op === 'cw') {
    if (/_north_south$/.test(v)) return v.replace(/_north_south$/, '_east_west');
    if (/_east_west$/.test(v)) return v.replace(/_east_west$/, '_north_south');
  } else if (/_(north_south|east_west)$/.test(v)) return v;
  return v.split('_').map(w => (m as any)[w] ?? w).join('_');
}

function railTurn(v: number, op: ClipOp): number {
  // 0 north-south, 1 east-west, 2..5 slopes up to east, west, north, south, 6..9 curves SE, SW, NW, NE
  const table: Record<ClipOp, number[]> = {
    cw: [1, 0, 5, 4, 2, 3, 7, 8, 9, 6],
    mirrorX: [0, 1, 3, 2, 4, 5, 7, 6, 9, 8],
    mirrorZ: [0, 1, 2, 3, 5, 4, 9, 8, 7, 6],
  };
  return table[op][v] ?? v;
}

/** The block's states after turning or mirroring it. States it doesn't know stay as they are. */
export function moveStates(b: BBlock, op: ClipOp): BBlock {
  const m = MOVE[op];
  const st: BStates = { ...b.states };
  for (const k of Object.keys(st)) {
    const v = st[k];
    if (NUMBERED[k] && typeof v === 'number') {
      const d = NUMBERED[k][v];
      if (d) {
        const to = m[d];
        const n = Object.entries(NUMBERED[k]).find(([, dd]) => dd === to);
        if (n) st[k] = +n[0];
      }
    } else if (BITS[k] && typeof v === 'number') {
      let out = v;
      for (const d of SIDES) out &= ~(BITS[k][d] ?? 0);
      for (const d of SIDES) if (v & (BITS[k][d] ?? 0)) out |= BITS[k][m[d]] ?? 0;
      st[k] = out;
    } else if (WORDY.has(k) && typeof v === 'string') {
      st[k] = moveWords(v, m, op);
    } else if ((k === 'pillar_axis' || k === 'portal_axis') && typeof v === 'string' && op === 'cw') {
      st[k] = v === 'x' ? 'z' : v === 'z' ? 'x' : v;
    } else if (k === 'ground_sign_direction' && typeof v === 'number') {
      // 0 south, 4 west, 8 north, 12 east, in sixteenths of a turn
      st[k] = op === 'cw' ? (v + 4) % 16 : op === 'mirrorX' ? (16 - v) % 16 : (24 - v) % 16;
    } else if (k === 'rail_direction' && typeof v === 'number') {
      st[k] = railTurn(v, op);
    } else if (k === 'door_hinge_bit' && op !== 'cw') {
      st[k] = typeof v === 'number' ? 1 - v : !v;
    }
  }
  // walls: wall_connection_type_north moves to the side the north side now faces
  const wall = SIDES.filter(d => `wall_connection_type_${d}` in b.states);
  if (wall.length) for (const d of wall) st[`wall_connection_type_${m[d]}`] = b.states[`wall_connection_type_${d}`];
  return { name: b.name, states: st };
}

/** A new piece, turned clockwise or mirrored. Cells, block entity data and states all move. */
export function transformClip(c: Clip, op: ClipOp): Clip {
  const [sx, sy, sz] = c.size;
  const size: [number, number, number] = op === 'cw' ? [sz, sy, sx] : [sx, sy, sz];
  const n = sx * sy * sz;
  const l0 = new Int32Array(n).fill(-1), l1 = new Int32Array(n).fill(-1);
  const data = new Map<number, any>();
  for (let x = 0; x < sx; x++) for (let y = 0; y < sy; y++) for (let z = 0; z < sz; z++) {
    const [nx, nz] = op === 'cw' ? [sz - 1 - z, x] : op === 'mirrorX' ? [sx - 1 - x, z] : [x, sz - 1 - z];
    const i = indexOf(c.size, x, y, z), j = indexOf(size, nx, y, nz);
    l0[j] = c.layers[0][i]; l1[j] = c.layers[1][i];
    const d = c.data.get(i);
    if (d) data.set(j, d);
  }
  return { size, palette: c.palette.map(b => moveStates(b, op)), layers: [l0, l1], data };
}

/** Turn anticlockwise: three clockwise turns. */
export const turnBack = (c: Clip) => transformClip(transformClip(transformClip(c, 'cw'), 'cw'), 'cw');

/** How many cells of the piece hold something other than air or structure void. */
export function clipBlocks(c: Clip): number {
  let k = 0;
  for (const p of c.layers[0]) if (p >= 0 && !/^minecraft:(air|cave_air|void_air)$/.test(c.palette[p].name)) k++;
  return k;
}
