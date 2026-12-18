// Small placement helpers: set the states that follow plainly from where you click
// (log axis, top or bottom half), and turn a block with one key.
import type { BBlock, BStates } from '../../core/index.ts';
import type { BlockTable, StateValue } from './blocktable.ts';

export type Face = 'down' | 'up' | 'north' | 'south' | 'west' | 'east';

/**
 * States that follow from the side you clicked. `fracY` is how high on the clicked block's side the
 * mouse was (0 bottom, 1 top). Only states the block already has are changed.
 */
export function placementStates(b: BBlock, face: Face | null, fracY: number): BBlock {
  if (!face) return b;
  const st: BStates = { ...b.states };
  const has = (k: string) => k in st;
  if (has('pillar_axis')) st.pillar_axis = face === 'up' || face === 'down' ? 'y' : face === 'north' || face === 'south' ? 'z' : 'x';
  const top = face === 'down' ? true : face === 'up' ? false : fracY > 0.5;
  if (has('minecraft:vertical_half')) st['minecraft:vertical_half'] = top ? 'top' : 'bottom';
  if (has('upside_down_bit')) st.upside_down_bit = top;
  if (has('top_slot_bit')) st.top_slot_bit = top;
  if (has('minecraft:block_face')) st['minecraft:block_face'] = face;
  return { name: b.name, states: st };
}

/** States the game and the renderer work out from the blocks around, so the editor leaves them out:
 * stairs take their corner shape from neighbouring stairs. */
export function withoutDerived(b: BBlock): BBlock {
  if (!/_stairs$/.test(b.name) || !('minecraft:corner' in (b.states ?? {}))) return b;
  const { ['minecraft:corner']: _, ...rest } = b.states;
  return { name: b.name, states: rest };
}

/** Direction states, in the order the turn key looks for them. */
const TURN_KEYS = [
  'minecraft:cardinal_direction', 'weirdo_direction', 'direction', 'minecraft:facing_direction', 'facing_direction',
  'ground_sign_direction', 'pillar_axis', 'rail_direction', 'torch_facing_direction', 'lever_direction', 'orientation',
  'minecraft:block_face', 'coral_direction', 'hanging',
];
/** Clockwise order seen from above, for the states that use these words or numbers. */
const CLOCKWISE: Record<string, StateValue[]> = {
  'minecraft:cardinal_direction': ['north', 'east', 'south', 'west'],
  weirdo_direction: [3, 0, 2, 1], // north, east, south, west
  direction: [2, 3, 0, 1], // north, east, south, west
};

/** The state the turn key changes for this block, if any. */
export function turnKey(b: BBlock): string | undefined {
  return TURN_KEYS.find(k => k in (b.states ?? {}));
}

/** Next value of the block's direction state (clockwise where the order is known). */
export function turn(b: BBlock, table: BlockTable, back = false): BBlock {
  const k = turnKey(b);
  if (!k) return b;
  const cur = b.states[k];
  let order = CLOCKWISE[k];
  const allowed = table.options(b.name, k, cur);
  if (order) order = order.filter(v => allowed.length === 0 || allowed.includes(v));
  if (!order || !order.length) order = allowed;
  if (!order.length) return b;
  const i = order.indexOf(cur);
  const next = order[((i < 0 ? 0 : i) + (back ? order.length - 1 : 1)) % order.length];
  return { name: b.name, states: { ...b.states, [k]: next } };
}
