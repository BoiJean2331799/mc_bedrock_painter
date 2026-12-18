// The Bedrock block shape table: what each block looks like, written by hand from the
// game's block states. Shapes are built from boxes in 1/16 units (see model.ts).
// Textures come from blocks.json through face "slots" (up, down, north, south, west, east, side).
import type { Dir } from './pack.ts';
import type { Elem, FaceDef, Model, QuadDef, Vec3 } from './model.ts';

export type StateValue = string | number | boolean;
export interface BlockState { name: string; states?: Record<string, StateValue> }
export type Layer = 'opaque' | 'cutout' | 'blend';

export interface Shape {
  models: Model[];
  /** fills its cell with an opaque cube: hides the touching faces of neighbours and darkens corners */
  full?: boolean;
  /** force a draw layer; otherwise picked from the textures */
  layer?: Layer;
  /** colour multiplied into faces marked tint (grass, leaves, water) */
  tint?: number;
  /** hide faces that touch the same block (glass, water) */
  cullSame?: boolean;
  /** picture to use for keys that hold several (door_lower has one per wood type, and so on) */
  variant?: (key: string, slot: string) => number;
  /** take textures from this block name instead */
  tex?: string;
  /** draw nothing (air, barriers, light blocks) */
  invisible?: boolean;
  /** water or lava: rendered on its own and merged with the same liquid */
  liquid?: 'water' | 'lava';
}

/** Looks at the block next door, for blocks saved without their connection states. */
export type Neighbour = (dx: number, dy: number, dz: number) => BlockState | null;
export interface ConnectCtx { nb: Neighbour; isFull: (b: BlockState | null) => boolean }

// ---------------------------------------------------------------- helpers
const bare = (n: string) => n.replace(/^minecraft:/, '');
export const sv = (b: BlockState, k: string, d: StateValue): StateValue => b.states?.[k] ?? d;
const bool = (b: BlockState, k: string) => { const v = b.states?.[k]; return v === true || v === 1 || v === 'true' || v === '1'; };
const num = (b: BlockState, k: string, d = 0) => Number(b.states?.[k] ?? d) || 0;
const str = (b: BlockState, k: string, d = '') => String(b.states?.[k] ?? d);

const ALL: Dir[] = ['down', 'up', 'north', 'south', 'west', 'east'];
const HORIZ: Dir[] = ['north', 'east', 'south', 'west'];
/** model turn that takes north to this side, clockwise seen from above */
const YAW: Record<string, number> = { north: 0, east: 90, south: 180, west: 270 };

/** A box with all six faces. `tex` maps a face to a texture slot; default is the face's final world side. */
export function box(from: Vec3, to: Vec3, opts: { tex?: string | Partial<Record<Dir, string>>; faces?: Dir[]; uv?: Partial<Record<Dir, [number, number, number, number]>>; tint?: boolean; cull?: boolean } = {}): Elem {
  const faces: Elem['faces'] = {};
  for (const d of opts.faces ?? ALL) {
    const t = typeof opts.tex === 'string' ? opts.tex : opts.tex?.[d];
    const f: FaceDef = {};
    if (t !== undefined) f.tex = t;
    if (opts.uv?.[d]) f.uv = opts.uv[d];
    if (opts.tint) f.tint = true;
    if (opts.cull === false) f.cull = false;
    faces[d] = f;
  }
  return { from, to, faces };
}
const cube = (opts?: Parameters<typeof box>[2]): Elem => box([0, 0, 0], [16, 16, 16], opts);
/** each face keeps its own texture slot as the model turns (front picture follows the facing) */
const OWN: Record<Dir, string> = { down: 'down', up: 'up', north: 'north', south: 'south', west: 'west', east: 'east' };

/** Two crossed planes, like flowers and saplings. */
export function cross(tex = 'north', opts: { tint?: boolean; h?: number; y?: number; inset?: number } = {}): Elem[] {
  const h = opts.h ?? 16, y = opts.y ?? 0, i = opts.inset ?? 0.8;
  const f = (t: FaceDef = { tex }): FaceDef => ({ ...t, tint: opts.tint, uv: [0, 16 - h, 16, 16] });
  const rot = { axis: 'y' as const, angle: 45, origin: [8, 8, 8] as Vec3, rescale: true };
  return [
    { from: [i, y, 8], to: [16 - i, y + h, 8], faces: { north: f(), south: f() }, rot, shade: false },
    { from: [8, y, i], to: [8, y + h, 16 - i], faces: { west: f(), east: f() }, rot, shade: false },
  ];
}
/** Four planes in a # pattern, like wheat. */
function crop(tex = 'north', tint = false, h = 16): Elem[] {
  const f: FaceDef = { tex, tint, uv: [0, 16 - h, 16, 16], cull: false };
  return [
    { from: [4, 0, 0], to: [4, h, 16], faces: { west: f, east: f }, shade: false },
    { from: [12, 0, 0], to: [12, h, 16], faces: { west: f, east: f }, shade: false },
    { from: [0, 0, 4], to: [16, h, 4], faces: { north: f, south: f }, shade: false },
    { from: [0, 0, 12], to: [16, h, 12], faces: { north: f, south: f }, shade: false },
  ];
}
/** A flat picture lying just above the floor (lily pads, petals, rails). */
function flat(tex = 'up', y = 0.25, tint = false, ry = 0): Model {
  return { ry, elems: [{ from: [0, y, 0], to: [16, y, 16], faces: { up: { tex, tint, cull: false }, down: { tex, tint, uv: [0, 16, 16, 0], cull: false } } }] };
}
/** Model turn that takes "pointing up" to `d`. */
function point(d: string): { rx: number; ry: number } {
  switch (d) {
    case 'down': return { rx: 180, ry: 0 };
    case 'north': return { rx: 90, ry: 0 };
    case 'east': return { rx: 90, ry: 90 };
    case 'south': return { rx: 90, ry: 180 };
    case 'west': return { rx: 90, ry: 270 };
    default: return { rx: 0, ry: 0 };
  }
}
const FACING6 = ['down', 'up', 'north', 'south', 'west', 'east'];
/** facing_direction numbers for pistons and end rods, which are sideways from everything else */
const FACING6_PISTON = ['down', 'up', 'south', 'north', 'east', 'west'];
const facing6 = (b: BlockState, k = 'facing_direction') => FACING6[num(b, k, 1)] ?? 'up';
const cardinal = (b: BlockState) => str(b, 'minecraft:cardinal_direction', 'south');
const DIRECTION4 = ['south', 'west', 'north', 'east']; // bed, cocoa, tripwire hook, lectern style `direction`
const DIRECTION4_EWSN = ['east', 'west', 'south', 'north']; // trapdoors, stairs (weirdo_direction)

// ---------------------------------------------------------------- tints
export const TINT = {
  grass: 0x79c05a, foliage: 0x77ab2f, birch: 0x80a755, spruce: 0x619961, water: 0x44aff5, dryFoliage: 0xae8b5a,
  none: 0xffffff,
};
const FOLIAGE: Record<string, number> = {
  oak_leaves: TINT.foliage, jungle_leaves: TINT.foliage, acacia_leaves: TINT.foliage, dark_oak_leaves: TINT.foliage,
  mangrove_leaves: 0x8db127, birch_leaves: TINT.birch, spruce_leaves: TINT.spruce, leaves: TINT.foliage, leaves2: TINT.foliage,
  vine: TINT.foliage,
};
const GRASSY = new Set(['short_grass', 'tall_grass', 'tallgrass', 'fern', 'large_fern', 'bush', 'double_plant']);
function redstoneTint(power: number): number {
  const f = power / 15;
  const r = f * 0.6 + (f > 0 ? 0.4 : 0.3), g = Math.max(0, f * f * 0.7 - 0.5), b = Math.max(0, f * f * 0.6 - 0.7);
  return (Math.round(r * 255) << 16) | (Math.round(g * 255) << 8) | Math.round(b * 255);
}
const stemTint = (age: number) => ((age * 32) << 16) | ((255 - age * 8) << 8) | (age * 4);

