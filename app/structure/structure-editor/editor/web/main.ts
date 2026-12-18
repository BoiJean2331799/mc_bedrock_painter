// The structure editor page: wires the 3D view, the block list, the tools, undo, layers and autosave together.
import './boot-data.ts'; // must come first: the core's tables
import { DATA, javaToBedrock, emptyMcStructure, type BBlock, type Vec3 } from '../../core/index.ts';
import { EditDoc, blockKey, clampSize, isAir, type Box, type Clip } from '../src/doc.ts';
import { transformClip, turnBack, clipBlocks, type ClipOp } from '../src/clip.ts';
import { BlockTable, readBlockListFile, labelOf, type BlockInfo } from '../src/blocktable.ts';
import { placementStates, turn, turnKey, withoutDerived } from '../src/orient.ts';
import { Viewport, isTyping, type Aim } from './viewport.ts';
import { filesFromBrowser, filesFromZip, loadPack, rememberedPack, forgetPack } from './packs.ts';
import { drawIcon } from './icons.ts';
import { store } from './store.ts';
import { zipSync } from 'fflate';
import { openJava, saveJava, looksJava, javaNameOf, readConverterJson, type CustomMap, type Sidecar } from '../src/java.ts';
import { JAVA_VERSION } from '../../../structure-converter/src/tables.ts';
import type { BlockBook } from '../../renderer/src/blocks.ts';

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const stage = $('stage'), msg = $('msg'), toastEl = $('toast'), hint = $('hint');

// ---------- state ----------
let doc = EditDoc.blank([32, 24, 32], 'my build');
let book: BlockBook | null = null;
let table: BlockTable = placeholderTable();
let selected: BBlock = { name: 'minecraft:stone', states: {} };
let recent: BBlock[] = [];
let tool: 'select' | 'build' | 'box' = 'select';
/** the block clicked with the Select tool; its details stay in the side panel until another click or Esc */
let inspected: [number, number, number] | null = null;
let boxA: [number, number, number] | null = null;
let boxB: [number, number, number] | null = null;
let eraseToVoid = false;
let autoStates = true;
let theme: 'system' | 'light' | 'dark' = 'system';
/** the copied piece, and whether the mouse is placing it */
let clip: Clip | null = null;
let pasting = false;
let pasteAt: Vec3 | null = null;
/** set while saved data is being deleted, so nothing writes it back */
let wiping = false;

const view = new Viewport(stage, doc);

function placeholderTable() {
  return BlockTable.fromMappingRows(DATA.blocks.rows, jn => javaToBedrock(jn, {}));
}

// ---------- little helpers ----------
let toastTimer = 0;
function toast(text: string) {
  toastEl.textContent = text;
  toastEl.classList.add('on');
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => toastEl.classList.remove('on'), 2600);
}
const short = (name: string) => name.replace(/^minecraft:/, '');
const n = (v: number) => v.toLocaleString();
function iconEl(b: BBlock, size: number): HTMLElement {
  const c = document.createElement('canvas');
  c.width = c.height = size;
  if (drawIcon(c, book, b)) return c;
  const ph = document.createElement('span');
  ph.className = 'ph';
  ph.textContent = short(b.name).charAt(0).toUpperCase();
  return ph;
}

// ---------- side panel tabs ----------
type Tab = 'Build' | 'Struct' | 'Files';
const TABS: Tab[] = ['Build', 'Struct', 'Files'];
function showTab(t: Tab, focus = false) {
  for (const x of TABS) {
    const on = x === t;
    $('tab' + x).setAttribute('aria-selected', String(on));
    $('tab' + x).tabIndex = on ? 0 : -1;
    $('pane' + x).hidden = !on;
  }
  if (focus) $('tab' + t).focus();
  if (t === 'Files') { $('filesCount').textContent = ''; refreshDataList(); }
}
for (const t of TABS) {
  $('tab' + t).addEventListener('click', () => showTab(t));
  $('tab' + t).addEventListener('keydown', e => {
    const i = TABS.indexOf(t);
    if (e.key === 'ArrowRight') showTab(TABS[(i + 1) % 3], true);
    if (e.key === 'ArrowLeft') showTab(TABS[(i + 2) % 3], true);
  });
}
const currentTab = () => TABS.find(t => $('tab' + t).getAttribute('aria-selected') === 'true')!;

// ---------- theme ----------
function applyTheme() {
  if (theme === 'system') delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  $<HTMLSelectElement>('theme').value = theme;
  view.refreshSky();
}
$<HTMLSelectElement>('theme').addEventListener('change', e => {
  theme = (e.target as HTMLSelectElement).value as typeof theme;
  applyTheme();
  saveSettings();
});
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => view.refreshSky());

// ---------- the structure ----------
function attach(d: EditDoc, frame = true) {
  doc = d;
  doc.onChange = what => { view.changed(what); afterEdit(what === 'all'); };
  view.setDoc(doc, frame);
  boxA = boxB = null;
  view.showBox(null);
  inspect(null);
  ($('docName') as HTMLInputElement).value = doc.name;
  refreshStructure();
  refreshLayers();
  refreshBox();
  refreshUndo();
}

function afterEdit(all: boolean) {
  refreshUndo();
  scheduleSave();
  if (all) { refreshStructure(); refreshLayers(); if (boxA) refreshBox(); }
  if (inspected) renderInspected();
  else statsSoon();
  if (boxA) boxSoon();
}
let boxTimer = 0;
function boxSoon() { clearTimeout(boxTimer); boxTimer = window.setTimeout(refreshBox, 250); }

let statsTimer = 0;
function statsSoon() { clearTimeout(statsTimer); statsTimer = window.setTimeout(refreshStats, 300); }
function refreshStats() {
  const st = doc.stats();
  const dl = $('stats');
  dl.replaceChildren();
  const add = (k: string, v: string) => { const dt = document.createElement('dt'); dt.textContent = k; const dd = document.createElement('dd'); dd.textContent = v; dl.append(dt, dd); };
  const [x, y, z] = doc.size;
  add('Size', `${x} × ${y} × ${z}`);
  add('Blocks', n(st.blocks));
  add('Kinds', n(st.kinds));
  if (doc.s.entities.length) add('Mobs and items', n(doc.s.entities.length) + ' (kept as they are)');
  if (doc.s.upgraded) add('Updated', `${doc.s.upgraded} old block states`);
}
function refreshStructure() {
  refreshStats();
  const [x, y, z] = doc.size;
  ($('sizeX') as HTMLInputElement).value = String(x);
  ($('sizeY') as HTMLInputElement).value = String(y);
  ($('sizeZ') as HTMLInputElement).value = String(z);
}
function refreshUndo() {
  const u = $<HTMLButtonElement>('undoBtn'), r = $<HTMLButtonElement>('redoBtn');
  u.disabled = !doc.canUndo; r.disabled = !doc.canRedo;
  u.title = doc.canUndo ? `Undo ${doc.undoLabel} (Ctrl+Z)` : 'Undo (Ctrl+Z)';
  r.title = doc.canRedo ? `Redo ${doc.redoLabel} (Ctrl+Y)` : 'Redo (Ctrl+Y)';
}
function undo() { const l = doc.undo(); if (l) toast(`Undid: ${l}`); }
function redo() { const l = doc.redo(); if (l) toast(`Redid: ${l}`); }

