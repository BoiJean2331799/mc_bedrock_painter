// Reads the user's own vanilla resource pack and builds the texture sheet. The files the sheet
// actually used (blocks.json, terrain_texture.json and the block pictures) are remembered in this
// browser, so the pack only has to be chosen once. Nothing is uploaded and nothing Mojang made is
// bundled with the page.
import { ResourcePack, type FileMap } from '../../renderer/src/pack.ts';
import { readZip } from '../../renderer/src/zip.ts';
import { buildAtlas } from '../../renderer/src/atlas.ts';
import { BlockBook } from '../../renderer/src/blocks.ts';
import { store } from './store.ts';

const KEY = 'pack';
interface Saved { files: [string, Uint8Array][]; savedAt: string; roots: string[] }

/** Wraps each file so the bytes that get read are kept. */
function recording(files: FileMap, sink: Map<string, Uint8Array>): FileMap {
  const out: FileMap = new Map();
  for (const [p, read] of files) out.set(p, async () => { const b = await read(); sink.set(p, b); return b; });
  return out;
}

export async function filesFromZip(bytes: Uint8Array): Promise<FileMap> {
  const files: FileMap = new Map();
  for (const e of readZip(bytes)) files.set(e.path, () => e.read());
  return files;
}

export async function filesFromBrowser(list: Iterable<File>): Promise<FileMap> {
  const files: FileMap = new Map();
  for (const f of list) {
    const path = ((f as any).webkitRelativePath || f.name).replace(/\\/g, '/');
    if (/\.(zip|mcpack)$/i.test(path)) {
      const prefix = path.replace(/\.(zip|mcpack)$/i, '') + '/';
      for (const e of readZip(new Uint8Array(await f.arrayBuffer()))) files.set(prefix + e.path, () => e.read());
    } else if (/\.(json|png|tga|jpe?g)$/i.test(path)) files.set(path, async () => new Uint8Array(await f.arrayBuffer()));
  }
  return files;
}

export interface Loaded { book: BlockBook; textures: number; seconds: number; remembered: boolean }

/** Build the texture book from pack files and remember the files it used. */
export async function loadPack(files: FileMap, onProgress: (f: number) => void, remember = true): Promise<Loaded> {
  const t0 = performance.now();
  const used = new Map<string, Uint8Array>();
  const pack = await ResourcePack.fromFiles(recording(files, used));
  if (!pack.blocks.size) throw new Error('No blocks.json was found. Choose the vanilla resource pack (the folder or zip with blocks.json in it).');
  const atlas = await buildAtlas(pack, [], { onProgress: (d, t) => onProgress(d / Math.max(1, t)) });
  let remembered = false;
  if (remember) {
    try {
      await store.set(KEY, { files: [...used], savedAt: new Date().toISOString(), roots: pack.roots } satisfies Saved);
      remembered = true;
    } catch { /* storage full or blocked: the pack still works for this visit */ }
  }
  return { book: new BlockBook(pack, atlas), textures: atlas.tiles.size, seconds: (performance.now() - t0) / 1000, remembered };
}

/** The pack remembered from an earlier visit, if any. */
export async function rememberedPack(onProgress: (f: number) => void): Promise<Loaded | null> {
  const saved = await store.get<Saved>(KEY);
  if (!saved?.files?.length) return null;
  const files: FileMap = new Map();
  for (const [p, b] of saved.files) files.set(p, async () => b);
  return loadPack(files, onProgress, false).then(l => ({ ...l, remembered: true }));
}

export const forgetPack = () => store.del(KEY);