// ---------------------------------------------------------------- texture variants
const WOOD6 = ['oak', 'spruce', 'birch', 'jungle', 'acacia', 'dark_oak'];
/** index into door_lower / door_upper, which list every vanilla door */
function doorVariant(name: string): number {
  if (name === 'iron_door') return 6;
  if (name === 'wooden_door') return 0;
  const i = WOOD6.indexOf(name.replace(/_door$/, ''));
  return i < 0 ? 0 : i;
}
const WALLS = ['cobblestone', 'mossy_cobblestone', 'granite', 'diorite', 'andesite', 'sandstone', 'brick', 'stone_brick', 'mossy_stone_brick', 'nether_brick', 'end_stone_brick', 'prismarine', 'red_sandstone', 'red_nether_brick'];

/** Picks pictures for terrain keys that list several. Unknown keys use the first. */
function variantPicker(b: BlockState): (key: string, slot: string) => number {
  const n = bare(b.name);
  return (key: string) => {
    switch (key) {
      case 'door_lower': case 'door_upper': return doorVariant(n);
      case 'pumpkin_face': return n === 'lit_pumpkin' ? 1 : n === 'pumpkin' ? 2 : 0;
      case 'observer_north': case 'observer_south': return bool(b, 'powered_bit') ? 1 : 0;
      case 'candle': case 'candles': return bool(b, 'lit') ? 1 : 0;
      case 'lightning_rod': return bool(b, 'powered_bit') ? 1 : 0;
      case 'farmland': case 'farmland_side': return num(b, 'moisturized_amount') > 0 ? 0 : 1;
      case 'barrel_top': return bool(b, 'open_bit') ? 1 : 0;
      case 'melon_stem': case 'pumpkin_stem': return 0;
      case 'composter_top': return Math.min(2, num(b, 'composter_fill_level') === 8 ? 2 : num(b, 'composter_fill_level') > 0 ? 1 : 0);
      case 'daylight_detector_top': return n.includes('inverted') ? 1 : 0;
      case 'turtle_egg': case 'sniffer_egg': { const c = str(b, 'cracked_state', 'no_cracks'); return c === 'max_cracked' ? 2 : c === 'cracked' ? 1 : 0; }
      case 'respawn_anchor_top': return num(b, 'respawn_anchor_charge');
      case 'suspicious_sand': case 'suspicious_gravel': return num(b, 'brushed_progress');
      case 'frosted_ice': case 'brittle_ice': return num(b, 'age');
      case 'beetroot': case 'carrots': case 'potatoes': { const g = num(b, 'growth'); return g >= 7 ? 3 : g >= 4 ? 2 : g >= 2 ? 1 : 0; }
      case 'wheat': return num(b, 'growth');
      case 'nether_wart': return Math.min(3, num(b, 'age') === 3 ? 3 : num(b, 'age') >= 1 ? 1 : 0);
      case 'cocoa': return num(b, 'age');
      case 'chorus_flower': return num(b, 'age') >= 5 ? 1 : 0;
      case 'cave_vines': case 'cave_vines_head': case 'cave_vines_body': return n.includes('berries') ? 1 : 0;
      case 'pointed_dripstone_tip': case 'pointed_dripstone_frustum': case 'pointed_dripstone_middle': case 'pointed_dripstone_base': case 'pointed_dripstone_merge':
        return bool(b, 'hanging') ? 0 : 1;
      case 'pale_hanging_moss': return bool(b, 'tip') ? 1 : 0;
      case 'mangrove_propagule': return bool(b, 'hanging') ? 1 : 0;
      case 'flattened_cobblestone_wall': case 'cobblestone_wall': {
        const i = WALLS.indexOf(n.replace(/_wall$/, '').replace(/^cobblestone$/, 'cobblestone'));
        const t = str(b, 'wall_block_type', '');
        const j = t ? WALLS.indexOf(t.replace('mossy_stone_brick', 'mossy_stone_brick')) : -1;
        return Math.max(0, j >= 0 ? j : i);
      }
      case 'comparator_up': return n.startsWith('powered') || bool(b, 'output_lit_bit') ? 1 : 0;
      case 'chiseled_bookshelf_front': return num(b, 'books_stored') > 0 ? 1 : 0;
      case 'structure_block': return Math.max(0, ['', 'data', 'save', 'load', 'corner', 'export'].indexOf(str(b, 'structure_block_type', 'save')));
      case 'torchflower_crop': return Math.min(1, num(b, 'growth'));
      case 'bee_nest_front': case 'beehive_front': return num(b, 'honey_level') >= 5 ? 1 : 0;
      default: break;
    }
    if (/copper_bulb$/.test(key)) return (bool(b, 'lit') ? 1 : 0) + (bool(b, 'powered_bit') ? 2 : 0);
    if (/candle$/.test(key)) return bool(b, 'lit') ? 1 : 0;
    if (/lightning_rod$/.test(key)) return bool(b, 'powered_bit') ? 1 : 0;
    if (/^mushroom_(red|brown|stem)_/.test(key)) return num(b, 'huge_mushroom_bits', /stem/.test(key) ? 10 : 14);
    if (/^crafter_/.test(key)) return bool(b, 'crafting') ? 2 : bool(b, 'triggered_bit') ? 1 : 0;
    if (/^creaking_heart_/.test(key)) return Math.max(0, ['uprooted', 'dormant', 'awake'].indexOf(str(b, 'creaking_heart_state', 'uprooted')));
    if (/^dried_ghast_/.test(key)) return num(b, 'rehydration_level');
    if (/^sculk_catalyst_/.test(key)) return bool(b, 'bloom') ? 1 : 0;
    if (/^sniffer_egg_/.test(key)) { const c = str(b, 'cracked_state', 'no_cracks'); return c === 'max_cracked' ? 2 : c === 'cracked' ? 1 : 0; }
    if (/^vault_/.test(key)) return Math.max(0, ['inactive', 'active', 'unlocking', 'ejecting'].indexOf(str(b, 'vault_state', 'inactive'))) + (bool(b, 'ominous') ? 4 : 0);
    if (/^trial_spawner_/.test(key)) return num(b, 'trial_spawner_state') + (bool(b, 'ominous') ? 6 : 0);
    if (/^respawn_anchor_/.test(key)) return num(b, 'respawn_anchor_charge');
    if (/^(pointed_dripstone|sulfur_spike)_/.test(key)) return bool(b, 'hanging') ? 0 : 1;
    return 0;
  };
}

// ---------------------------------------------------------------- families
function slab(b: BlockState): Shape {
  const n = bare(b.name);
  if (n.endsWith('_double_slab') || n === 'double_stone_block_slab' || /^double_/.test(n)) return { models: [{ elems: [cube()] }], full: true };
  const top = str(b, 'minecraft:vertical_half', bool(b, 'top_slot_bit') ? 'top' : 'bottom') === 'top';
  return { models: [{ elems: [top ? box([0, 8, 0], [16, 16, 16]) : box([0, 0, 0], [16, 8, 16])] }] };
}