// ---------- autosave ----------
interface Autosave { bytes: Uint8Array; name: string; savedAt: string }
interface Settings { recent: BBlock[]; selected: BBlock; eraseToVoid: boolean; autoStates: boolean; theme?: 'system' | 'light' | 'dark' }
let savedVersion = -1, saveTimer = 0, savedName = '';
function scheduleSave() { clearTimeout(saveTimer); saveTimer = window.setTimeout(saveNow, 1200); }
async function saveNow() {
  clearTimeout(saveTimer);
  if (wiping) return;
  if (doc.version === savedVersion && doc.name === savedName) return;
  const v = doc.version, nm = doc.name;
  try {
    await store.set('autosave', { bytes: doc.toBytes(), name: nm, savedAt: new Date().toISOString() } satisfies Autosave);
    savedVersion = v; savedName = nm;
    $('saveState').classList.remove('bad');
    $('saveState').textContent = `Saved in this browser at ${new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
  } catch (e) {
    $('saveState').classList.add('bad');
    $('saveState').textContent = 'Could not save in this browser: ' + (e as Error).message;
  }
}
function saveSettings() {
  if (wiping) return;
  store.set('settings', { recent, selected, eraseToVoid, autoStates, theme } satisfies Settings).catch(() => {});
}
addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') saveNow(); });
addEventListener('pagehide', () => { saveNow(); });

/** Before replacing the structure, keep the current one as "the one before". */
async function keepPrevious() {
  await saveNow();
  const cur = await store.get<Autosave>('autosave');
  if (cur) { await store.set('previous', cur); $('previousBtn').hidden = false; }
}

async function openDoc(d: EditDoc, note?: string) {
  await keepPrevious();
  attach(d);
  savedVersion = -1;
  await saveNow();
  if (note) toast(note);
}

// ---------- file actions ----------
$('newBtn').addEventListener('click', () => {
  const dlg = $<HTMLDialogElement>('newDialog');
  dlg.returnValue = '';
  dlg.showModal();
});
$<HTMLDialogElement>('newDialog').addEventListener('close', () => {
  const dlg = $<HTMLDialogElement>('newDialog');
  if (dlg.returnValue !== 'ok') return;
  const size = clampSize([+($('newX') as HTMLInputElement).value, +($('newY') as HTMLInputElement).value, +($('newZ') as HTMLInputElement).value]);
  const name = ($('newName') as HTMLInputElement).value.trim() || 'my build';
  openDoc(EditDoc.blank(size, name), `New structure, ${size.join(' × ')}`);
});

// ---------- opening and saving, Bedrock and Java ----------
let convOpts: { placeholder?: string; customMap?: CustomMap; sidecar?: Sidecar } = {};
let sidecarName = '';
let lastSidecar: { name: string; data: Sidecar } | null = null;
const baseName = (n: string) => n.replace(/\.(mcstructure|nbt)$/i, '');
const safeName = (n: string) => n.replace(/[\\/:*?"<>|]+/g, '_') || 'structure';

/** Shows what the last conversion couldn't carry, in the Java panel. */
function showConversion(summary: string, report: string[], sidecarFile?: { name: string; data: Sidecar }) {
  $('convStatus').textContent = summary;
  const ul = $('convNotes');
  ul.replaceChildren();
  if (!report.length) {
    const li = document.createElement('li');
    li.className = 'ok';
    li.textContent = 'Every block and block entity was converted.';
    ul.append(li);
  }
  for (const line of report) {
    const li = document.createElement('li');
    li.textContent = line;
    ul.append(li);
  }
  lastSidecar = sidecarFile ?? null;
  const b = $<HTMLButtonElement>('saveSidecar');
  b.hidden = !sidecarFile;
  if (sidecarFile) b.textContent = `Save ${sidecarFile.name}`;
  $('convPanel').classList.toggle('has-notes', report.length > 0);
  $('javaMissing').replaceChildren();
  if (currentTab() !== 'Files') $('filesCount').textContent = report.length ? String(report.length) : '';
}

async function openFile(f: File) {
  try {
    const bytes = new Uint8Array(await f.arrayBuffer());
    if (looksJava(f.name, bytes)) {
      const usedSidecar = convOpts.sidecar ? sidecarName : '';
      const r = openJava(bytes, convOpts);
      if (usedSidecar) { convOpts.sidecar = undefined; sidecarName = ''; refreshConvOptions(); }
      const d = EditDoc.fromBytes(r.bytes, baseName(f.name));
      showConversion(
        `Opened ${f.name} from Java and turned it into Bedrock blocks.` + (usedSidecar ? ` ${r.restored} add-on blocks were put back from ${usedSidecar}.` : ''),
        r.report);
      await openDoc(d, `Opened ${f.name} (Java)${r.report.length ? `. ${r.report.length} conversion notes are under Files.` : ''}`);
    } else {
      const d = EditDoc.fromBytes(bytes, baseName(f.name));
      const up = d.s.upgraded ? `, ${d.s.upgraded} old block states updated` : '';
      await openDoc(d, `Opened ${f.name}${up}`);
    }
  } catch (e) {
    toast(`Could not open ${f.name}: ${(e as Error).message}`);
  }
}
/** Several files at once: add-on block files and block maps first, then the structure. */
async function openFiles(files: File[]) {
  const structures: File[] = [];
  for (const f of files) {
    if (/\.json$/i.test(f.name)) {
      const kind = await useConverterJson(f);
      if (kind === 'other') await loadListText(await f.text(), f.name);
    } else if (/\.(mcstructure|nbt)$/i.test(f.name)) structures.push(f);
    else toast(`${f.name} isn't something the editor opens.`);
  }
  if (structures[0]) await openFile(structures[0]);
}
$<HTMLInputElement>('openFile').addEventListener('change', async e => {
  const input = e.target as HTMLInputElement;
  const fs = [...(input.files ?? [])];
  input.value = '';
  if (fs.length) await openFiles(fs);
});

// Inside claude.ai a page can only save some file types, so the file goes in a .zip there.
// Opened from disk or any other host, the file is saved as it is.
const claudeDownloads: Promise<any> = Promise.resolve((globalThis as any).claude?.use?.('downloads') ?? null).catch(() => null);
// Inside Bedrock Painter the app sets `bedrockPainter`: saving goes through its save dialog.
const painter = (globalThis as any).bedrockPainter as
  | {
      save(name: string, data: Uint8Array): Promise<string | null>;
      toMap(name: string, data: Uint8Array): Promise<string>;
      downloadTextures?(onProgress: (done: number, total: number) => void): Promise<Uint8Array>;
    }
  | undefined;
async function download(name: string, data: Uint8Array) {
  if (painter) {
    try { const where = await painter.save(name, data); if (where) toast(`Saved ${where}`); }
    catch (e) { toast(`Could not save: ${(e as Error)?.message ?? e}`); }
    return;
  }
  const dl = await claudeDownloads;
  if (dl) {
    try { await dl.save({ filename: name.replace(/\.[^.]+$/, '') + '.zip', data: zipSync({ [name]: data }) }); toast(`Saved ${name} in a .zip`); }
    catch (e: any) { if (e?.code !== 'declined') toast(`Saving didn't work here (${e?.code ?? 'unknown'}). Open the page from disk to save.`); }
    return;
  }
  const a = document.createElement('a');
  a.href = URL.createObjectURL(new Blob([data as Uint8Array<ArrayBuffer>], { type: 'application/octet-stream' }));
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 5000);
  toast(`Saved ${name}`);
}

$('saveBtn').addEventListener('click', () => download(safeName(doc.name) + '.mcstructure', doc.toBytes()));
$('saveNbtBtn').addEventListener('click', () => {
  const name = safeName(doc.name);
  try {
    const r = saveJava(doc.s, { placeholder: convOpts.placeholder, customMap: convOpts.customMap });
    const side = r.sidecar ? { name: name + '.bedrock-extra.json', data: r.sidecar } : undefined;
    showConversion(
      `Saved ${name}.nbt for Java ${JAVA_VERSION}.` + (side
        ? ` ${side.data.blocks.length} blocks have no Java version. Keep ${side.name} next to the .nbt to get them back when you open it here again.`
        : ''),
      r.report, side);
    download(name + '.nbt', r.data);
  } catch (e) {
    showConversion(`Saving as .nbt stopped: ${(e as Error).message}`, []);
    toast(`Could not save as .nbt: ${(e as Error).message}`);
  }
});
const toMapBtn = document.getElementById('toMapBtn');
if (painter && toMapBtn) {
  toMapBtn.hidden = false;
  toMapBtn.addEventListener('click', async () => {
    if (!doc.stats().blocks) { toast('There are no blocks in it yet. Build something first.'); return; }
    try { toast(`${await painter.toMap(safeName(doc.name), doc.toBytes())} is in the map's Structures list. Pick it there to place it.`); }
    catch (e) { toast(`Could not send it to the map: ${(e as Error)?.message ?? e}`); }
  });
}
$('saveSidecar').addEventListener('click', () => {
  if (lastSidecar) download(lastSidecar.name, new TextEncoder().encode(JSON.stringify(lastSidecar.data, null, 1)));
});

