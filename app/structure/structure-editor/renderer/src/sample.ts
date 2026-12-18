// A small made-up scene that uses many block shapes, for trying the renderer without a structure file.
import type { RenderStructure } from './mesher.ts';
import type { BlockState, StateValue } from './shapes.ts';

export function sampleScene(): RenderStructure & { set(x: number, y: number, z: number, name: string, states?: Record<string, StateValue>, layer?: number): void } {
  const size: [number, number, number] = [24, 14, 24];
  const n = size[0] * size[1] * size[2];
  const layers = [new Int32Array(n).fill(-1), new Int32Array(n).fill(-1)];
  const palette: BlockState[] = [];
  const keys = new Map<string, number>();
  const id = (name: string, states: Record<string, StateValue> = {}) => {
    const k = name + JSON.stringify(states);
    let i = keys.get(k);
    if (i === undefined) { i = palette.length; palette.push({ name: 'minecraft:' + name, states }); keys.set(k, i); }
    return i;
  };
  const set = (x: number, y: number, z: number, name: string, states?: Record<string, StateValue>, layer = 0) => {
    if (x < 0 || y < 0 || z < 0 || x >= size[0] || y >= size[1] || z >= size[2]) return;
    layers[layer][(x * size[1] + y) * size[2] + z] = name === 'air' ? -1 : id(name, states);
  };
  const fill = (x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, name: string, states?: Record<string, StateValue>) => {
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) set(x, y, z, name, states);
  };

  // ground
  fill(0, 0, 0, 23, 0, 23, 'dirt');
  fill(0, 1, 0, 23, 1, 23, 'grass_block');
  // pond
  fill(15, 1, 15, 21, 1, 21, 'water', { liquid_depth: 0 });
  fill(15, 0, 15, 21, 0, 21, 'sand');
  set(17, 2, 17, 'waterlily'); set(19, 2, 19, 'waterlily');
  set(15, 1, 18, 'oak_stairs', { weirdo_direction: 1, upside_down_bit: false });
  set(15, 1, 18, 'water', { liquid_depth: 0 }, 1);

  // house: cobblestone floor, plank walls, log corners
  fill(3, 1, 3, 11, 1, 10, 'cobblestone');
  fill(3, 2, 3, 11, 5, 10, 'oak_planks');
  fill(4, 2, 4, 10, 5, 9, 'air');
  for (const [x, z] of [[3, 3], [11, 3], [3, 10], [11, 10]]) fill(x, 2, z, x, 5, z, 'oak_log', { pillar_axis: 'y' });
  fill(4, 5, 3, 10, 5, 3, 'oak_log', { pillar_axis: 'x' });
  fill(4, 5, 10, 10, 5, 10, 'oak_log', { pillar_axis: 'x' });
  // door on the south wall (z = 10), facing south: Bedrock cardinal west = Java south
  set(7, 2, 10, 'wooden_door', { 'minecraft:cardinal_direction': 'west', upper_block_bit: false, open_bit: false, door_hinge_bit: false });
  set(7, 3, 10, 'wooden_door', { 'minecraft:cardinal_direction': 'west', upper_block_bit: true, open_bit: false, door_hinge_bit: false });
  // windows
  const pane = { 'minecraft:connection_east': true, 'minecraft:connection_west': true, 'minecraft:connection_north': false, 'minecraft:connection_south': false };
  set(5, 3, 10, 'glass_pane', pane); set(9, 3, 10, 'glass_pane', pane);
  set(3, 3, 6, 'glass', {}); set(3, 3, 7, 'glass', {});
  set(11, 3, 6, 'light_blue_stained_glass', {});
  // roof of stairs, ridge of slabs
  for (let i = 0; i < 4; i++) {
    for (let x = 2; x <= 12; x++) {
      set(x, 6 + i, 2 + i, 'spruce_stairs', { weirdo_direction: 2, upside_down_bit: false });
      set(x, 6 + i, 11 - i, 'spruce_stairs', { weirdo_direction: 3, upside_down_bit: false });
    }
  }
  fill(2, 9, 6, 12, 9, 7, 'spruce_slab', { 'minecraft:vertical_half': 'bottom' });
  for (let i = 0; i < 3; i++) for (const x of [3, 11]) fill(x, 6 + i, 3 + i, x, 6 + i, 10 - i, 'oak_planks');
  // inside
  set(4, 2, 4, 'crafting_table'); set(5, 2, 4, 'furnace', { 'minecraft:cardinal_direction': 'south' });
  set(6, 2, 4, 'chest', { 'minecraft:cardinal_direction': 'south' });
  set(10, 4, 5, 'lantern', { hanging: true });
  set(4, 4, 9, 'torch', { torch_facing_direction: 'south' });

  // path, fence and gate
  for (let z = 11; z <= 23; z++) set(7, 1, z, 'grass_path');
  const fence = (x: number, z: number, e: boolean, w: boolean, nn: boolean, s: boolean) =>
    set(x, 2, z, 'oak_fence', { 'minecraft:connection_east': e, 'minecraft:connection_west': w, 'minecraft:connection_north': nn, 'minecraft:connection_south': s });
  for (let x = 1; x <= 13; x++) if (x !== 7) fence(x, 13, x < 13 && x !== 6, x > 1 && x !== 8, false, false);
  set(7, 2, 13, 'fence_gate', { 'minecraft:cardinal_direction': 'south', open_bit: false, in_wall_bit: false });
  set(1, 3, 13, 'torch', { torch_facing_direction: 'top' });
  set(13, 3, 13, 'lantern', { hanging: false });

  // tree
  fill(18, 2, 5, 18, 6, 5, 'oak_log', { pillar_axis: 'y' });
  fill(16, 6, 3, 20, 7, 7, 'oak_leaves', { persistent_bit: true });
  fill(17, 8, 4, 19, 8, 6, 'oak_leaves', { persistent_bit: true });
  set(18, 6, 5, 'oak_log', { pillar_axis: 'y' });

  // plants
  const flowers = ['poppy', 'dandelion', 'blue_orchid', 'oxeye_daisy', 'cornflower', 'short_grass', 'fern', 'oak_sapling'];
  flowers.forEach((f, i) => set(13 + (i % 4), 2, 9 + Math.floor(i / 4), f));
  set(21, 2, 10, 'tall_grass', { upper_block_bit: false }); set(21, 3, 10, 'tall_grass', { upper_block_bit: true });
  set(22, 2, 10, 'rose_bush', { upper_block_bit: false }); set(22, 3, 10, 'rose_bush', { upper_block_bit: true });
  fill(1, 1, 16, 4, 1, 19, 'farmland', { moisturized_amount: 7 });
  for (let x = 1; x <= 4; x++) for (let z = 16; z <= 19; z++) set(x, 2, z, 'wheat', { growth: (x + z) % 8 });

  // steps up to a block on all four sides; the corners are worked out from the neighbours, as in the game
  set(10, 2, 16, 'stone_bricks');
  for (let x = 9; x <= 11; x++) {
    set(x, 2, 15, 'stone_brick_stairs', { weirdo_direction: 2, upside_down_bit: false });
    set(x, 2, 17, 'stone_brick_stairs', { weirdo_direction: 3, upside_down_bit: false });
  }
  set(9, 2, 16, 'stone_brick_stairs', { weirdo_direction: 0, upside_down_bit: false });
  set(11, 2, 16, 'stone_brick_stairs', { weirdo_direction: 1, upside_down_bit: false });
  set(10, 2, 19, 'cobblestone_wall', { wall_connection_type_east: 'short', wall_connection_type_west: 'none', wall_connection_type_north: 'none', wall_connection_type_south: 'none', wall_post_bit: true });
  set(11, 2, 19, 'cobblestone_wall', { wall_connection_type_east: 'short', wall_connection_type_west: 'short', wall_connection_type_north: 'none', wall_connection_type_south: 'none', wall_post_bit: false });
  set(12, 2, 19, 'cobblestone_wall', { wall_connection_type_east: 'none', wall_connection_type_west: 'short', wall_connection_type_north: 'none', wall_connection_type_south: 'none', wall_post_bit: true });
  set(10, 2, 21, 'trapdoor', { direction: 0, open_bit: true, upside_down_bit: false });
  set(11, 2, 21, 'trapdoor', { direction: 0, open_bit: false, upside_down_bit: false });
  set(12, 2, 21, 'white_carpet');
  set(13, 2, 21, 'anvil', { 'minecraft:cardinal_direction': 'north' });
  set(13, 2, 19, 'cauldron'); set(13, 2, 17, 'cake', { bite_counter: 2 });
  set(1, 2, 21, 'rail', { rail_direction: 0 }); set(1, 2, 22, 'rail', { rail_direction: 0 });
  set(2, 2, 21, 'redstone_wire', { redstone_signal: 15 }); set(3, 2, 21, 'redstone_wire', { redstone_signal: 7 });
  set(4, 2, 21, 'redstone_torch', { torch_facing_direction: 'top' });
  set(1, 2, 2, 'stone_button', { facing_direction: 1 });
  set(1, 2, 3, 'snow_layer', { height: 3 });
  set(14, 2, 2, 'chain', { pillar_axis: 'y' }); set(14, 3, 2, 'chain', { pillar_axis: 'y' }); set(14, 4, 2, 'lantern', { hanging: false });
  set(16, 2, 13, 'oak_slab', { 'minecraft:vertical_half': 'top' });
  set(17, 2, 13, 'oak_slab', { 'minecraft:vertical_half': 'bottom' });
  set(18, 2, 13, 'oak_double_slab', {});
  set(19, 2, 13, 'end_rod', { facing_direction: 1 });
  set(20, 2, 13, 'ladder', { facing_direction: 2 }); set(20, 2, 14, 'stone');
  set(22, 2, 13, 'glass_pane', { 'minecraft:connection_north': true, 'minecraft:connection_south': true, 'minecraft:connection_east': false, 'minecraft:connection_west': false });
  return { size, palette, layers, set };
}