/** Java's corner rule, for stairs saved without minecraft:corner */
function stairCorner(b: BlockState, ctx: ConnectCtx): string {
  const f = stairFacing(b), up = bool(b, 'upside_down_bit');
  const isStair = (o: BlockState | null) => !!o && /_stairs$/.test(bare(o.name)) && bool(o, 'upside_down_bit') === up;
  const v = DVEC[f];
  const back = ctx.nb(v[0], 0, v[2]);
  const left = (d: string) => HORIZ[((HORIZ as string[]).indexOf(d) + 3) % 4];
  if (back && isStair(back)) {
    const bf = stairFacing(back);
    if (bf !== f && bf !== OPP[f]) {
      const o = DVEC[OPP[bf]];
      const side = ctx.nb(o[0], 0, o[2]);
      if (!(side && isStair(side) && stairFacing(side) === f)) return bf === left(f) ? 'outer_left' : 'outer_right';
    }
  }
  const o = DVEC[OPP[f]];
  const front = ctx.nb(o[0], 0, o[2]);
  if (front && isStair(front)) {
    const ff = stairFacing(front);
    if (ff !== f && ff !== OPP[f]) {
      const s = DVEC[ff];
      const side = ctx.nb(s[0], 0, s[2]);
      if (!(side && isStair(side) && stairFacing(side) === f)) return ff === left(f) ? 'inner_left' : 'inner_right';
    }
  }
  return 'none';
}
const DVEC: Record<string, Vec3> = { north: [0, 0, -1], south: [0, 0, 1], west: [-1, 0, 0], east: [1, 0, 0], up: [0, 1, 0], down: [0, -1, 0] };
const OPP: Record<string, string> = { north: 'south', south: 'north', east: 'west', west: 'east', up: 'down', down: 'up' };
const stairFacing = (b: BlockState) => DIRECTION4_EWSN[num(b, 'weirdo_direction')] ?? 'east';

function stairs(b: BlockState): Shape {
  const f = stairFacing(b), top = bool(b, 'upside_down_bit');
  const corner = str(b, 'minecraft:corner', 'none');
  const ang: Record<string, number> = { east: 0, south: 90, west: 180, north: 270 };
  const slabE = box([0, 0, 0], [16, 8, 16]);
  let elems: Elem[], ry = ang[f];
  if (corner === 'inner_left' || corner === 'inner_right') elems = [slabE, box([8, 8, 0], [16, 16, 16]), box([0, 8, 8], [8, 16, 16])];
  else if (corner === 'outer_left' || corner === 'outer_right') elems = [slabE, box([8, 8, 8], [16, 16, 16])];
  else elems = [slabE, box([8, 8, 0], [16, 16, 16])];
  const left = corner.endsWith('left');
  if (corner !== 'none') ry = top ? (left ? ang[f] : ang[f] + 90) : (left ? ang[f] - 90 : ang[f]);
  return { models: [{ elems, rx: top ? 180 : 0, ry: (ry + 360) % 360, uvlock: true }] };
}

function fenceLike(b: BlockState, post: Elem[], arm: (d: string) => Model[]): Shape {
  const models: Model[] = [{ elems: post }];
  for (const d of HORIZ) if (bool(b, 'minecraft:connection_' + d)) models.push(...arm(d));
  return { models };
}
function fence(b: BlockState): Shape {
  return fenceLike(b, [box([6, 0, 6], [10, 16, 10])], d => [{ ry: YAW[d], uvlock: true, elems: [box([7, 12, 0], [9, 15, 6]), box([7, 6, 0], [9, 9, 6])] }]);
}
function pane(b: BlockState): Shape {
  const n = bare(b.name);
  // flat faces use the glass picture, thin edges the "pane top" picture (east slot in blocks.json)
  const edge = (from: Vec3, to: Vec3) => box(from, to, { tex: { north: 'north', south: 'north', west: 'north', east: 'north', up: 'east', down: 'east' } });
  const arm = (from: Vec3, to: Vec3): Elem => {
    const e = edge(from, to);
    e.faces.north = { tex: 'east' };
    return e;
  };
  const conn = HORIZ.filter(d => bool(b, 'minecraft:connection_' + d));
  const models: Model[] = [{ elems: [box([7, 0, 7], [9, 16, 9], { tex: { north: 'east', south: 'east', west: 'east', east: 'east', up: 'east', down: 'east' } })] }];
  for (const d of conn) models.push({ ry: YAW[d], elems: [arm([7, 0, 0], [9, 16, 7])] });
  void n;
  return { models, layer: /stained/.test(n) ? 'blend' : 'cutout', cullSame: true };
}
function wall(b: BlockState): Shape {
  const models: Model[] = [];
  const sides = HORIZ.map(d => str(b, 'wall_connection_type_' + d, 'none'));
  const conn = sides.filter(s => s !== 'none').length;
  const straight = (sides[0] !== 'none' && sides[2] !== 'none' && sides[1] === 'none' && sides[3] === 'none')
    || (sides[1] !== 'none' && sides[3] !== 'none' && sides[0] === 'none' && sides[2] === 'none');
  const post = b.states && 'wall_post_bit' in b.states ? bool(b, 'wall_post_bit') : !(straight && conn === 2);
  if (post) models.push({ elems: [box([4, 0, 4], [12, 16, 12])] });
  HORIZ.forEach((d, i) => {
    if (sides[i] === 'none') return;
    models.push({ ry: YAW[d], uvlock: true, elems: [box([5, 0, 0], [11, sides[i] === 'tall' ? 16 : 14, 8])] });
  });
  return { models };
}
function fenceGate(b: BlockState): Shape {
  const open = bool(b, 'open_bit'), wallDrop = bool(b, 'in_wall_bit') ? -3 : 0;
  const s = (a: Vec3, c: Vec3) => box([a[0], a[1] + wallDrop, a[2]], [c[0], c[1] + wallDrop, c[2]]);
  const elems = [s([0, 5, 7], [2, 16, 9]), s([14, 5, 7], [16, 16, 9])];
  if (!open) elems.push(s([6, 6, 7], [8, 15, 9]), s([8, 6, 7], [10, 15, 9]), s([2, 6, 7], [6, 9, 9]), s([2, 12, 7], [6, 15, 9]), s([10, 6, 7], [14, 9, 9]), s([10, 12, 7], [14, 15, 9]));
  else elems.push(s([0, 6, 13], [2, 15, 15]), s([0, 6, 9], [2, 9, 13]), s([0, 12, 9], [2, 15, 13]), s([14, 6, 13], [16, 15, 15]), s([14, 6, 9], [16, 9, 13]), s([14, 12, 9], [16, 15, 13]));
  // the model is drawn facing south
  const ry = { south: 0, west: 90, north: 180, east: 270 }[cardinal(b)] ?? 0;
  return { models: [{ ry, elems, uvlock: true }] };
}