// ---------- Java conversion options ----------
function refreshConvOptions() {
  $('sidecarStatus').textContent = convOpts.sidecar
    ? `${sidecarName}: ${convOpts.sidecar.blocks.length} add-on blocks, put back when you next open a .nbt.`
    : 'None loaded.';
  const m = convOpts.customMap;
  $('mapStatus').textContent = m
    ? `${Object.keys(m.javaToBedrock ?? {}).length} Java to Bedrock and ${Object.keys(m.bedrockToJava ?? {}).length} Bedrock to Java swaps in use.`
    : 'None loaded.';
}
async function useConverterJson(f: File): Promise<'sidecar' | 'map' | 'other'> {
  const r = readConverterJson(await f.text());
  if (r.kind === 'sidecar') { convOpts.sidecar = r.sidecar; sidecarName = f.name; toast(`${f.name}: add-on blocks ready for the next .nbt you open`); }
  else if (r.kind === 'map') { convOpts.customMap = r.map; toast(`${f.name}: block map in use`); }
  refreshConvOptions();
  return r.kind;
}
for (const id of ['sidecarFile', 'mapFile']) {
  $<HTMLInputElement>(id).addEventListener('change', async e => {
    const input = e.target as HTMLInputElement;
    const f = input.files?.[0];
    input.value = '';
    if (!f) return;
    const kind = await useConverterJson(f);
    if (kind === 'other') toast(`${f.name} isn't an add-on block file or a block map.`);
  });
}
$<HTMLInputElement>('placeholder').addEventListener('input', e => {
  convOpts.placeholder = (e.target as HTMLInputElement).value.trim() || undefined;
});
$('clearMapBtn').addEventListener('click', () => { convOpts.customMap = undefined; convOpts.sidecar = undefined; sidecarName = ''; refreshConvOptions(); });

$<HTMLInputElement>('docName').addEventListener('input', e => {
  doc.name = (e.target as HTMLInputElement).value.trim() || 'structure';
  scheduleSave();
});

$('previousBtn').addEventListener('click', async () => {
  const prev = await store.get<Autosave>('previous');
  if (!prev) return;
  try {
    const d = EditDoc.fromBytes(prev.bytes, prev.name);
    await openDoc(d, `Brought back ${prev.name}`);
  } catch (e) { toast('Could not bring it back: ' + (e as Error).message); }
});

// ---------- pack ----------
function packReady(l: { book: BlockBook; textures: number; seconds: number; remembered: boolean }, from: string) {
  book = l.book;
  view.setBook(book);
  $('packNeeded').hidden = true;
  $('packWhere').hidden = true;
  const st = $('packStatus');
  st.className = 'ok';
  st.textContent = `${from}: ${n(l.textures)} textures${l.remembered ? ', remembered in this browser' : ''}.`;
  const btn = document.createElement('button');
  btn.className = 'small';
  btn.textContent = 'Forget pack';
  btn.style.marginLeft = '8px';
  btn.onclick = async () => { await forgetPack(); toast('The pack is forgotten. It stays loaded until you close the page.'); btn.remove(); };
  st.append(' ', btn);
  msg.hidden = true;
  renderResults();
  renderPicked();
  renderHotbar();
  refreshDataList();
  if (from !== 'Pack ready' || currentTab() === 'Files') { /* stay */ }
}
async function choosePack(get: () => Promise<Map<string, () => Promise<Uint8Array>>>) {
  const st = $('packStatus'), bar = $<HTMLProgressElement>('packProgress');
  st.className = 'mut'; st.textContent = 'Reading the pack…';
  bar.hidden = false; bar.value = 0;
  try {
    const l = await loadPack(await get(), f => { bar.value = f; });
    packReady(l, 'Pack ready');
  } catch (e) {
    st.className = 'warn';
    st.textContent = 'Could not read that pack: ' + (e as Error).message;
  } finally { bar.hidden = true; }
}
// Inside Bedrock Painter the app can fetch Mojang's vanilla textures itself, so nothing has to
// be found on the computer.
if (painter?.downloadTextures) {
  const get = painter.downloadTextures;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn primary small';
  btn.textContent = 'Download textures';
  $('packButtons').prepend(btn);
  $('packZip').parentElement!.classList.remove('primary');
  $('packNeeded').firstElementChild!.textContent =
    "Download textures gets the block pictures from Minecraft's official vanilla pack, from Mojang's bedrock-samples on GitHub (about 1.5 MB). It only happens once: the editor remembers them. You can also choose your own copy of the pack.";
  btn.addEventListener('click', async () => {
    const st = $('packStatus'), bar = $<HTMLProgressElement>('packProgress');
    btn.disabled = true;
    st.className = 'mut'; st.textContent = 'Downloading the textures from Mojang…';
    bar.hidden = false; bar.value = 0;
    try {
      const zip = await get((done, total) => {
        bar.value = done / Math.max(1, total);
        st.textContent = `Downloading the textures from Mojang: ${n(done)} of ${n(total)}…`;
      });
      st.textContent = 'Reading the textures…'; bar.value = 0;
      packReady(await loadPack(await filesFromZip(zip), f => { bar.value = f; }), 'Textures downloaded');
    } catch (e) {
      st.className = 'warn';
      st.textContent = `Could not download the textures: ${(e as Error)?.message ?? e}. Check the internet connection and try again, or choose your own copy of the pack.`;
    } finally { bar.hidden = true; btn.disabled = false; }
  });
}
$<HTMLInputElement>('packZip').addEventListener('change', e => {
  const f = (e.target as HTMLInputElement).files?.[0];
  if (f) choosePack(async () => filesFromZip(new Uint8Array(await f.arrayBuffer())));
});
$<HTMLInputElement>('packDir').addEventListener('change', e => {
  const fs = (e.target as HTMLInputElement).files;
  if (fs?.length) choosePack(() => filesFromBrowser(fs));
});

// ---------- block list ----------
function refreshListStatus() {
  const s = $('listStatus');
  s.textContent = table.source === 'game'
    ? `${n(table.size)} blocks, ${table.note}.`
    : `${n(table.size)} blocks in a stand-in list. The full list from the game (with Bedrock-only blocks) loads here once it's ready.`;
}
async function loadListText(text: string, name: string) {
  try {
    const t = readBlockListFile(text);
    table = t;
    await store.set('blocklist', text);
    refreshListStatus();
    renderResults();
    renderStates();
    toast(`Block list loaded from ${name}: ${n(t.size)} blocks`);
  } catch (e) { toast(`Could not read ${name}: ${(e as Error).message}`); }
}
$<HTMLInputElement>('listFile').addEventListener('change', async e => {
  const input = e.target as HTMLInputElement;
  const f = input.files?.[0];
  if (f) await loadListText(await f.text(), f.name);
  input.value = '';
});

// ---------- block search and states ----------
const search = $<HTMLInputElement>('search');
let resultBlocks: BlockInfo[] = [];
function renderResults() {
  const q = search.value;
  resultBlocks = table.search(q, 80);
  const ul = $('results');
  ul.replaceChildren();
  const custom = q.includes(':') && !table.get(q.trim()) && /^[a-z0-9_.-]+:[a-z0-9_./-]+$/i.test(q.trim());
  for (const b of resultBlocks) {
    const li = document.createElement('li');
    const btn = document.createElement('button');
    btn.type = 'button';
    const name = document.createElement('span');
    name.textContent = b.label;
    btn.append(iconEl(table.defaultState(b.id), 26), name);
    if (!b.id.startsWith('minecraft:')) { const s = document.createElement('small'); s.textContent = b.id.split(':')[0]; btn.append(s); }
    btn.title = b.id;
    btn.onclick = () => choose(table.defaultState(b.id));
    li.append(btn);
    ul.append(li);
  }
  if (custom) {
    const li = document.createElement('li');
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.textContent = `Use "${q.trim()}" (a block from an add-on)`;
    btn.onclick = () => choose({ name: q.trim(), states: {} });
    li.append(btn); ul.append(li);
  }
  if (!ul.children.length) {
    const li = document.createElement('li');
    li.className = 'mut'; li.style.padding = '8px';
    li.textContent = 'No block by that name. Add-on blocks can be typed in full, like mymod:rune_stone.';
    ul.append(li);
  }
}
search.addEventListener('input', renderResults);
search.addEventListener('keydown', e => {
  if (e.key === 'Enter' && resultBlocks[0]) { choose(table.defaultState(resultBlocks[0].id)); search.blur(); }
  if (e.key === 'Escape') search.blur();
});

