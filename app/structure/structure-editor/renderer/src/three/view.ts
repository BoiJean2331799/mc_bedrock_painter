// three.js side: turns the mesher's sections into meshes and keeps them up to date as the structure changes.
import * as THREE from 'three';
import type { Atlas } from '../atlas.ts';
import { BlockBook } from '../blocks.ts';
import { Mesher, SECTION, type MeshArrays, type RenderStructure, type SectionMesh } from '../mesher.ts';
import type { ResourcePack } from '../pack.ts';
import type { Dir } from '../pack.ts';
import type { Layer } from '../shapes.ts';

export interface StructureViewOptions {
  /** milliseconds of meshing per animation frame while building, so the page stays responsive */
  frameBudget?: number;
}

/** The texture sheet as a three.js texture: sharp pixels, no smoothing. */
export function atlasTexture(atlas: Atlas): THREE.DataTexture {
  const t = new THREE.DataTexture(atlas.data as Uint8Array<ArrayBuffer>, atlas.width, atlas.height, THREE.RGBAFormat);
  t.magFilter = THREE.NearestFilter;
  t.minFilter = THREE.NearestFilter;
  t.generateMipmaps = false;
  t.colorSpace = THREE.SRGBColorSpace;
  t.needsUpdate = true;
  return t;
}

export function blockMaterials(texture: THREE.Texture): Record<Layer, THREE.Material> {
  return {
    opaque: new THREE.MeshBasicMaterial({ map: texture, vertexColors: true }),
    cutout: new THREE.MeshBasicMaterial({ map: texture, vertexColors: true, alphaTest: 0.5 }),
    blend: new THREE.MeshBasicMaterial({ map: texture, vertexColors: true, transparent: true, depthWrite: false }),
  };
}

function geometry(m: MeshArrays): THREE.BufferGeometry {
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.BufferAttribute(m.position, 3));
  g.setAttribute('uv', new THREE.BufferAttribute(m.uv, 2));
  // shading is worked out on screen colours (like the game); three.js mixes in linear light, so convert
  const lin = new Float32Array(m.color.length);
  for (let i = 0; i < lin.length; i++) lin[i] = Math.pow(m.color[i], 2.2);
  g.setAttribute('color', new THREE.BufferAttribute(lin, 3));
  g.setIndex(new THREE.BufferAttribute(m.index, 1));
  g.computeBoundingSphere();
  return g;
}

/**
 * Shows a structure. Add `view.group` to a scene. One block is one unit; the structure's
 * corner is at the group's origin.
 */
export class StructureView {
  readonly group = new THREE.Group();
  readonly mesher: Mesher;
  readonly texture: THREE.DataTexture;
  readonly materials: Record<Layer, THREE.Material>;
  private meshes = new Map<string, THREE.Mesh[]>();
  private queue: [number, number, number][] = [];
  private queued = new Set<string>();
  private frameBudget: number;
  private running = false;
  /** called after queued sections are built */
  onBuilt?: (done: number, total: number) => void;

  constructor(book: BlockBook, structure: RenderStructure, opts: StructureViewOptions = {}) {
    this.mesher = new Mesher(book, structure);
    this.texture = atlasTexture(book.atlas);
    this.materials = blockMaterials(this.texture);
    this.frameBudget = opts.frameBudget ?? 12;
    this.group.name = 'structure';
  }

  static fromPack(pack: ResourcePack, atlas: Atlas, structure: RenderStructure, opts?: StructureViewOptions) {
    return new StructureView(new BlockBook(pack, atlas), structure, opts);
  }

  /** Rebuild everything (after loading a new structure). */
  rebuildAll(structure?: RenderStructure) {
    if (structure) this.mesher.setStructure(structure);
    for (const k of [...this.meshes.keys()]) this.removeSection(k);
    const [cx, cy, cz] = this.mesher.sectionCounts;
    // bottom layers first, so the build appears from the ground up
    for (let b = 0; b < cy; b++) for (let a = 0; a < cx; a++) for (let c = 0; c < cz; c++) this.enqueue(a, b, c);
    this.pump();
  }

  /** Cells in this box changed: rebuild the sections that show them. */
  changed(x0: number, y0: number, z0: number, x1 = x0, y1 = y0, z1 = z0, now = true) {
    for (const s of this.mesher.sectionsTouching(x0, y0, z0, x1, y1, z1)) {
      if (now) this.buildNow(...s); else this.enqueue(...s);
    }
    if (!now) this.pump();
  }