/** Bedrock door cardinal_direction is a quarter turn off from the way the door faces */
const DOOR_TO_JAVA: Record<string, string> = { east: 'north', south: 'east', west: 'south', north: 'west' };
const DOOR_BOX: Record<string, [Vec3, Vec3]> = {
  east: [[0, 0, 0], [3, 16, 16]], south: [[0, 0, 0], [16, 16, 3]], west: [[13, 0, 0], [16, 16, 16]], north: [[0, 0, 13], [16, 16, 16]],
};
function door(b: BlockState): Shape {
  let f = DOOR_TO_JAVA[cardinal(b)] ?? 'north';
  if (b.states && !('minecraft:cardinal_direction' in b.states) && 'direction' in b.states) f = ['east', 'south', 'west', 'north'][num(b, 'direction')];
  const upper = bool(b, 'upper_block_bit'), right = bool(b, 'door_hinge_bit'), open = bool(b, 'open_bit');
  let side = f;
  if (open) {
    const order = ['east', 'south', 'west', 'north'];
    const i = order.indexOf(f);
    side = right ? order[(i + 3) % 4] : order[(i + 1) % 4];
  }
  const [from, to] = DOOR_BOX[side];
  const tex = upper ? 'side' : 'down';
  const e = box(from, to, { tex });
  // mirror the picture on the hinge side so the handle sits on the outside edge
  if (right !== open) for (const d of HORIZ as Dir[]) { const ff = e.faces[d]; if (ff && (to[0] - from[0] === 16 ? d === 'north' || d === 'south' : d === 'west' || d === 'east')) ff.uv = [16, 0, 0, 16]; }
  return { models: [{ elems: [e] }], layer: 'cutout' };
}
function trapdoor(b: BlockState): Shape {
  const f = DIRECTION4_EWSN[num(b, 'direction')] ?? 'east';
  if (bool(b, 'open_bit')) {
    const back = OPP[f];
    return { models: [{ ry: YAW[back], elems: [box([0, 0, 0], [16, 16, 3])] }], layer: 'cutout' };
  }
  return { models: [{ elems: [bool(b, 'upside_down_bit') ? box([0, 13, 0], [16, 16, 16]) : box([0, 0, 0], [16, 3, 16])] }], layer: 'cutout' };
}

/** torch_facing_direction names the side of the block the torch leans away from */
const TORCH_TO: Record<string, string> = { south: 'north', north: 'south', west: 'east', east: 'west' };
function torch(b: BlockState): Shape {
  const d = str(b, 'torch_facing_direction', 'top');
  const faces = (): Elem['faces'] => ({
    up: { tex: 'north', uv: [7, 6, 9, 8] }, down: { tex: 'north', uv: [7, 13, 9, 15] },
    north: { tex: 'north' }, south: { tex: 'north' }, west: { tex: 'north' }, east: { tex: 'north' },
  });
  if (d === 'top' || d === 'unknown' || !TORCH_TO[d]) return { models: [{ elems: [{ from: [7, 0, 7], to: [9, 10, 9], faces: faces() }] }], layer: 'cutout' };
  const facing = TORCH_TO[d];
  const ry = { east: 0, south: 90, west: 180, north: 270 }[facing] ?? 0;
  const e: Elem = { from: [-1, 3.5, 7], to: [1, 13.5, 9], faces: faces(), rot: { axis: 'z', angle: -22.5, origin: [0, 3.5, 8] } };
  return { models: [{ ry, elems: [e] }], layer: 'cutout' };
}
function lantern(b: BlockState): Shape {
  const h = bool(b, 'hanging') ? 1 : 0;
  const e1: Elem = { from: [5, h, 5], to: [11, 7 + h, 11], faces: { down: { uv: [0, 9, 6, 15] }, up: { uv: [0, 9, 6, 15] }, north: { uv: [0, 2, 6, 9] }, south: { uv: [0, 2, 6, 9] }, west: { uv: [0, 2, 6, 9] }, east: { uv: [0, 2, 6, 9] } } };
  const e2: Elem = { from: [6, 7 + h, 6], to: [10, 9 + h, 10], faces: { down: { uv: [1, 10, 5, 14] }, up: { uv: [1, 10, 5, 14] }, north: { uv: [1, 0, 5, 2] }, south: { uv: [1, 0, 5, 2] }, west: { uv: [1, 0, 5, 2] }, east: { uv: [1, 0, 5, 2] } } };
  for (const e of [e1, e2]) for (const f of Object.values(e.faces)) if (f) f.tex = 'north';
  const rot = { axis: 'y' as const, angle: 45, origin: [8, 8, 8] as Vec3 };
  const hook = (from: Vec3, to: Vec3, uv: [number, number, number, number], ax: 'ns' | 'we'): Elem =>
    ({ from, to, rot, shade: false, faces: ax === 'ns' ? { north: { tex: 'north', uv }, south: { tex: 'north', uv } } : { west: { tex: 'north', uv }, east: { tex: 'north', uv } } });
  const hooks = h
    ? [hook([6.5, 10, 8], [9.5, 16, 8], [11, 1, 14, 7], 'ns'), hook([8, 10, 6.5], [8, 16, 9.5], [11, 1, 14, 7], 'we')]
    : [hook([6.5, 9, 8], [9.5, 11, 8], [11, 10, 14, 12], 'ns'), hook([8, 9, 6.5], [8, 11, 9.5], [11, 10, 14, 12], 'we')];
  return { models: [{ elems: [e1, e2, ...hooks] }], layer: 'cutout' };
}
function chain(b: BlockState): Shape {
  const ax = str(b, 'pillar_axis', 'y');
  const rot = { axis: 'y' as const, angle: 45, origin: [8, 8, 8] as Vec3 };
  const elems: Elem[] = [
    { from: [6.5, 0, 8], to: [9.5, 16, 8], rot, shade: false, faces: { north: { tex: 'north', uv: [0, 0, 3, 16] }, south: { tex: 'north', uv: [0, 0, 3, 16] } } },
    { from: [8, 0, 6.5], to: [8, 16, 9.5], rot, shade: false, faces: { west: { tex: 'north', uv: [3, 0, 6, 16] }, east: { tex: 'north', uv: [3, 0, 6, 16] } } },
  ];
  return { models: [{ elems, ...(ax === 'x' ? { rx: 90, ry: 90 } : ax === 'z' ? { rx: 90 } : {}) }], layer: 'cutout' };
}
function rod(b: BlockState, piston: boolean): Shape {
  const d = (piston ? FACING6_PISTON : FACING6)[num(b, 'facing_direction', 1)] ?? 'up';
  const all = (uv: [number, number, number, number]) => ({ north: { tex: 'north', uv }, south: { tex: 'north', uv }, west: { tex: 'north', uv }, east: { tex: 'north', uv } });
  const elems: Elem[] = [
    { from: [6, 0, 6], to: [10, 1, 10], faces: { down: { tex: 'north', uv: [6, 6, 2, 2] }, up: { tex: 'north', uv: [2, 2, 6, 6] }, ...all([2, 6, 6, 7]) } },
    { from: [7, 1, 7], to: [9, 16, 9], faces: { up: { tex: 'north', uv: [2, 0, 4, 2] }, ...all([0, 0, 2, 15]) } },
  ];
  return { models: [{ elems, ...point(d) }], layer: 'cutout' };
}
function lightningRod(b: BlockState): Shape {
  const d = facing6(b);
  const side = (uv: [number, number, number, number]) => ({ north: { tex: 'north', uv }, south: { tex: 'north', uv }, west: { tex: 'north', uv }, east: { tex: 'north', uv } });
  const elems: Elem[] = [
    { from: [6, 12, 6], to: [10, 16, 10], faces: { down: { tex: 'north', uv: [0, 0, 4, 4] }, up: { tex: 'north', uv: [0, 0, 4, 4] }, ...side([0, 0, 4, 4]) } },
    { from: [7, 0, 7], to: [9, 12, 9], faces: { down: { tex: 'north', uv: [0, 4, 2, 6] }, ...side([0, 4, 2, 16]) } },
  ];
  return { models: [{ elems, ...point(d) }], layer: 'cutout' };
}