function choose(b: BBlock, quiet = false) {
  selected = withoutDerived({ name: b.name, states: { ...b.states } });
  remember(selected);
  renderPicked();
  if (!quiet) toast(`Block: ${labelOf(selected.name)}`);
}
/** Keep a block on the hotbar: a block already there keeps its slot (with the new states), a new one goes first. */
function remember(b: BBlock) {
  const at = recent.findIndex(r => r.name === b.name);
  if (at >= 0) recent[at] = b;
  else recent = [b, ...recent].slice(0, 9);
  renderHotbar();
  saveSettings();
}
function renderPicked() {
  const p = $('picked');
  p.replaceChildren();
  const title = document.createElement('b');
  title.textContent = labelOf(selected.name);
  const code = document.createElement('code');
  code.textContent = selected.name;
  p.append(iconEl(selected, 44), title, code);
  renderStates();
}
function renderStates() {
  const box = $('states');
  box.replaceChildren();
  const keys = Object.keys(selected.states);
  for (const k of keys) {
    const id = 'st_' + k.replace(/[^a-z0-9]/gi, '_');
    const label = document.createElement('label');
    label.htmlFor = id;
    label.textContent = short(k).replace(/_/g, ' ');
    const sel = document.createElement('select');
    sel.id = id;
    const cur = selected.states[k];
    const opts = table.options(selected.name, k, cur);
    for (const v of opts.length ? opts : [cur]) {
      const o = document.createElement('option');
      o.value = JSON.stringify(v);
      o.textContent = String(v);
      if (v === cur) o.selected = true;
      sel.append(o);
    }
    sel.onchange = () => {
      selected = { name: selected.name, states: { ...selected.states, [k]: JSON.parse(sel.value) } };
      remember(selected);
      const p = $('picked').firstElementChild;
      if (p) p.replaceWith(iconEl(selected, 44));
    };
    box.append(label, sel);
  }
  if (!keys.length) {
    const m = document.createElement('p');
    m.className = 'mut'; m.style.gridColumn = '1 / -1';
    m.textContent = 'This block has no states to choose.';
    box.append(m);
  }
  $<HTMLButtonElement>('turnBtn').disabled = !turnKey(selected);
}
function turnSelected(back = false) {
  if (!turnKey(selected)) return;
  selected = turn(selected, table, back);
  remember(selected);
  renderPicked();
  const k = turnKey(selected)!;
  toast(`${short(k).replace(/_/g, ' ')}: ${selected.states[k]}`);
}
$('turnBtn').addEventListener('click', () => turnSelected());
$<HTMLInputElement>('autoStates').addEventListener('change', e => { autoStates = (e.target as HTMLInputElement).checked; saveSettings(); });

function renderHotbar() {
  const bar = $('hotbar');
  bar.replaceChildren();
  const sk = selected.name;
  recent.forEach((b, i) => {
    const btn = document.createElement('button');
    btn.className = 'slot';
    btn.title = `${labelOf(b.name)} (${i + 1})`;
    btn.setAttribute('aria-pressed', String(b.name === sk));
    const num = document.createElement('span');
    num.className = 'num'; num.textContent = String(i + 1);
    btn.append(iconEl(b, 32), num);
    btn.onclick = () => choose(b, true);
    bar.append(btn);
  });
}

// ---------- tools ----------
function setTool(t: typeof tool) {
  tool = t;
  if (t === 'box' && currentTab() !== 'Build') showTab('Build');
  $('toolSelect').setAttribute('aria-pressed', String(t === 'select'));
  if (!inspected) renderInspected();
  $('toolBuild').setAttribute('aria-pressed', String(t === 'build'));
  $('toolBox').setAttribute('aria-pressed', String(t === 'box'));
  if (pasting) return;
  hint.innerHTML = t === 'select'
    ? 'Click a block to select it · <kbd>Esc</kbd> clears · Middle-click picks it for building · Drag to turn · Right-drag to move · Wheel zoom · <kbd>W</kbd><kbd>A</kbd><kbd>S</kbd><kbd>D</kbd> <kbd>Q</kbd><kbd>E</kbd> move · <kbd>B</kbd> build'
    : t === 'build'
    ? 'Right-click place · Left-click remove · Middle-click or Alt+click pick · Drag to turn · Right-drag to move · Wheel zoom · <kbd>W</kbd><kbd>A</kbd><kbd>S</kbd><kbd>D</kbd> <kbd>Q</kbd><kbd>E</kbd> move · <kbd>R</kbd> turn block'
    : 'Click a corner, then the other corner · Shift+click moves the second corner · <kbd>Enter</kbd> fill · <kbd>Delete</kbd> clear · <kbd>Esc</kbd> drop the box';
}
$('toolSelect').addEventListener('click', () => setTool('select'));
$('toolBuild').addEventListener('click', () => setTool('build'));
$('toolBox').addEventListener('click', () => setTool('box'));
$('undoBtn').addEventListener('click', undo);
$('redoBtn').addEventListener('click', redo);
$('frameBtn').addEventListener('click', () => view.frame());