  /** Palette entries were edited in place (not only added). */
  paletteChanged() { this.mesher.paletteChanged(); this.rebuildAll(); }

  /** Hide everything above height y (Infinity shows all). */
  setMaxY(y: number) {
    const old = this.mesher.maxY;
    if (old === y) return;
    this.mesher.maxY = y;
    const [sx, sy, sz] = this.mesher.size;
    const lo = Math.max(0, Math.min(old, y) - 1), hi = Math.min(sy - 1, Math.max(old === Infinity ? sy : old, y === Infinity ? sy : y) + 1);
    if (lo <= hi) this.changed(0, lo, 0, sx - 1, hi, sz - 1, false);
  }

  /** The block under a ray (e.g. from the mouse), in structure cells, with the side that was hit. */
  pick(ray: THREE.Ray): { x: number; y: number; z: number; face: Dir; dist: number } | null {
    const inv = new THREE.Matrix4().copy(this.group.matrixWorld).invert();
    const r = ray.clone().applyMatrix4(inv);
    // start at the structure's box, so long rays from far away still work
    const box = new THREE.Box3(new THREE.Vector3(0, 0, 0), new THREE.Vector3(...this.mesher.size));
    const start = box.containsPoint(r.origin) ? r.origin : r.intersectBox(box, new THREE.Vector3());
    if (!start) return null;
    const o = start.clone().addScaledVector(r.direction, 1e-4);
    const hit = this.mesher.raycast([o.x, o.y, o.z], [r.direction.x, r.direction.y, r.direction.z]);
    if (hit) hit.dist += start.distanceTo(r.origin);
    return hit;
  }

  /** Waits until every queued section is built. */
  whenBuilt(): Promise<void> {
    return new Promise(res => {
      const check = () => (this.queue.length ? requestAnimationFrame(check) : res());
      check();
    });
  }

  dispose() {
    for (const k of [...this.meshes.keys()]) this.removeSection(k);
    for (const m of Object.values(this.materials)) m.dispose();
    this.texture.dispose();
    this.queue = []; this.queued.clear();
  }

  private enqueue(a: number, b: number, c: number) {
    const k = a + ',' + b + ',' + c;
    if (this.queued.has(k)) return;
    this.queued.add(k);
    this.queue.push([a, b, c]);
  }

  private pump() {
    if (this.running) return;
    this.running = true;
    const total = () => this.queue.length;
    let done = 0;
    const step = () => {
      const t0 = performance.now();
      while (this.queue.length && performance.now() - t0 < this.frameBudget) {
        const [a, b, c] = this.queue.shift()!;
        this.queued.delete(a + ',' + b + ',' + c);
        this.buildNow(a, b, c);
        done++;
      }
      this.onBuilt?.(done, done + total());
      if (this.queue.length) requestAnimationFrame(step);
      else this.running = false;
    };
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(step);
    else { while (this.queue.length) step(); this.running = false; }
  }

  private buildNow(a: number, b: number, c: number) {
    const s = this.mesher.buildSection(a, b, c);
    this.setSection(s);
  }

  private setSection(s: SectionMesh) {
    const k = s.sx + ',' + s.sy + ',' + s.sz;
    this.removeSection(k);
    const list: THREE.Mesh[] = [];
    for (const layer of ['opaque', 'cutout', 'blend'] as Layer[]) {
      const m = s[layer];
      if (!m) continue;
      const mesh = new THREE.Mesh(geometry(m), this.materials[layer]);
      mesh.name = `section ${k} ${layer}`;
      mesh.renderOrder = layer === 'blend' ? 1 : 0;
      mesh.matrixAutoUpdate = false;
      this.group.add(mesh);
      list.push(mesh);
    }
    if (list.length) this.meshes.set(k, list);
  }

  private removeSection(k: string) {
    const list = this.meshes.get(k);
    if (!list) return;
    for (const m of list) { this.group.remove(m); m.geometry.dispose(); }
    this.meshes.delete(k);
  }
}

/** A thin outline box for showing the block under the mouse. */
export function selectionBox(color = 0xffffff): THREE.LineSegments {
  const g = new THREE.EdgesGeometry(new THREE.BoxGeometry(1.004, 1.004, 1.004));
  const l = new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color, depthTest: true, transparent: true, opacity: 0.9 }));
  l.visible = false;
  return l;
}

export { SECTION };