function pillar(b: BlockState): Shape {
  const ax = str(b, 'pillar_axis', 'y');
  const elems = [cube({ tex: OWN })];
  return { models: [{ elems, ...(ax === 'x' ? { rx: 90, ry: 90 } : ax === 'z' ? { rx: 90 } : {}) }], full: true };
}
/** a cube whose south-slot picture is its front, turned to face `d` */
function frontCube(d: string, base: 'south' | 'north' | 'up' = 'south'): Shape {
  const elems = [cube({ tex: OWN })];
  let r: { rx?: number; ry?: number } = {};
  if (base === 'south') r = d === 'up' ? { rx: 90 } : d === 'down' ? { rx: 270 } : { ry: (YAW[d] + 180) % 360 };
  else if (base === 'north') r = d === 'up' ? { rx: 270 } : d === 'down' ? { rx: 90 } : { ry: YAW[d] };
  else r = point(d);
  return { models: [{ elems, ...r }], full: true };
}
function dispenser(b: BlockState): Shape {
  const d = facing6(b, 'facing_direction');
  if (d === 'up' || d === 'down') {
    // the vertical front sits in the east slot; put it on top or bottom
    const e = cube({ tex: { up: d === 'up' ? 'east' : 'up', down: d === 'down' ? 'east' : 'down', north: 'north', south: 'north', west: 'north', east: 'north' } });
    return { models: [{ elems: [e] }], full: true };
  }
  const e = cube({ tex: { up: 'up', down: 'down', north: 'north', south: 'south', west: 'west', east: 'north' } });
  return { models: [{ elems: [e], ry: (YAW[d] + 180) % 360 }], full: true };
}

function button(b: BlockState): Shape {
  const d = facing6(b);
  const p = bool(b, 'button_pressed_bit') ? 1 : 2;
  return { models: [{ elems: [box([5, 0, 6], [11, p, 10])], ...point(d) }] };
}
function plate(b: BlockState): Shape {
  const down = num(b, 'redstone_signal') > 0;
  return { models: [{ elems: [box([1, 0, 1], [15, down ? 0.5 : 1, 15])] }] };
}

function liquid(b: BlockState, kind: 'water' | 'lava'): Shape {
  const depth = num(b, 'liquid_depth');
  const above = bool(b, '~liquid_above');
  const h = above || depth >= 8 ? 16 : ((8 - Math.min(7, depth)) / 9) * 16;
  const tint = kind === 'water';
  const e = box([0, 0, 0], [16, h, 16], { tint });
  if (e.faces.up) e.faces.up.cull = above ? undefined : false;
  return { models: [{ elems: [e] }], liquid: kind, cullSame: true, layer: kind === 'water' ? 'blend' : 'opaque', tint: tint ? TINT.water : undefined, full: false };
}

function snowLayer(b: BlockState): Shape {
  const h = (num(b, 'height') + 1) * 2;
  return h >= 16 ? { models: [{ elems: [cube()] }], full: true } : { models: [{ elems: [box([0, 0, 0], [16, h, 16])] }] };
}

function tallPlant(b: BlockState, tint: boolean): Shape {
  const upper = bool(b, 'upper_block_bit');
  const elems = cross(upper ? 'up' : 'down', { tint });
  const n = bare(b.name);
  if (upper && n === 'sunflower') {
    // the flower head faces east, leaning a little
    elems.push({ from: [9.6, -1, 1], to: [9.6, 15, 15], rot: { axis: 'z', angle: 22.5, origin: [8, 8, 8], rescale: true }, faces: { west: { tex: 'side' }, east: { tex: 'side' } } });
  }
  return { models: [{ elems }], layer: 'cutout', tint: tint ? TINT.grass : undefined };
}

function vine(b: BlockState): Shape {
  const bits = num(b, 'vine_direction_bits');
  const models: Model[] = [];
  const sides: [number, Dir][] = [[1, 'south'], [2, 'west'], [4, 'north'], [8, 'east']];
  for (const [bit, d] of sides) if (bits & bit) models.push(wallModel(d, 'north', true));
  if (!models.length) models.push(wallModel('up', 'north', true));
  return { models, layer: 'cutout', tint: FOLIAGE.vine };
}
/** a picture flat against side `d` of the cell (ladders, vines, lichen) */
function wallModel(d: Dir, tex: string, tint: boolean): Model {
  // a plane hugging the north wall, turned to the wanted wall
  const plane: Elem = { from: [0, 0, 0.8], to: [16, 16, 0.8], faces: { north: { tex, tint, cull: false }, south: { tex, tint, cull: false } } };
  if (d === 'up') return { rx: 90, elems: [{ ...plane, from: [0, 0, 15.2], to: [16, 16, 15.2] }] };
  if (d === 'down') return { rx: 90, elems: [plane] };
  return { ry: YAW[d], elems: [plane] };
}
function multiFace(b: BlockState, tex = 'north'): Shape {
  const bits = num(b, 'multi_face_direction_bits');
  const order: Dir[] = ['down', 'up', 'south', 'west', 'north', 'east'];
  const models = order.filter((_, i) => bits & (1 << i)).map(d => wallModel(d, tex, false));
  return { models: models.length ? models : [wallModel('down', tex, false)], layer: 'cutout' };
}

function rail(b: BlockState): Shape {
  const d = num(b, 'rail_direction');
  const n = bare(b.name);
  const tex = n === 'rail' && d >= 6 ? 'up' : 'down';
  if (d >= 2 && d <= 5) {
    // sloped: rises towards the named side
    const to = ['east', 'west', 'north', 'south'][d - 2];
    const ry = { north: 0, east: 90, south: 180, west: 270 }[to]!;
    const q: QuadDef = { pts: [[0, 16.25, 0], [0, 0.25, 16], [16, 0.25, 16], [16, 16.25, 0]], tex, twoSided: true };
    return { models: [{ ry, quads: [q] }], layer: 'cutout' };
  }
  if (d >= 6) {
    // curves: picture drawn for the south-east turn
    const ry = { 6: 0, 7: 90, 8: 180, 9: 270 }[d] ?? 0;
    return { models: [flat(tex, 1, false, ry)], layer: 'cutout' };
  }
  return { models: [flat(tex, 1, false, d === 1 ? 90 : 0)], layer: 'cutout' };
}

function redstoneWire(b: BlockState): Shape {
  const c = HORIZ.filter(d => str(b, 'redstone_' + d, 'none') !== 'none');
  const tint = redstoneTint(num(b, 'redstone_signal'));
  const ns = c.every(d => d === 'north' || d === 'south'), ew = c.every(d => d === 'east' || d === 'west');
  let m: Model;
  // the line picture runs east to west
  if (c.length && ns) m = flat('north', 0.25, true, 90);
  else if (c.length && ew) m = flat('north', 0.25, true, 0);
  else m = flat('up', 0.25, true);
  const models = [m];
  for (const d of c) if (str(b, 'redstone_' + d) === 'up') models.push(wallModel(d as Dir, 'north', true));
  return { models, layer: 'cutout', tint };
}