function currentBox(): Box | null {
  if (!boxA) return null;
  const b = boxB ?? boxA;
  return doc.clampBox([boxA[0], boxA[1], boxA[2], b[0], b[1], b[2]]);
}
function refreshBox() {
  const b = currentBox();
  view.showBox(b);
  $('boxNone').hidden = !!b;
  $('boxTools').hidden = !b;
  if (!b) return;
  const [x0, y0, z0, x1, y1, z1] = b;
  const dl = $('boxInfo');
  dl.replaceChildren();
  const add = (k: string, v: string) => { const dt = document.createElement('dt'); dt.textContent = k; const dd = document.createElement('dd'); dd.textContent = v; dl.append(dt, dd); };
  add('From', `${x0}, ${y0}, ${z0}`);
  add('To', `${x1}, ${y1}, ${z1}`);
  add('Size', `${x1 - x0 + 1} × ${y1 - y0 + 1} × ${z1 - z0 + 1} (${n((x1 - x0 + 1) * (y1 - y0 + 1) * (z1 - z0 + 1))} cells)`);
  const sel = $<HTMLSelectElement>('replaceFrom');
  sel.replaceChildren();
  replaceChoices = $<HTMLInputElement>('replaceExact').checked
    ? doc.statesIn(b).map(([bl, c]) => ({ block: bl, exact: true, count: c }))
    : doc.namesIn(b).map(([nm, c]) => ({ block: { name: nm, states: {} }, exact: false, count: c }));
  replaceChoices.forEach((ch, i) => {
    const o = document.createElement('option');
    o.value = String(i);
    const st = ch.exact ? Object.entries(ch.block.states).map(([k, v]) => `${short(k)}=${v}`).join(', ') : '';
    o.textContent = `${labelOf(ch.block.name)}${st ? ' [' + st + ']' : ''} (${n(ch.count)})`;
    o.dataset.key = ch.exact ? blockKey(ch.block) : ch.block.name;
    sel.append(o);
  });
  const again = [...sel.options].find(o => o.dataset.key === prevKey);
  if (again) sel.value = again.value;
  prevKey = sel.selectedOptions[0]?.dataset.key ?? '';
  if (!replaceChoices.length) { const o = document.createElement('option'); o.textContent = 'The box is empty'; o.value = ''; sel.append(o); }
  $<HTMLButtonElement>('replaceBtn').disabled = $<HTMLButtonElement>('removeBtn').disabled = !replaceChoices.length;
}
let replaceChoices: { block: BBlock; exact: boolean; count: number }[] = [];
let prevKey = '';
$<HTMLSelectElement>('replaceFrom').addEventListener('change', e => {
  prevKey = (e.target as HTMLSelectElement).selectedOptions[0]?.dataset.key ?? '';
});
$<HTMLInputElement>('replaceExact').addEventListener('change', refreshBox);
function fillBox() {
  const b = currentBox(); if (!b) return;
  const c = doc.fill(b, selected, `Fill with ${labelOf(selected.name)}`);
  remember(selected);
  toast(c ? `Filled ${n(c)} blocks` : 'Nothing changed');
}
function clearBox() {
  const b = currentBox(); if (!b) return;
  const c = doc.fill(b, eraseToVoid ? null : { name: 'minecraft:air', states: {} }, 'Clear');
  toast(c ? `Cleared ${n(c)} blocks` : 'Nothing changed');
}
function replaceIn(remove: boolean) {
  const b = currentBox(); if (!b) return;
  const ch = replaceChoices[+$<HTMLSelectElement>('replaceFrom').value];
  if (!ch) return;
  const from = ch.block.name;
  const states = ch.exact ? ch.block.states : undefined;
  const to = remove ? (eraseToVoid ? null : { name: 'minecraft:air', states: {} }) : selected;
  const c = doc.replace(b, { name: from, states }, to, $<HTMLInputElement>('keepStates').checked,
    remove ? `Remove ${labelOf(from)}` : `Replace ${labelOf(from)}`);
  if (!remove) remember(selected);
  toast(c ? `${remove ? 'Removed' : 'Replaced'} ${n(c)} blocks` : 'Nothing matched');
}
$('fillBtn').addEventListener('click', fillBox);
$('clearBtn').addEventListener('click', clearBox);
$('dropBoxBtn').addEventListener('click', () => { boxA = boxB = null; refreshBox(); });
$('replaceBtn').addEventListener('click', () => replaceIn(false));
$('removeBtn').addEventListener('click', () => replaceIn(true));
function shellBox(kind: 'hollow' | 'walls') {
  const b = currentBox(); if (!b) return;
  const c = doc.fillShell(b, selected, kind, `${kind === 'hollow' ? 'Hollow box' : 'Walls'} of ${labelOf(selected.name)}`);
  remember(selected);
  toast(c ? `${kind === 'hollow' ? 'Hollow box' : 'Walls'}: ${n(c)} blocks` : 'Nothing changed');
}
$('hollowBtn').addEventListener('click', () => shellBox('hollow'));
$('wallsBtn').addEventListener('click', () => shellBox('walls'));

// ---------- copy, cut and paste ----------
const sizeText = (v: readonly number[]) => v.join(' × ');
function refreshClip() {
  const el = $('clipInfo');
  el.replaceChildren();
  if (!clip) return;
  const t = document.createElement('span');
  t.className = 'mut';
  t.style.flex = '1';
  t.textContent = `Copied: ${sizeText(clip.size)}, ${n(clipBlocks(clip))} blocks`;
  const b = document.createElement('button');
  b.className = 'small primary';
  b.id = 'pasteBtn';
  b.title = 'Ctrl+V';
  b.textContent = 'Paste';
  b.onclick = startPaste;
  el.append(t, b);
}
function copyBox(cut = false) {
  const b = currentBox();
  if (!b) { toast('Pick the Box tool and mark a box to copy first.'); return; }
  clip = doc.copy(b);
  if (cut) doc.fill(b, eraseToVoid ? null : { name: 'minecraft:air', states: {} }, 'Cut');
  refreshClip();
  if (cut) startPaste();
  else toast(`Copied ${sizeText(clip.size)}. Ctrl+V or Paste to place it.`);
}
function startPaste() {
  if (!clip) { toast('Copy a box first.'); return; }
  if (!book) { toast('Choose your vanilla pack first, so you can see where it goes.'); return; }
  pasting = true;
  pasteAt = null;
  view.setGhost(clipStructure(clip));
  $('pasteBar').hidden = false;
  refreshPasteBar();
  hint.innerHTML = 'Click to paste · <kbd>R</kbd> turn · <kbd>M</kbd> mirror · <kbd>Esc</kbd> done · Drag to turn the view · Right-drag to move';
}
function stopPaste() {
  pasting = false;
  pasteAt = null;
  view.setGhost(null);
  $('pasteBar').hidden = true;
  setTool(tool);
}
function clipStructure(c: Clip) {
  const s = emptyMcStructure(c.size);
  s.palette = c.palette;
  s.layers = [c.layers[0], c.layers[1]];
  return s;
}
function refreshPasteBar() {
  if (clip) $('pasteWhat').textContent = `Pasting ${sizeText(clip.size)}`;
}
function moveClip(op: ClipOp | 'ccw') {
  if (!clip) return;
  clip = op === 'ccw' ? turnBack(clip) : transformClip(clip, op);
  if (pasting) view.setGhost(clipStructure(clip));
  refreshClip();
  refreshPasteBar();
  toast(op === 'cw' ? 'Turned right' : op === 'ccw' ? 'Turned left' : op === 'mirrorX' ? 'Mirrored east to west' : 'Mirrored north to south');
}
function pasteHere() {
  if (!clip) return;
  if (!pasteAt) { toast('Point at the structure to choose where it goes.'); return; }
  const r = doc.paste(clip, pasteAt, $<HTMLInputElement>('pasteAir').checked);
  toast(r.changed
    ? `Pasted ${n(r.changed)} blocks${r.outside ? `. ${n(r.outside)} fell outside the structure and were left out` : ''}. Click to paste again, Esc when done.`
    : r.outside ? 'It all falls outside the structure. Make it bigger under Structure.' : 'Nothing changed');
}
$('copyBtn').addEventListener('click', () => copyBox());
$('cutBtn').addEventListener('click', () => copyBox(true));
$('pasteCw').addEventListener('click', () => moveClip('cw'));
$('pasteCcw').addEventListener('click', () => moveClip('ccw'));
$('pasteMx').addEventListener('click', () => moveClip('mirrorX'));
$('pasteMz').addEventListener('click', () => moveClip('mirrorZ'));
$('pasteDone').addEventListener('click', stopPaste);

// ---------- camera views ----------
$('viewTop').addEventListener('click', () => view.look('top'));
$('viewFront').addEventListener('click', () => view.look('front'));
$('viewSide').addEventListener('click', () => view.look('side'));

// ---------- material list ----------
let matText = '';
function stacks(c: number) { return c < 64 ? '' : `${Math.floor(c / 64)}${c % 64 ? ` + ${c % 64}` : ''}`; }
function showMaterials(inBox: boolean) {
  const b = inBox ? currentBox() : null;
  if (inBox && !b) return;
  const mats = doc.materials(b ?? undefined);
  const total = mats.reduce((a, m) => a + m[1], 0);
  $('matTitle').textContent = inBox ? 'Materials in the box' : `Material list: ${doc.name}`;
  $('matSummary').textContent = mats.length
    ? `${n(total)} blocks of ${n(mats.length)} kinds${b ? `, in ${sizeText([b[3] - b[0] + 1, b[4] - b[1] + 1, b[5] - b[2] + 1])}` : ''}.`
    : 'There are no blocks here yet.';
  const body = $('matRows');
  body.replaceChildren();
  for (const [name, c] of mats) {
    const tr = document.createElement('tr');
    const td = document.createElement('td');
    const label = document.createElement('span');
    label.textContent = labelOf(name);
    td.append(iconEl({ name, states: {} }, 22), label);
    td.title = name;
    const tc = document.createElement('td'); tc.className = 'n'; tc.textContent = n(c);
    const ts = document.createElement('td'); ts.className = 'n'; ts.textContent = stacks(c);
    tr.append(td, tc, ts);
    body.append(tr);
  }
  matText = [`${$('matTitle').textContent} (${n(total)} blocks)`, ...mats.map(([nm, c]) => `${labelOf(nm)}: ${c}${c >= 64 ? ` (${stacks(c)} stacks)`.replace(/(\d+) \+ (\d+) stacks/, '$1 stacks + $2') : ''}`)].join('\n');
  $<HTMLDialogElement>('matDialog').showModal();
}
$('matAllBtn').addEventListener('click', () => showMaterials(false));
$('matBoxBtn').addEventListener('click', () => showMaterials(true));
async function copyText(text: string) {
  try { await navigator.clipboard.writeText(text); return true; }
  catch {
    const ta = document.createElement('textarea');
    ta.value = text; document.body.append(ta); ta.select();
    let ok = false;
    try { ok = document.execCommand('copy'); } catch { /* not allowed */ }
    ta.remove();
    return ok;
  }
}
$('matCopy').addEventListener('click', async () => {
  const b = $('matCopy');
  b.textContent = await copyText(matText) ? 'Copied' : 'Copy didn’t work here';
  setTimeout(() => { b.textContent = 'Copy as text'; }, 1600);
});

