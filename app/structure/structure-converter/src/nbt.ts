// The NBT code is in the shared core (structure-editor/core/nbt.ts); this adds text-component helpers.
export * from '../../structure-editor/core/nbt.ts';

/** Convert Minecraft JSON/NBT text components to plain text. */
export function plainText(x: any): string {
  if (x === undefined || x === null) return '';
  if (typeof x === 'string') {
    const s = x.trim();
    if (s.startsWith('{') || s.startsWith('[') || s.startsWith('"')) {
      try { return plainText(JSON.parse(s)); } catch { /* plain string */ }
    }
    return x;
  }
  if (Array.isArray(x)) return x.map(plainText).join('');
  if (typeof x === 'object') {
    let out = x.text ?? x[''] ?? '';
    if (!out && x.translate) out = x.fallback ?? x.translate;
    if (x.extra) out += plainText(x.extra);
    return String(out);
  }
  return String(x);
}