function cakeShape(b: BlockState): Shape {
  const bite = num(b, 'bite_counter');
  const x0 = 1 + bite * 2;
  return { models: [{ elems: [box([x0, 0, 1], [15, 8, 15], { tex: { up: 'up', down: 'down', north: 'north', south: 'south', west: bite ? 'west' : 'north', east: 'east' } })] }] };
}
function candles(b: BlockState): Shape {
  const count = num(b, 'candles') + 1;
  const spots: [number, number][][] = [[[7, 6]], [[5, 6], [9, 7]], [[5, 7], [9, 7], [7, 9]], [[5, 5], [9, 5], [5, 8], [8, 8]]];
  const elems = (spots[count - 1] ?? spots[0]).map(([x, z]) => box([x, 0, z], [x + 2, 6, z + 2], { tex: 'north', uv: { north: [0, 8, 2, 14], south: [0, 8, 2, 14], west: [0, 8, 2, 14], east: [0, 8, 2, 14], up: [0, 6, 2, 8], down: [0, 14, 2, 16] } }));
  return { models: [{ elems }], layer: 'cutout' };
}
function cauldron(): Shape {
  const elems = [
    box([0, 3, 0], [2, 16, 16]), box([14, 3, 0], [16, 16, 16]), box([2, 3, 0], [14, 16, 2]), box([2, 3, 14], [14, 16, 16]),
    box([0, 0, 0], [4, 3, 2]), box([0, 0, 2], [2, 3, 4]), box([12, 0, 0], [16, 3, 2]), box([14, 0, 2], [16, 3, 4]),
    box([0, 0, 14], [4, 3, 16]), box([0, 0, 12], [2, 3, 14]), box([12, 0, 14], [16, 3, 16]), box([14, 0, 12], [16, 3, 14]),
    box([2, 3, 2], [14, 4, 14], { tex: 'up' }),
  ];
  return { models: [{ elems }], layer: 'cutout' };
}
function hopper(b: BlockState): Shape {
  const d = facing6(b);
  const elems = [box([0, 10, 0], [16, 16, 16]), box([4, 4, 4], [12, 10, 12])];
  if (d === 'down') elems.push(box([6, 0, 6], [10, 4, 10]));
  else elems.push(box([6, 4, 0], [10, 8, 4]));
  return { models: [{ elems, ry: d === 'down' || d === 'up' ? 0 : YAW[d] }] };
}

function coralFan(b: BlockState, wall: boolean): Shape {
  if (wall) {
    const d = ['west', 'east', 'north', 'south'][num(b, 'coral_direction')] ?? 'north';
    return { models: [{ ry: YAW[OPP[d]], elems: [{ from: [0, 8, 0], to: [16, 8, 16], rot: { axis: 'x', angle: 22.5, origin: [8, 8, 0] }, faces: { up: { tex: 'north', cull: false }, down: { tex: 'north', cull: false } } }] }], layer: 'cutout' };
  }
  return { models: [{ elems: [{ from: [0, 0, 8], to: [16, 8, 8], rot: { axis: 'x', angle: 22.5, origin: [8, 0, 8] }, faces: { north: { tex: 'north', uv: [0, 8, 16, 16] }, south: { tex: 'north', uv: [0, 8, 16, 16] } } }, { from: [8, 0, 0], to: [8, 8, 16], rot: { axis: 'z', angle: 22.5, origin: [8, 0, 8] }, faces: { west: { tex: 'north', uv: [0, 8, 16, 16] }, east: { tex: 'north', uv: [0, 8, 16, 16] } } }] }], layer: 'cutout' };
}

// ---------------------------------------------------------------- the table
const PLANTS = new Set([
  'allium', 'azure_bluet', 'blue_orchid', 'brown_mushroom', 'red_mushroom', 'bush', 'cactus_flower', 'closed_eyeblossom', 'open_eyeblossom', 'cornflower',
  'crimson_fungus', 'warped_fungus', 'crimson_roots', 'warped_roots', 'dandelion', 'golden_dandelion', 'deadbush', 'fern', 'firefly_bush', 'hanging_roots',
  'lily_of_the_valley', 'nether_sprouts', 'orange_tulip', 'pink_tulip', 'red_tulip', 'white_tulip', 'oxeye_daisy', 'poppy', 'red_flower', 'yellow_flower',
  'short_dry_grass', 'tall_dry_grass', 'short_grass', 'tallgrass', 'torchflower', 'wither_rose', 'web', 'reeds', 'sweet_berry_bush', 'seagrass', 'kelp',
  'twisting_vines', 'weeping_vines', 'cave_vines', 'cave_vines_body_with_berries', 'cave_vines_head_with_berries', 'mangrove_propagule', 'small_dripleaf_block',
  'brain_coral', 'bubble_coral', 'fire_coral', 'horn_coral', 'tube_coral', 'dead_brain_coral', 'dead_bubble_coral', 'dead_fire_coral', 'dead_horn_coral', 'dead_tube_coral',
  'pale_hanging_moss', 'pointed_dripstone', 'amethyst_cluster', 'large_amethyst_bud', 'medium_amethyst_bud', 'small_amethyst_bud', 'sapling', 'bamboo_sapling',
  'eyeblossom', 'red_shrub', 'sugar_cane', 'cobweb',
]);
const TALL = new Set(['large_fern', 'lilac', 'peony', 'pitcher_plant', 'rose_bush', 'sunflower', 'tall_grass', 'double_plant']);
const CROPS = new Set(['wheat', 'carrots', 'potatoes', 'beetroot', 'nether_wart', 'torchflower_crop', 'pitcher_crop']);
/** whole cubes you can see through: glass, leaves, spawners */
const SEE_THROUGH = /(^|_)glass$|leaves|spawner|^vault$|scaffolding|copper_grate|^mangrove_roots$|^iron_bars$|^barrier$|^beacon$|^conduit$|_bars$|^honey_block$|^slime$/;
const BLEND = /stained_glass$|^ice$|^frosted_ice$|^brittle_ice$|^slime$|^honey_block$|^portal$|^nether_portal$/;
const INVISIBLE = /^(air|cave_air|void_air|structure_void|barrier|light_block(_\d+)?|light|camera|unknown|allow|deny|border_block|bubble_column|moving_block|piston_arm_collision|sticky_piston_arm_collision|end_gateway|end_portal)$/;

/** Fills in connection states a block was saved without, from the blocks around it. */
export function connect(b: BlockState, ctx: ConnectCtx): BlockState {
  const n = bare(b.name);
  const st = b.states ?? {};
  const set = (k: string, v: StateValue) => { b = { name: b.name, states: { ...(b.states ?? {}), [k]: v } }; };
  if (/_stairs$/.test(n) && !('minecraft:corner' in st)) set('minecraft:corner', stairCorner(b, ctx));
  else if ((/fence$/.test(n) || /pane$/.test(n) || /_bars$/.test(n)) && !('minecraft:connection_north' in st)) {
    const isPane = !/fence$/.test(n);
    for (const d of HORIZ) {
      const v = DVEC[d], o = ctx.nb(v[0], 0, v[2]);
      const on = !!o && (ctx.isFull(o) || (isPane ? /pane$|_bars$|_wall$/.test(bare(o.name)) : /fence|fence_gate/.test(bare(o.name)) && (bare(o.name).includes('nether') === n.includes('nether') || /gate/.test(bare(o.name)))));
      set('minecraft:connection_' + d, on);
    }
  } else if (/_wall$/.test(n) && !('wall_connection_type_north' in st)) {
    const above = ctx.nb(0, 1, 0);
    for (const d of HORIZ) {
      const v = DVEC[d], o = ctx.nb(v[0], 0, v[2]);
      const on = !!o && (ctx.isFull(o) || /_wall$|pane$|_bars$|fence_gate/.test(bare(o.name)));
      set('wall_connection_type_' + d, on ? (above && ctx.isFull(above) ? 'tall' : 'short') : 'none');
    }
  } else if (n === 'redstone_wire' && !('redstone_north' in st)) {
    for (const d of HORIZ) {
      const v = DVEC[d];
      const same = ctx.nb(v[0], 0, v[2]), up = ctx.nb(v[0], 1, v[2]), down = ctx.nb(v[0], -1, v[2]);
      const wire = (o: BlockState | null) => !!o && /redstone|repeater|comparator|lever|button|observer|pressure_plate|daylight_detector|target/.test(bare(o.name));
      set('redstone_' + d, wire(up) ? 'up' : wire(same) || (down && bare(down.name) === 'redstone_wire') ? 'side' : 'none');
    }
  }
  if (/^(flowing_)?(water|lava)$/.test(n)) {
    const a = ctx.nb(0, 1, 0);
    if (a && bare(a.name).replace('flowing_', '') === n.replace('flowing_', '')) set('~liquid_above', true);
  }
  return b;
}