// ---------- Java check, without saving ----------
$('javaCheckBtn').addEventListener('click', () => {
  try {
    const r = saveJava(doc.s, { placeholder: convOpts.placeholder, customMap: convOpts.customMap });
    showConversion(r.report.length
      ? `Saving as .nbt for Java ${JAVA_VERSION} now would leave out the things below. Nothing was saved.`
      : `Everything here has a Java ${JAVA_VERSION} version. Nothing was saved.`, r.report);
  } catch (e) { showConversion(`The check stopped: ${(e as Error).message}`, []); return; }
  // block kinds with no Java version, with a way to find each one
  const missing = new Map<string, number>();
  for (const [b, c] of doc.statesIn([0, 0, 0, doc.size[0] - 1, doc.size[1] - 1, doc.size[2] - 1])) {
    if (isAir(b) || javaNameOf(b, convOpts.customMap)) continue;
    missing.set(b.name, (missing.get(b.name) ?? 0) + c);
  }
  const ul = $('javaMissing');
  for (const [name, c] of missing) {
    const li = document.createElement('li');
    const t = document.createElement('span');
    t.textContent = labelOf(name);
    t.title = name;
    const k = document.createElement('small'); k.textContent = n(c);
    const go = document.createElement('button');
    go.className = 'small ghost';
    go.textContent = 'Show';
    go.onclick = () => showBlock(name);
    li.append(iconEl({ name, states: {} }, 22), t, k, go);
    ul.append(li);
  }
});
function showBlock(name: string) {
  const at = doc.firstOf(name);
  if (!at) { toast('It isn\'t in the structure any more.'); return; }
  if (view.maxLayer !== Infinity && at[1] > view.maxLayer) setLayer(Infinity);
  setTool('select');
  view.focus(at);
  inspect(at);
}

// ---------- saved in this browser ----------
const DATA_KEYS: { key: string; title: string; lost: string }[] = [
  { key: 'autosave', title: 'Your current structure', lost: 'The structure open now. If you haven\'t saved it as a file, it is gone for good.' },
  { key: 'previous', title: 'The structure before this one', lost: 'The copy kept when you opened or started another structure.' },
  { key: 'pack', title: 'Textures from your pack', lost: 'You choose your vanilla pack again next time.' },
  { key: 'blocklist', title: 'Block list', lost: 'The editor goes back to its stand-in block list until you load yours again.' },
  { key: 'settings', title: 'Recent blocks and settings', lost: 'The hotbar, theme and erase setting go back to how they start.' },
];
function bytesOf(v: unknown, seen = 0): number {
  if (v == null) return 0;
  if (ArrayBuffer.isView(v)) return v.byteLength;
  if (typeof v === 'string') return v.length;
  if (typeof v === 'number' || typeof v === 'boolean') return 8;
  if (Array.isArray(v)) return v.reduce((a, x) => a + bytesOf(x, seen + 1), 0);
  if (typeof v === 'object' && seen < 8) return Object.values(v as object).reduce((a: number, x) => a + bytesOf(x, seen + 1), 0);
  return 0;
}
const sizeOf = (b: number) => b < 1024 ? `${b} bytes` : b < 1024 * 1024 ? `${Math.round(b / 1024)} KB` : `${(b / 1024 / 1024).toFixed(1)} MB`;
async function savedItems() {
  const out: { key: string; title: string; lost: string; detail: string; bytes: number }[] = [];
  for (const k of DATA_KEYS) {
    const v = await store.get<any>(k.key);
    if (v === undefined) continue;
    let detail = '';
    if (k.key === 'autosave' || k.key === 'previous') detail = `${v.name ?? 'structure'}${v.savedAt ? ', ' + new Date(v.savedAt).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' }) : ''}`;
    if (k.key === 'pack') detail = `${n(v.files?.length ?? 0)} files`;
    if (k.key === 'settings') detail = `${(v.recent ?? []).length} recent blocks`;
    out.push({ ...k, detail, bytes: bytesOf(v) });
  }
  return out;
}
async function refreshDataList() {
  const items = await savedItems();
  const ul = $('dataList');
  ul.replaceChildren();
  for (const it of items) {
    const li = document.createElement('li');
    const t = document.createElement('span');
    t.textContent = it.title + (it.detail ? ` (${it.detail})` : '');
    const k = document.createElement('small'); k.textContent = sizeOf(it.bytes);
    li.append(t, k);
    ul.append(li);
  }
  if (!items.length) {
    const li = document.createElement('li'); li.className = 'mut'; li.textContent = 'Nothing is saved in this browser.';
    ul.append(li);
  }
  $<HTMLButtonElement>('clearDataBtn').disabled = !items.length;
}
$('clearDataBtn').addEventListener('click', async () => {
  await saveNow();
  const items = await savedItems();
  const box = $('wipeList');
  box.replaceChildren();
  for (const it of items) {
    const label = document.createElement('label');
    const cb = document.createElement('input');
    cb.type = 'checkbox'; cb.checked = true; cb.value = it.key;
    cb.addEventListener('change', refreshWipe);
    const txt = document.createElement('span');
    const b = document.createElement('b'); b.textContent = it.title + (it.detail ? ` (${it.detail})` : '');
    const m = document.createElement('span'); m.className = 'mut'; m.textContent = it.lost;
    txt.append(b, m);
    const sz = document.createElement('small'); sz.textContent = sizeOf(it.bytes);
    label.append(cb, txt, sz);
    box.append(label);
  }
  refreshWipe();
  const dlg = $<HTMLDialogElement>('clearDialog');
  dlg.returnValue = '';
  dlg.showModal();
});
function wipeChoice() { return [...document.querySelectorAll<HTMLInputElement>('#wipeList input:checked')].map(i => i.value); }
function refreshWipe() {
  const keys = wipeChoice();
  const w = $('wipeWarn');
  w.hidden = !keys.includes('autosave');
  w.textContent = `“${doc.name}” is deleted from this browser. Save it as a .mcstructure first if you want to keep it.`;
  $('wipeSaveFirst').hidden = !keys.includes('autosave');
  $<HTMLButtonElement>('wipeGo').disabled = !keys.length;
  $('wipeGo').textContent = keys.length === DATA_KEYS.length || keys.length === document.querySelectorAll('#wipeList input').length
    ? 'Delete everything' : `Delete ${keys.length} selected`;
}
$('wipeSaveFirst').addEventListener('click', () => $('saveBtn').click());
$<HTMLDialogElement>('clearDialog').addEventListener('close', async () => {
  const dlg = $<HTMLDialogElement>('clearDialog');
  if (dlg.returnValue !== 'wipe') return;
  const keys = wipeChoice();
  if (!keys.length) return;
  wiping = true;
  clearTimeout(saveTimer);
  try {
    if (!keys.includes('autosave')) { wiping = false; await saveNow(); wiping = true; }
    for (const k of keys) await store.del(k);
    const left = await savedItems();
    await refreshDataList();
    toast(left.length ? `Deleted. The page starts again now.` : 'Everything the editor saved in this browser is deleted. The page starts again now.');
  } catch (e) {
    wiping = false;
    toast('Could not delete: ' + (e as Error).message);
    return;
  }
  setTimeout(() => { if (!(window as any).__noReload) location.reload(); }, 900);
});

