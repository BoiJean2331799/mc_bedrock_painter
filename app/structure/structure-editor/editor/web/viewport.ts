// The 3D view: camera, the structure (drawn by the shared renderer), what the mouse is aiming at,
// outlines, the floor grid, the selection box and the layer cut.
import * as THREE from 'three';
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js';
import { StructureView, selectionBox } from '../../renderer/src/three/view.ts';
import type { BlockBook } from '../../renderer/src/blocks.ts';
import type { EditDoc, Box } from '../src/doc.ts';
import type { McStructure } from '../../core/index.ts';
import type { Face } from '../src/orient.ts';

export interface Aim {
  /** the block under the mouse, with the side that was hit */
  block: { x: number; y: number; z: number; face: Face } | null;
  /** where a new block would go (next to the block, or on the floor), or null outside the structure */
  place: [number, number, number] | null;
  /** how high on the hit block's side the mouse is, 0..1 (for top or bottom slabs) */
  fracY: number;
  /** the cell for box corners: the block itself, or the floor cell */
  cell: [number, number, number] | null;
  /** a new block's spot that falls outside the structure (to explain why nothing happened) */
  outside?: [number, number, number];
}

const FACE_VEC: Record<Face, [number, number, number]> = {
  down: [0, -1, 0], up: [0, 1, 0], north: [0, 0, -1], south: [0, 0, 1], west: [-1, 0, 0], east: [1, 0, 0],
};