/** The shape of one block state. Unknown blocks are whole cubes. */
export function shapeOf(b: BlockState): Shape {
  const n = bare(b.name);
  const variant = variantPicker(b);
  const s = baseShape(b, n);
  s.variant ??= variant;
  return s;
}

function baseShape(b: BlockState, n: string): Shape {
  if (INVISIBLE.test(n)) return { models: [], invisible: true };
  if (/^(flowing_)?water$/.test(n)) return liquid(b, 'water');
  if (/^(flowing_)?lava$/.test(n)) return liquid(b, 'lava');
  if (n.endsWith('_stairs')) return stairs(b);
  if (n.endsWith('_slab') || n.endsWith('double_slab') || /^double_.*slab/.test(n)) return slab(b);
  if (n.endsWith('_fence_gate') || n === 'fence_gate') return fenceGate(b);
  if (n.endsWith('_fence') || n === 'fence') return fence(b);
  if (n.endsWith('pane') || n.endsWith('_bars')) return pane(b);
  if (n.endsWith('_wall') && !n.endsWith('_sign') && !n.includes('banner')) return wall(b);
  if (n.endsWith('_door') || n === 'wooden_door') return door(b);
  if (n.endsWith('trapdoor')) return trapdoor(b);
  if (/torch$/.test(n) || /^colored_torch/.test(n)) return torch(b);
  if (/lantern$/.test(n) && n !== 'sea_lantern') return lantern(b);
  if (/chain$/.test(n)) return chain(b);
  if (n === 'end_rod') return rod(b, true);
  if (n.endsWith('lightning_rod')) return lightningRod(b);
  if (n.endsWith('_button')) return button(b);
  if (n.endsWith('pressure_plate')) return plate(b);
  if (n.endsWith('carpet') && n !== 'pale_moss_carpet') return { models: [{ elems: [box([0, 0, 0], [16, 1, 16])] }] };
  if (n === 'pale_moss_carpet') return { models: [{ elems: [box([0, 0, 0], [16, 1, 16])] }], layer: 'cutout' };
  if (n === 'snow_layer') return snowLayer(b);
  if (TALL.has(n)) return tallPlant(b, GRASSY.has(n));
  if (CROPS.has(n)) return { models: [{ elems: crop('north', false, n === 'pitcher_crop' ? 16 : 16) }], layer: 'cutout' };
  if (n === 'melon_stem' || n === 'pumpkin_stem') {
    const age = num(b, 'growth');
    return { models: [{ elems: cross('north', { tint: true, h: Math.min(16, (age + 1) * 2) }) }], layer: 'cutout', tint: stemTint(age) };
  }
  if (PLANTS.has(n) || n.endsWith('_sapling') || n.endsWith('_mushroom') && !n.endsWith('_block') || n.endsWith('_roots') && n !== 'mangrove_roots' || n.endsWith('_fungus') || n.endsWith('_tulip')) {
    const tint = GRASSY.has(n);
    if (/amethyst|bud$/.test(n)) {
      const d = str(b, 'minecraft:block_face', 'up');
      return { models: [{ elems: cross('north', { h: n.startsWith('small') ? 6 : n.startsWith('medium') ? 8 : n.startsWith('large') ? 10 : 14 }), ...point(d) }], layer: 'cutout' };
    }
    return { models: [{ elems: cross('north', { tint }) }], layer: 'cutout', tint: tint ? TINT.grass : undefined };
  }
  if (/coral_wall_fan$/.test(n)) return coralFan(b, true);
  if (/coral_fan$/.test(n)) return coralFan(b, false);
  if (n === 'waterlily' || n === 'lily_pad') return { models: [flat('up', 0.25, true)], layer: 'cutout' };
  if (n === 'frog_spawn') return { models: [flat('up', 0.25)], layer: 'cutout' };
  if (n === 'pink_petals' || n === 'wildflowers' || n === 'leaf_litter') return { models: [flat('up', 0.25, n === 'leaf_litter', YAW[cardinal(b)] ?? 0)], layer: 'cutout', tint: n === 'leaf_litter' ? TINT.dryFoliage : undefined };
  if (/rail$/.test(n)) return rail(b);
  if (n === 'redstone_wire') return redstoneWire(b);
  if (n === 'ladder') return { models: [wallModel(OPP[facing6(b)] as Dir, 'north', false)], layer: 'cutout' };
  if (n === 'vine') return vine(b);
  if (n === 'glow_lichen' || n === 'sculk_vein' || n === 'resin_clump') return multiFace(b);
  if (/^(oak|spruce|birch|jungle|acacia|dark_oak|mangrove|cherry|pale_oak|azalea|azalea_leaves_flowered|flowering_azalea)?_?leaves2?$/.test(n) || n.endsWith('_leaves') || n === 'azalea_leaves_flowered') {
    const tint = FOLIAGE[n];
    return { models: [{ elems: [cube({ tint: tint !== undefined })] }], layer: 'cutout', tint };
  }
  if (n === 'grass_block' || n === 'grass') {
    // the top is grey in the pack and takes the grass colour; the sides use the inventory picture, which has it baked in
    const e = cube({ tex: { up: 'up', down: 'down', north: '#grass_carried', south: '#grass_carried', west: '#grass_carried', east: '#grass_carried' } });
    e.faces.up!.tint = true;
    return { models: [{ elems: [e] }], full: true, tint: TINT.grass };
  }
  if (n === 'farmland' || n === 'grass_path' || n === 'dirt_path') return { models: [{ elems: [box([0, 0, 0], [16, 15, 16])] }] };
  if (n === 'cactus') return { models: [{ elems: [box([1, 0, 1], [15, 16, 15], { faces: ['north', 'south', 'west', 'east'] }), box([0, 0, 0], [16, 16, 16], { faces: ['up', 'down'] })] }], layer: 'cutout' };
  if (n === 'cake' || /candle_cake$/.test(n)) return cakeShape(b);
  if (/candle$/.test(n)) return candles(b);
  if (n === 'cauldron' || n === 'lava_cauldron') return cauldron();
  if (n === 'hopper') return hopper(b);
  if (n === 'enchanting_table') return { models: [{ elems: [box([0, 0, 0], [16, 12, 16])] }] };
  if (n === 'end_portal_frame') return { models: [{ elems: [box([0, 0, 0], [16, 13, 16])], ry: (YAW[cardinal(b)] + 180) % 360 }] };
  if (n === 'daylight_detector' || n === 'daylight_detector_inverted') return { models: [{ elems: [box([0, 0, 0], [16, 6, 16])] }] };
  if (n === 'stonecutter_block') return { models: [{ elems: [box([0, 0, 0], [16, 9, 16])] }] };
  if (/campfire$/.test(n)) return { models: [{ elems: [box([0, 0, 0], [16, 7, 16])] }] };
  if (/chest$/.test(n) && !n.includes('copper_golem')) {
    const e = box([1, 0, 1], [15, 14, 15], { tex: OWN });
    return { models: [{ elems: [e], ry: (YAW[cardinal(b)] + 180) % 360 }] };
  }
  if (n === 'bed' || n.endsWith('_bed')) return { models: [{ elems: [box([0, 0, 0], [16, 9, 16])] }] };
  if (n === 'sea_pickle') return { models: [{ elems: [box([6, 0, 6], [10, 6, 10])] }], layer: 'cutout' };
  if (n === 'turtle_egg') return { models: [{ elems: [box([5, 0, 4], [9, 7, 8])] }] };
  if (n === 'bamboo') {
    const t = str(b, 'bamboo_stalk_thickness', 'thin') === 'thick' ? 3 : 2;
    const a = 8 - t / 2;
    return { models: [{ elems: [box([a, 0, a], [a + t, 16, a + t], { tex: { up: 'up', down: 'down', north: 'north', south: 'north', west: 'north', east: 'north' } })] }], layer: 'cutout' };
  }
  if (n === 'big_dripleaf') {
    if (bool(b, 'big_dripleaf_head')) return { models: [{ elems: [box([0, 15, 0], [16, 15, 16], { faces: ['up', 'down'] })], ry: YAW[cardinal(b)] ?? 0 }], layer: 'cutout' };
    return { models: [{ elems: cross('north') }], layer: 'cutout' };
  }
  if (n === 'brewing_stand') return { models: [{ elems: [box([7, 0, 7], [9, 14, 9]), ...cross('north')] }], layer: 'cutout' };
  if (n === 'anvil' || n.endsWith('_anvil')) return { models: [{ elems: [box([2, 0, 2], [14, 4, 14]), box([4, 4, 3], [12, 5, 13]), box([6, 5, 4], [10, 10, 12]), box([3, 10, 0], [13, 16, 16])], ry: YAW[cardinal(b)] ?? 0 }] };
  if (n === 'lectern') return { models: [{ elems: [box([0, 0, 0], [16, 2, 16]), box([4, 2, 4], [12, 13, 12]), box([0, 12, 0], [16, 16, 16])] }] };
  if (n === 'composter') return { models: [{ elems: [box([0, 0, 0], [16, 2, 16]), box([0, 2, 0], [2, 16, 16]), box([14, 2, 0], [16, 16, 16]), box([2, 2, 0], [14, 16, 2]), box([2, 2, 14], [14, 16, 16])] }] };
  if (n === 'scaffolding') return { models: [{ elems: [cube()] }], layer: 'cutout' };
  if (/(wall_sign|wall_banner)$/.test(n)) return { models: [{ elems: [box([0, 4.5, 14], [16, 12.5, 16])], ry: YAW[facing6(b)] ?? 0 }] };
  if (/(standing_sign|standing_banner)$/.test(n)) return { models: [{ elems: [box([0, 7, 7], [16, 15, 9]), box([7, 0, 7], [9, 7, 9])] }] };
  if (/hanging_sign$/.test(n)) return { models: [{ elems: [box([1, 0, 7], [15, 10, 9])] }] };
  if (/(skull|_head)$/.test(n)) return { models: [{ elems: [box([4, 0, 4], [12, 8, 12])] }] };
  if (n === 'flower_pot') return { models: [{ elems: [box([5, 0, 5], [11, 6, 11])] }] };
  if (n === 'decorated_pot') return { models: [{ elems: [box([1, 0, 1], [15, 16, 15])] }] };
  if (n === 'bell') return { models: [{ elems: [box([5, 4, 5], [11, 11, 11]), box([4, 4, 4], [12, 6, 12])] }] };
  if (n === 'conduit' || n === 'heavy_core') return { models: [{ elems: [box([5, 5, 5], [11, 11, 11])] }] };
  if (n === 'dragon_egg') return { models: [{ elems: [box([1, 0, 1], [15, 16, 15])] }] };
  if (n === 'chorus_plant') {
    const models: Model[] = [{ elems: [box([4, 4, 4], [12, 12, 12])] }];
    for (const d of [...HORIZ, 'up', 'down']) if (bool(b, 'minecraft:connection_' + d)) models.push({ ...point(d === 'down' ? 'down' : d), elems: [box([4, 12, 4], [12, 16, 12])] });
    return { models, layer: 'cutout' };
  }
  if (n === 'tripwire_hook') return { models: [{ elems: [box([7, 2, 14], [9, 10, 16])], ry: YAW[DIRECTION4[num(b, 'direction')]] ?? 0 }] };
  if (n === 'trip_wire' || n === 'tripWire') return { models: [flat('up', 1)], layer: 'cutout' };
  if (n === 'lever') {
    const d = str(b, 'lever_direction', 'up_north_south');
    const on = d.startsWith('up') ? 'up' : d.startsWith('down') ? 'down' : d;
    return { models: [{ elems: [box([5, 0, 4], [11, 3, 12]), box([7, 1, 7], [9, 11, 9])], ...point(on) }], layer: 'cutout' };
  }
  if (n === 'unpowered_repeater' || n === 'powered_repeater' || n === 'unpowered_comparator' || n === 'powered_comparator')
    return { models: [{ elems: [box([0, 0, 0], [16, 2, 16])], ry: (YAW[cardinal(b)] + 180) % 360 }] };
  if (n === 'cocoa') return { models: [{ elems: [box([6, 7, 11], [10, 12, 15])], ry: YAW[DIRECTION4[num(b, 'direction')]] ?? 0 }], layer: 'cutout' };
  if (n === 'pitcher_plant') return tallPlant(b, false);
  if (n === 'sniffer_egg') return { models: [{ elems: [box([1, 0, 2], [15, 16, 14])] }] };
  if (n === 'dried_ghast') return { models: [{ elems: [box([3, 0, 3], [13, 10, 13])] }] };
  if (n === 'copper_golem_statue' || n.endsWith('copper_golem_statue')) return { models: [{ elems: [box([4, 0, 4], [12, 14, 12])] }] };
  if (/shelf$/.test(n)) return { models: [{ elems: [box([0, 0, 11], [16, 16, 16])], ry: (YAW[cardinal(b)] + 180) % 360 }] };

  // whole cubes that turn
  if ('pillar_axis' in (b.states ?? {})) return pillar(b);
  if (n === 'observer') return frontCube(str(b, 'minecraft:facing_direction', 'south'), 'north');
  if (n === 'piston' || n === 'sticky_piston') return frontCube((FACING6_PISTON)[num(b, 'facing_direction', 1)] ?? 'up', 'up');
  if (n === 'dispenser' || n === 'dropper') return dispenser(b);
  if (n === 'barrel') return frontCube(facing6(b), 'north');
  if (/glazed_terracotta$/.test(n)) {
    const d = facing6(b);
    return { models: [{ elems: [cube()], ry: { north: 0, east: 90, south: 180, west: 270 }[d] ?? 0 }], full: true };
  }
  if (b.states && 'minecraft:cardinal_direction' in b.states) return frontCube(cardinal(b), 'south');
  if (b.states && 'facing_direction' in b.states && /command_block|jigsaw|crafter/.test(n)) return frontCube(facing6(b), 'up');

  // plain whole cubes
  const layer = BLEND.test(n) ? 'blend' : SEE_THROUGH.test(n) ? 'cutout' : undefined;
  return { models: [{ elems: [cube()] }], full: !layer, layer, cullSame: !!layer && !/leaves/.test(n) };
}