// ---------- layers ----------
const layer = $<HTMLInputElement>('layer');
function refreshLayers() {
  const h = doc.size[1];
  layer.max = String(h);
  layer.value = String(view.maxLayer === Infinity ? h : view.maxLayer);
  $('layerLabel').textContent = view.maxLayer === Infinity ? `All layers (0 to ${h - 1})` : `Layers 0 to ${view.maxLayer} of ${h - 1} (top one: ${view.maxLayer})`;
}
function setLayer(y: number) {
  const h = doc.size[1];
  view.setMaxLayer(y >= h ? Infinity : Math.max(0, y));
  if (inspected && inspected[1] > view.maxLayer) inspect(null);
  refreshLayers();
}
layer.addEventListener('input', () => setLayer(+layer.value));
const layerStep = (d: number) => {
  const h = doc.size[1];
  const cur = view.maxLayer === Infinity ? h - 1 : view.maxLayer; // "all" counts as the top layer
  setLayer(Math.min(h, Math.max(0, cur + d)));
};
$('layerDown').addEventListener('click', () => layerStep(-1));
$('layerUp').addEventListener('click', () => layerStep(1));
$('layerAll').addEventListener('click', () => setLayer(Infinity));

// ---------- structure panel ----------
$('resizeBtn').addEventListener('click', () => {
  const size: Vec3 = clampSize([+($('sizeX') as HTMLInputElement).value, +($('sizeY') as HTMLInputElement).value, +($('sizeZ') as HTMLInputElement).value]);
  const old = doc.size;
  if (doc.resize(size)) {
    const cut = size[0] < old[0] || size[1] < old[1] || size[2] < old[2];
    toast(`Size is now ${size.join(' × ')}${cut ? '. Undo brings back anything cut off.' : ''}`);
  }
});
for (const r of document.querySelectorAll<HTMLInputElement>('input[name=eraseTo]')) {
  r.addEventListener('change', () => { eraseToVoid = r.value === 'void' && r.checked; saveSettings(); });
}

// ---------- mouse in the 3D view ----------
const canvas = view.renderer.domElement;
let down: { x: number; y: number; button: number; t: number; alt: boolean; shift: boolean } | null = null;
canvas.addEventListener('pointerdown', e => {
  down = { x: e.clientX, y: e.clientY, button: e.button, t: performance.now(), alt: e.altKey, shift: e.shiftKey };
  if (e.button === 1) e.preventDefault(); // no auto-scroll
});
canvas.addEventListener('auxclick', e => e.preventDefault());
canvas.addEventListener('mousedown', e => { if (e.button === 1) e.preventDefault(); }); // no auto-scroll on middle click
canvas.addEventListener('pointerup', e => {
  const d = down; down = null;
  if (!d || d.button !== e.button) return;
  if (Math.hypot(e.clientX - d.x, e.clientY - d.y) > 5 || performance.now() - d.t > 600) return; // that was a drag
  if (!book) { toast('Choose your vanilla pack first, so you can see what you build.'); return; }
  const a = view.aim();
  if (pasting) { if (d.button === 0) pasteHere(); return; }
  if (d.button === 1 || (d.button === 0 && d.alt)) return pick(a);
  if (tool === 'select') {
    if (d.button === 0) inspect(a.block ? [a.block.x, a.block.y, a.block.z] : null);
  } else if (tool === 'build') {
    if (d.button === 2) placeAt(a);
    else if (d.button === 0) eraseAt(a);
  } else if (d.button === 0) {
    if (!a.cell) return;
    if (d.shift && boxA) boxB = a.cell;
    else if (!boxA || boxB) { boxA = a.cell; boxB = null; }
    else boxB = a.cell;
    refreshBox();
  }
});
function placeAt(a: Aim) {
  if (!a.place) {
    if (a.outside) toast(a.outside[1] > (view.maxLayer === Infinity ? 1e9 : view.maxLayer)
      ? 'That spot is above the layers shown.' : 'That spot is outside the structure. Make it bigger under Structure.');
    return;
  }
  const b = withoutDerived(autoStates ? placementStates(selected, a.block?.face ?? 'up', a.fracY) : selected);
  doc.place(a.place[0], a.place[1], a.place[2], b, `Place ${labelOf(b.name)}`);
}
function eraseAt(a: Aim) {
  if (!a.block) return;
  doc.erase(a.block.x, a.block.y, a.block.z, eraseToVoid, 'Remove ' + labelOf(doc.get(a.block.x, a.block.y, a.block.z)?.name ?? 'block'));
}
function pick(a: Aim) {
  if (!a.block) return;
  const b = doc.get(a.block.x, a.block.y, a.block.z);
  if (!b || isAir(b)) return;
  choose(b);
}

// ---------- keys ----------
addEventListener('keydown', e => {
  if (isTyping(e)) return;
  if ((e.target as HTMLElement)?.tagName === 'BUTTON' && (e.key === 'Enter' || e.key === ' ')) return;
  if (document.querySelector('dialog[open]')) return;
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.code === 'KeyZ') { e.preventDefault(); e.shiftKey ? redo() : undo(); return; }
  if (mod && e.code === 'KeyY') { e.preventDefault(); redo(); return; }
  if (mod && e.code === 'KeyS') { e.preventDefault(); $('saveBtn').click(); return; }
  if (mod && e.code === 'KeyC') { if (currentBox()) { e.preventDefault(); copyBox(); } return; }
  if (mod && e.code === 'KeyX') { if (currentBox()) { e.preventDefault(); copyBox(true); } return; }
  if (mod && e.code === 'KeyV') { e.preventDefault(); startPaste(); return; }
  if (mod) return;
  if (pasting) {
    if (e.code === 'KeyR') { moveClip(e.shiftKey ? 'ccw' : 'cw'); return; }
    if (e.code === 'KeyM') { moveClip(e.shiftKey ? 'mirrorZ' : 'mirrorX'); return; }
    if (e.code === 'Escape' || e.code === 'Enter') { stopPaste(); return; }
  }
  if (/^Digit[1-9]$/.test(e.code)) { const b = recent[+e.code.slice(5) - 1]; if (b) choose(b, true); return; }
  switch (e.code) {
    case 'KeyR': turnSelected(e.shiftKey); break;
    case 'KeyI': setTool('select'); break;
    case 'KeyB': setTool('build'); break;
    case 'KeyV': setTool('box'); break;
    case 'KeyF': view.frame(); break;
    case 'KeyT': view.look('top'); break;
    case 'KeyG': view.look('front'); break;
    case 'KeyH': view.look('side'); break;
    case 'BracketLeft': case 'PageDown': e.preventDefault(); layerStep(-1); break;
    case 'BracketRight': case 'PageUp': e.preventDefault(); layerStep(1); break;
    case 'Slash': e.preventDefault(); search.focus(); search.select(); break;
    case 'Enter': if (tool === 'box' && boxA) fillBox(); break;
    case 'Delete': case 'Backspace': if (tool === 'box' && boxA) { e.preventDefault(); clearBox(); } break;
    case 'Escape': if (boxA) { boxA = boxB = null; refreshBox(); } else inspect(null); break;
  }
});