export class Viewport {
  readonly renderer: THREE.WebGLRenderer;
  readonly scene = new THREE.Scene();
  readonly camera = new THREE.PerspectiveCamera(60, 1, 0.05, 4000);
  readonly controls: OrbitControls;
  view: StructureView | null = null;
  doc: EditDoc;
  private book: BlockBook | null = null;
  readonly aimOutline = selectionBox(0xffffff);
  readonly placeOutline = selectionBox(0xff7cbd);
  /** the block clicked with the Select tool */
  readonly selectedOutline = selectionBox(0xff3fa4);
  private bounds = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.35 }));
  private grid = new THREE.LineSegments(new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.16 }));
  private boxLines: THREE.LineSegments;
  private boxFill: THREE.Mesh;
  /** where a paste would land: an outline, and the copied blocks drawn see-through */
  private pasteLines: THREE.LineSegments;
  private ghost: StructureView | null = null;
  /** highest layer shown; Infinity shows all */
  maxLayer = Infinity;
  readonly pointer = new THREE.Vector2();
  pointerIn = false;
  private raycaster = new THREE.Raycaster();
  private keys = new Set<string>();
  onBuilt?: (done: number, total: number) => void;

  readonly stage: HTMLElement;

  constructor(stage: HTMLElement, doc: EditDoc) {
    this.stage = stage;
    this.doc = doc;
    this.renderer = new THREE.WebGLRenderer({ antialias: true, preserveDrawingBuffer: false });
    this.renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    stage.prepend(this.renderer.domElement);
    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = true;
    this.controls.dampingFactor = 0.15;
    // left drag turns, right drag moves, wheel zooms; the middle button is kept for picking blocks
    this.controls.mouseButtons = { LEFT: THREE.MOUSE.ROTATE, MIDDLE: -1 as any, RIGHT: THREE.MOUSE.PAN };
    this.controls.screenSpacePanning = true;
    this.controls.zoomToCursor = true;
    this.controls.minDistance = 1.5;

    const boxGeo = new THREE.BoxGeometry(1, 1, 1);
    this.boxLines = new THREE.LineSegments(new THREE.EdgesGeometry(boxGeo),
      new THREE.LineBasicMaterial({ color: 0xffd34d, depthTest: false, transparent: true }));
    this.boxLines.renderOrder = 5;
    this.boxFill = new THREE.Mesh(boxGeo, new THREE.MeshBasicMaterial({ color: 0xffd34d, transparent: true, opacity: 0.12, depthWrite: false }));
    this.boxFill.renderOrder = 4;
    this.boxLines.visible = this.boxFill.visible = false;
    this.pasteLines = new THREE.LineSegments(new THREE.EdgesGeometry(boxGeo),
      new THREE.LineBasicMaterial({ color: 0x5ee0ff, depthTest: false, transparent: true }));
    this.pasteLines.renderOrder = 6;
    this.pasteLines.visible = false;
    this.scene.add(this.pasteLines);
    this.placeOutline.scale.setScalar(0.96);
    (this.aimOutline.material as THREE.LineBasicMaterial).opacity = 0.45; // hover is only a faint outline
    this.selectedOutline.scale.setScalar(1.012);
    this.scene.add(this.selectedOutline);
    this.scene.add(this.aimOutline, this.placeOutline, this.bounds, this.grid, this.boxLines, this.boxFill);

    new ResizeObserver(() => this.resize()).observe(stage);
    this.resize();
    this.setSky();
    matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => this.setSky());

    const el = this.renderer.domElement;
    el.addEventListener('pointermove', e => {
      const r = el.getBoundingClientRect();
      this.pointer.set((e.clientX - r.left) / r.width * 2 - 1, -(e.clientY - r.top) / r.height * 2 + 1);
      this.pointerIn = true;
    });
    el.addEventListener('pointerleave', () => { this.pointerIn = false; });
    el.addEventListener('contextmenu', e => e.preventDefault());
    addEventListener('keydown', e => { if (!isTyping(e) && !e.ctrlKey && !e.metaKey && !e.altKey) this.keys.add(e.code); });
    addEventListener('keyup', e => this.keys.delete(e.code));
    addEventListener('blur', () => this.keys.clear());
    this.frameShape();
  }

  /** Match the sky to the page's theme (after the theme changes). */
  refreshSky() { this.setSky(); }

  private setSky() {
    this.scene.background = new THREE.Color(getComputedStyle(this.stage).backgroundColor || '#123241');
  }

  private resize() {
    const w = this.stage.clientWidth, h = this.stage.clientHeight;
    this.renderer.setSize(w, h, false);
    this.renderer.domElement.style.width = w + 'px';
    this.renderer.domElement.style.height = h + 'px';
    this.camera.aspect = w / Math.max(1, h);
    this.camera.updateProjectionMatrix();
  }

  /** Use a texture book (after the pack is read). */
  setBook(book: BlockBook) {
    this.book = book;
    if (this.ghost) { this.scene.remove(this.ghost.group); this.ghost.dispose(); this.ghost = null; }
    if (this.view) { this.scene.remove(this.view.group); this.view.dispose(); }
    this.view = new StructureView(book, this.doc.s);
    this.view.onBuilt = (d, t) => this.onBuilt?.(d, t);
    this.scene.add(this.view.group);
    this.view.mesher.maxY = this.maxLayer;
    this.view.rebuildAll();
  }

  /** Show another structure, or the same one after a resize. */
  setDoc(doc: EditDoc, frame = true) {
    this.doc = doc;
    if (this.maxLayer >= doc.size[1]) this.maxLayer = Infinity;
    this.frameShape();
    if (this.view) { this.view.mesher.maxY = this.maxLayer; this.view.rebuildAll(doc.s); }
    if (frame) this.frame();
  }

  /** Cells changed: rebuild what shows them. */
  changed(box: Box | 'all') {
    if (box === 'all' && !this.view) { if (this.maxLayer >= this.doc.size[1]) this.maxLayer = Infinity; this.frameShape(); return; }
    if (!this.view) return;
    if (box === 'all') {
      if (this.maxLayer >= this.doc.size[1]) { this.maxLayer = Infinity; this.view.mesher.maxY = Infinity; }
      this.view.rebuildAll(this.doc.s); this.frameShape(); return;
    }
    this.view.changed(box[0], box[1], box[2], box[3], box[4], box[5]);
  }

  /** Outline of the structure and the grid on the floor (or on the layer being shown). */
  private frameShape() {
    const [sx, sy, sz] = this.doc.size;
    const box = new THREE.BoxGeometry(sx, sy, sz);
    box.translate(sx / 2, sy / 2, sz / 2);
    this.bounds.geometry.dispose();
    this.bounds.geometry = new THREE.EdgesGeometry(box);
    this.drawGrid();
  }

  private drawGrid() {
    const [sx, sy, sz] = this.doc.size;
    const y = this.floorY() + 0.002;
    const pts: number[] = [];
    for (let x = 0; x <= sx; x++) pts.push(x, y, 0, x, y, sz);
    for (let z = 0; z <= sz; z++) pts.push(0, y, z, sx, y, z);
    this.grid.geometry.dispose();
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(pts, 3));
    this.grid.geometry = g;
    (this.grid.material as THREE.LineBasicMaterial).opacity = this.maxLayer === Infinity ? 0.16 : 0.32;
    void sy;
  }

  /** The height new blocks sit on when nothing is under the mouse: the floor, or the top layer shown. */
  floorY() { return this.maxLayer === Infinity ? 0 : Math.max(0, Math.min(this.doc.size[1] - 1, this.maxLayer)); }

  /** Show layers 0..y only (Infinity shows all). */
  setMaxLayer(y: number) {
    this.maxLayer = y >= this.doc.size[1] ? Infinity : Math.max(0, y);
    this.view?.setMaxY(this.maxLayer);
    this.drawGrid();
  }

  /** Point the camera at the whole structure. */
  frame() {
    const [x, y, z] = this.doc.size;
    const r = Math.max(5, Math.hypot(x, Math.min(y, 40), z) / 2);
    const centre = new THREE.Vector3(x / 2, Math.min(y, 40) / 4, z / 2);
    this.controls.target.copy(centre);
    this.camera.position.copy(centre).add(new THREE.Vector3(r * 0.9, r * 0.85, r * 1.25));
    this.camera.far = Math.max(500, r * 30);
    this.camera.updateProjectionMatrix();
    this.controls.update();
  }

  /** Turn the camera to look at one block, close up, keeping the current direction. */
  focus(c: readonly [number, number, number]) {
    const t = new THREE.Vector3(c[0] + 0.5, c[1] + 0.5, c[2] + 0.5);
    const dir = this.camera.position.clone().sub(this.controls.target).normalize();
    this.controls.target.copy(t);
    this.camera.position.copy(t).add(dir.multiplyScalar(9));
    this.controls.update();
  }

  /** Look at the structure from above, from the front (south) or from the side (east). */
  look(from: 'top' | 'front' | 'side') {
    const [x, y, z] = this.doc.size;
    const centre = new THREE.Vector3(x / 2, y / 2, z / 2);
    const fov = this.camera.fov * Math.PI / 180;
    const span = from === 'top' ? Math.max(x, z * this.camera.aspect) : from === 'front' ? Math.max(y, x / this.camera.aspect) : Math.max(y, z / this.camera.aspect);
    const d = Math.max(6, (span / 2) / Math.tan(fov / 2) * 1.15 + (from === 'top' ? y / 2 : from === 'front' ? z / 2 : x / 2));
    const off = from === 'top' ? new THREE.Vector3(0, d, 0.001 * d) : from === 'front' ? new THREE.Vector3(0, 0, d) : new THREE.Vector3(d, 0, 0);
    this.controls.target.copy(centre);
    this.camera.position.copy(centre).add(off);
    this.camera.far = Math.max(500, d * 30);
    this.camera.updateProjectionMatrix();
    this.controls.update();
  }

  /** Blocks to show see-through where a paste would go (null hides them). */
  setGhost(s: McStructure | null) {
    if (!s) { if (this.ghost) this.ghost.group.visible = false; this.pasteLines.visible = false; return; }
    if (this.book) {
      if (!this.ghost) {
        this.ghost = new StructureView(this.book, s, { frameBudget: 6 });
        for (const m of Object.values(this.ghost.materials)) { m.transparent = true; m.opacity = 0.55; m.depthWrite = false; }
        this.ghost.group.renderOrder = 3;
        this.scene.add(this.ghost.group);
      }
      this.ghost.rebuildAll(s);
      this.ghost.group.visible = true;
    }
  }

  /** Move the paste outline and see-through blocks so their low corner sits at `at`. */
  showPaste(at: [number, number, number] | null, size: [number, number, number]) {
    this.pasteLines.visible = !!at;
    if (this.ghost) this.ghost.group.visible = !!at;
    if (!at) return;
    const [w, h, d] = size;
    this.pasteLines.position.set(at[0] + w / 2, at[1] + h / 2, at[2] + d / 2);
    this.pasteLines.scale.set(w + 0.04, h + 0.04, d + 0.04);
    this.ghost?.group.position.set(at[0], at[1], at[2]);
  }

  /** What the mouse points at. */
  aim(): Aim {
    const none: Aim = { block: null, place: null, fracY: 0, cell: null };
    if (!this.pointerIn) return none;
    this.raycaster.setFromCamera(this.pointer, this.camera);
    const ray = this.raycaster.ray;
    const hit = this.view?.pick(ray) ?? null;
    // the floor (or the top layer shown), inside the structure's footprint
    const fy = this.floorY();
    let floor: { cell: [number, number, number]; dist: number } | null = null;
    if (Math.abs(ray.direction.y) > 1e-6) {
      const t = (fy - ray.origin.y) / ray.direction.y;
      if (t > 0) {
        const p = ray.origin.clone().addScaledVector(ray.direction, t);
        const cx = Math.floor(p.x), cz = Math.floor(p.z);
        const [sx, , sz] = this.doc.size;
        if (cx >= 0 && cz >= 0 && cx < sx && cz < sz && ray.origin.y > fy) floor = { cell: [cx, fy, cz], dist: t };
      }
    }
    if (hit && (!floor || hit.dist <= floor.dist + 1e-3)) {
      const face = hit.face as Face;
      const v = FACE_VEC[face];
      const p: [number, number, number] = [hit.x + v[0], hit.y + v[1], hit.z + v[2]];
      const point = ray.origin.clone().addScaledVector(ray.direction, hit.dist);
      const fracY = Math.min(1, Math.max(0, point.y - hit.y));
      const ok = this.doc.inside(...p) && (this.maxLayer === Infinity || p[1] <= this.maxLayer);
      return { block: { x: hit.x, y: hit.y, z: hit.z, face }, place: ok ? p : null, fracY, cell: [hit.x, hit.y, hit.z], outside: ok ? undefined : p };
    }
    if (floor) return { block: null, place: floor.cell, fracY: 0, cell: floor.cell };
    return none;
  }

  /** Draw the outlines for the current aim. `showPlace` marks where a new block would go. */
  showAim(a: Aim, showPlace: boolean) {
    this.aimOutline.visible = !!a.block;
    if (a.block) this.aimOutline.position.set(a.block.x + 0.5, a.block.y + 0.5, a.block.z + 0.5);
    const p = showPlace ? a.place : null;
    this.placeOutline.visible = !!p;
    if (p) this.placeOutline.position.set(p[0] + 0.5, p[1] + 0.5, p[2] + 0.5);
  }

  /** Outline around the selected block (null hides it). */
  showSelected(c: [number, number, number] | null) {
    this.selectedOutline.visible = !!c;
    if (c) this.selectedOutline.position.set(c[0] + 0.5, c[1] + 0.5, c[2] + 0.5);
  }

  /** The yellow selection box (null hides it). */
  showBox(b: Box | null) {
    this.boxLines.visible = this.boxFill.visible = !!b;
    if (!b) return;
    const [x0, y0, z0, x1, y1, z1] = b;
    const w = x1 - x0 + 1, h = y1 - y0 + 1, d = z1 - z0 + 1;
    for (const o of [this.boxLines, this.boxFill]) {
      o.position.set(x0 + w / 2, y0 + h / 2, z0 + d / 2);
      o.scale.set(w + 0.02, h + 0.02, d + 0.02);
    }
  }

  /** WASD moves, Q and E go down and up; speed grows with the zoom. */
  private moveWithKeys(dt: number) {
    if (!this.keys.size) return;
    const k = this.keys;
    const f = new THREE.Vector3();
    this.camera.getWorldDirection(f);
    f.y = 0;
    if (f.lengthSq() < 1e-6) f.set(0, 0, -1);
    f.normalize();
    const r = new THREE.Vector3().crossVectors(f, new THREE.Vector3(0, 1, 0));
    const m = new THREE.Vector3();
    if (k.has('KeyW')) m.add(f);
    if (k.has('KeyS')) m.sub(f);
    if (k.has('KeyD')) m.add(r);
    if (k.has('KeyA')) m.sub(r);
    if (k.has('KeyE')) m.y += 1;
    if (k.has('KeyQ')) m.y -= 1;
    if (!m.lengthSq()) return;
    const dist = this.camera.position.distanceTo(this.controls.target);
    m.normalize().multiplyScalar(Math.max(4, dist * 0.9) * dt);
    this.camera.position.add(m);
    this.controls.target.add(m);
  }

  private last = performance.now();
  tick() {
    const now = performance.now();
    const dt = Math.min(0.1, (now - this.last) / 1000);
    this.last = now;
    this.moveWithKeys(dt);
    this.controls.update();
    this.renderer.render(this.scene, this.camera);
  }

  get hasBook() { return !!this.book; }
}

export function isTyping(e: Event): boolean {
  const t = e.target as HTMLElement | null;
  return !!t && (t.tagName === 'INPUT' || t.tagName === 'SELECT' || t.tagName === 'TEXTAREA' || t.isContentEditable);
}
