// Item stacks inside containers, item frames and lecterns.
import { T, clean, plainText, type Comp } from './nbt.ts';
import { javaItemToBedrock as lookupJavaItem, bedrockItemToJava as lookupBedrockItem, ENCHANTS } from './tables.ts';
import type { Report } from './report.ts';

const HANDLED_COMPONENTS = new Set(['minecraft:custom_name', 'minecraft:damage', 'minecraft:enchantments',
  'minecraft:stored_enchantments', 'minecraft:container', 'minecraft:item_name', 'minecraft:rarity']);

function enchantList(c: any): [string, number][] {
  if (!c) return [];
  const levels = c.levels ?? c; // 1.20.5-1.21.4: {levels:{...}}, 1.21.5+: {...}
  return Object.entries(levels).filter(([, v]) => typeof v === 'number') as [string, number][];
}

/** Java item stack (simplified NBT) -> Bedrock item compound. */
export function javaItemToBedrock(item: any, report: Report, slot = true): Comp | undefined {
  if (!item?.id) return undefined;
  const m = lookupJavaItem(item.id);
  if (!m) { report.warn(`Item ${item.id} has no Bedrock equivalent, left out`); return undefined; }
  const comps = item.components ?? {};
  const tag: Comp = {};
  const name = comps['minecraft:custom_name'];
  if (name !== undefined) tag.display = T.comp({ Name: T.string(plainText(name)) });
  if (typeof comps['minecraft:damage'] === 'number') tag.Damage = T.int(comps['minecraft:damage']);
  const ench = [...enchantList(comps['minecraft:enchantments']), ...enchantList(comps['minecraft:stored_enchantments'])];
  const enchOut: Comp[] = [];
  for (const [id, lvl] of ench) {
    const n = ENCHANTS.indexOf(id.replace(/^minecraft:/, ''));
    if (n < 0) report.warn(`Enchantment ${id} has no Bedrock id, left out`);
    else enchOut.push({ id: T.short(n), lvl: T.short(lvl) });
  }
  if (enchOut.length) tag.ench = T.comps(enchOut);
  const inner = comps['minecraft:container'];
  if (Array.isArray(inner)) {
    const items = inner.map((e: any) => {
      const it = javaItemToBedrock({ ...e.item }, report, false);
      if (it) it.Slot = T.byte(e.slot ?? 0);
      return it;
    }).filter(Boolean) as Comp[];
    if (items.length) tag.Items = T.comps(items);
  }
  for (const k of Object.keys(comps)) if (!HANDLED_COMPONENTS.has(k)) report.warn(`Item data ${k} isn't converted yet`);
  return clean({
    Slot: slot ? T.byte(item.Slot ?? 0) : undefined,
    Name: T.string(m.name),
    Count: T.byte(Math.min(item.count ?? item.Count ?? 1, 127)),
    Damage: T.short(m.damage),
    WasPickedUp: T.byte(0),
    tag: Object.keys(tag).length ? T.comp(tag) : undefined,
  });
}

/** Bedrock item compound (simplified NBT) -> Java item stack. */
export function bedrockItemToJava(item: any, report: Report, slot = true): Comp | undefined {
  if (!item?.Name || item.Name === 'minecraft:air') return undefined;
  const id = lookupBedrockItem(item.Name, item.Damage ?? 0);
  if (!id) { report.warn(`Item ${item.Name} has no Java equivalent, left out`); return undefined; }
  const comps: Comp = {};
  const tag = item.tag ?? {};
  if (tag.display?.Name) comps['minecraft:custom_name'] = T.string(tag.display.Name);
  if (typeof tag.Damage === 'number' && tag.Damage > 0) comps['minecraft:damage'] = T.int(tag.Damage);
  if (Array.isArray(tag.ench) && tag.ench.length) {
    const levels: Comp = {};
    for (const e of tag.ench) {
      const n = ENCHANTS[e.id];
      if (n) levels['minecraft:' + n] = T.int(e.lvl);
      else report.warn(`Bedrock enchantment id ${e.id} is unknown, left out`);
    }
    const key = id === 'minecraft:enchanted_book' ? 'minecraft:stored_enchantments' : 'minecraft:enchantments';
    comps[key] = T.comp(levels);
  }
  if (Array.isArray(tag.Items) && tag.Items.length) {
    const inner = tag.Items.map((it: any) => {
      const j = bedrockItemToJava(it, report, false);
      return j && { slot: T.int(it.Slot ?? 0), item: T.comp(j) };
    }).filter(Boolean) as Comp[];
    if (inner.length) comps['minecraft:container'] = T.comps(inner);
  }
  return clean({
    Slot: slot ? T.byte(item.Slot ?? 0) : undefined,
    id: T.string(id),
    count: T.int(item.Count ?? 1),
    components: Object.keys(comps).length ? T.comp(comps) : undefined,
  });
}

export const itemsToBedrock = (items: any[] | undefined, r: Report) =>
  (items ?? []).map(i => javaItemToBedrock(i, r)).filter(Boolean) as Comp[];
export const itemsToJava = (items: any[] | undefined, r: Report) =>
  (items ?? []).map(i => bedrockItemToJava(i, r)).filter(Boolean) as Comp[];