// ---------- drag and drop ----------
stage.addEventListener('dragover', e => { e.preventDefault(); stage.classList.add('over'); });
stage.addEventListener('dragleave', () => stage.classList.remove('over'));
stage.addEventListener('drop', async e => {
  e.preventDefault(); stage.classList.remove('over');
  const entry = [...(e.dataTransfer?.items ?? [])][0]?.webkitGetAsEntry?.();
  if (entry?.isDirectory) { choosePack(async () => filesFromBrowser(await readDir(entry as FileSystemDirectoryEntry))); return; }
  const files = [...(e.dataTransfer?.files ?? [])];
  if (!files.length) return;
  const f = files[0];
  if (files.length > 1 || /\.(mcstructure|nbt)$/i.test(f.name)) openFiles(files);
  else if (/\.(zip|mcpack)$/i.test(f.name)) choosePack(async () => filesFromZip(new Uint8Array(await f.arrayBuffer())));
  else if (/\.json$/i.test(f.name)) { if (await useConverterJson(f) === 'other') loadListText(await f.text(), f.name); }
  else if (/\.(txt|log)$/i.test(f.name)) loadListText(await f.text(), f.name);
  else toast(`${f.name} isn't something the editor opens. It takes .mcstructure and .nbt files, the vanilla pack, or the block list.`);
});
async function readDir(dir: FileSystemDirectoryEntry): Promise<File[]> {
  const out: File[] = [];
  const walk = async (d: FileSystemDirectoryEntry, path: string): Promise<void> => {
    const reader = d.createReader();
    for (;;) {
      const batch = await new Promise<FileSystemEntry[]>((res, rej) => reader.readEntries(res, rej));
      if (!batch.length) break;
      for (const en of batch) {
        if (en.isDirectory) await walk(en as FileSystemDirectoryEntry, path + en.name + '/');
        else {
          const file = await new Promise<File>((res, rej) => (en as FileSystemFileEntry).file(res, rej));
          Object.defineProperty(file, 'webkitRelativePath', { value: path + en.name });
          out.push(file);
        }
      }
    }
  };
  await walk(dir, dir.name + '/');
  return out;
}

// ---------- every frame: aim, outlines, what's under the mouse ----------
view.onBuilt = (done, total) => {
  if (!book) return;
  if (done < total) { msg.hidden = false; msg.firstElementChild!.textContent = `Drawing… ${Math.round(done / total * 100)}%`; }
  else msg.hidden = true;
};
let lastCoords = '';
function frame() {
  view.tick();
  const a = view.aim();
  view.showAim(a, tool === 'build' && !pasting);
  if (tool === 'box' && boxA && !boxB && a.cell && !pasting) view.showBox(doc.clampBox([boxA[0], boxA[1], boxA[2], ...a.cell]));
  if (pasting && clip) {
    const base = a.place ?? a.cell;
    pasteAt = base ? [base[0] - Math.floor((clip.size[0] - 1) / 2), base[1], base[2] - Math.floor((clip.size[2] - 1) / 2)] : null;
    view.showPaste(pasteAt, clip.size);
  }
  showCoords(a);
  requestAnimationFrame(frame);
}
/** The readout in the corner: where the mouse is, what's there, and the size of a box being drawn. */
function showCoords(a: Aim) {
  let t = '';
  const c = a.block ? [a.block.x, a.block.y, a.block.z] : a.cell;
  if (c) {
    const b = a.block ? doc.get(a.block.x, a.block.y, a.block.z) : null;
    t = `x ${c[0]}  y ${c[1]}  z ${c[2]}` + (b && !isAir(b) ? `|${labelOf(b.name)}` : '');
  }
  if (pasting && clip && pasteAt) t = `paste at ${pasteAt.join(', ')}|${sizeText(clip.size)}`;
  else if (tool === 'box' && boxA) {
    const e = boxB ?? (a.cell as Vec3 | null) ?? boxA;
    const sz = [Math.abs(e[0] - boxA[0]) + 1, Math.abs(e[1] - boxA[1]) + 1, Math.abs(e[2] - boxA[2]) + 1];
    t = (t ? t + '|' : '') + `box ${sizeText(sz)}`;
  }
  if (t === lastCoords) return;
  lastCoords = t;
  const el = $('coords');
  el.replaceChildren();
  t.split('|').forEach((part, i) => {
    if (i) el.append('  ·  ');
    if (i === 0) el.append(part); else { const b = document.createElement('b'); b.textContent = part; el.append(b); }
  });
}

// ---------- the selected block ----------
function inspect(c: [number, number, number] | null) {
  inspected = c;
  if (c && currentTab() !== 'Build') showTab('Build');
  renderInspected();
}
function renderInspected() {
  const box = $('selInfo');
  box.replaceChildren();
  const b = inspected ? doc.get(...inspected) : null;
  if (!inspected || !b || isAir(b) || !doc.inside(...inspected)) {
    inspected = null;
    view.showSelected(null);
    $('selActions').hidden = true;
    box.className = 'mut';
    box.textContent = tool === 'select' || !book
      ? 'Click a block to see its name and states. Esc clears it.'
      : 'Pick the Select tool (I) and click a block to see its name and states.';
    return;
  }
  view.showSelected(inspected);
  $('selActions').hidden = false;
  box.className = 'picked';
  const title = document.createElement('b');
  title.textContent = labelOf(b.name);
  const code = document.createElement('code');
  code.textContent = `${b.name} at ${inspected.join(', ')}`;
  const dl = document.createElement('dl');
  dl.className = 'kv';
  const add = (k: string, v: string) => { const dt = document.createElement('dt'); dt.textContent = k; const dd = document.createElement('dd'); dd.textContent = v; dl.append(dt, dd); };
  for (const [k, v] of Object.entries(b.states)) add(short(k).replace(/_/g, ' '), String(v));
  const w = doc.get(...inspected, 1);
  if (w && !isAir(w)) add('also holds', labelOf(w.name));
  const jn = javaNameOf(b, convOpts.customMap);
  add('in Java', jn ? short(jn) : 'none (add-on or Bedrock-only block)');
  if (!dl.children.length) add('states', 'none');
  box.append(iconEl(b, 44), title, code, dl);
}
$('selUse').addEventListener('click', () => { const b = inspected && doc.get(...inspected); if (b) { choose(b); setTool('build'); } });

// ---------- start ----------
async function start() {
  setTool('select');
  renderInspected();
  // settings and block list from earlier visits
  const s = await store.get<Settings>('settings');
  if (s) {
    recent = s.recent ?? [];
    if (s.selected?.name) selected = withoutDerived(s.selected);
    recent = recent.map(withoutDerived);
    eraseToVoid = !!s.eraseToVoid;
    autoStates = s.autoStates ?? true;
    theme = s.theme ?? 'system';
    $<HTMLInputElement>('autoStates').checked = autoStates;
    for (const r of document.querySelectorAll<HTMLInputElement>('input[name=eraseTo]')) r.checked = (r.value === 'void') === eraseToVoid;
  }
  const listText = await store.get<string>('blocklist');
  if (listText) { try { table = readBlockListFile(listText); } catch { /* keep the stand-in */ } }
  applyTheme();
  refreshListStatus();
  refreshConvOptions();
  refreshDataList();
  if (!recent.length) recent = ['minecraft:stone', 'minecraft:oak_planks', 'minecraft:oak_log', 'minecraft:glass', 'minecraft:stone_bricks']
    .filter(id => table.get(id)).map(id => table.defaultState(id));

  // the structure from last time
  const auto = await store.get<Autosave>('autosave');
  let restored = false;
  if (auto?.bytes) {
    try { attach(EditDoc.fromBytes(auto.bytes, auto.name)); restored = true; } catch { attach(doc); }
  } else attach(doc);
  if (restored) $('saveState').textContent = `Opened where you left off (${new Date(auto!.savedAt).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })})`;
  savedVersion = doc.version; savedName = doc.name;
  if (await store.get('previous')) $('previousBtn').hidden = false;

  renderResults();
  renderPicked();
  renderHotbar();
  requestAnimationFrame(frame);

  // the pack from last time
  const st = $('packStatus'), bar = $<HTMLProgressElement>('packProgress');
  st.textContent = 'Looking for the pack you used last time…';
  msg.firstElementChild!.textContent = 'Getting ready…';
  bar.hidden = false;
  try {
    const l = await rememberedPack(f => { bar.value = f; });
    if (l) packReady(l, 'Pack ready');
    else { st.textContent = ''; msg.firstElementChild!.textContent = painter?.downloadTextures ? 'Press Download textures under Files to start.' : 'Choose your vanilla resource pack under Files to start.'; showTab('Files'); }
  } catch (e) {
    st.className = 'warn';
    st.textContent = 'The remembered pack could not be read, so please choose it again. ' + (e as Error).message;
    msg.firstElementChild!.textContent = 'Choose your vanilla resource pack under Files to start.';
    showTab('Files');
  } finally { bar.hidden = true; }
}
start();
