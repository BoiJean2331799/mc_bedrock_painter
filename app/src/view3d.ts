// The 3D view: a height mesh of what the 2D map shows, lit like the map, with water at
// the sea level, and Minecraft-style blocks around the middle when "Blocks" is on.
// It follows the 2D map and updates while you paint.
import * as THREE from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import { api, type Palettes } from "./api";
import { TILE } from "./map";

/** The most mesh points along one side; more is slower to update while painting. */
const MAX_SIDE = 320;
/** The smallest area the view shows, in blocks, when the 2D map is zoomed far in. */
const MIN_AREA = 256;
/** The side of the square of blocks around the middle. */
const BLOCK_AREA = 128;
/** Trees show when the area is at most this many blocks across. */
const TREE_AREA = 1024;

// Tree shapes by kind (the Rust side's feature ids: oak, birch, spruce, jungle, acacia,
// dark oak, cherry): trunk height, crown radius, trunk colour.
const TREE: [number, number, number][] = [
  [5, 2.3, 0x6b5033],
  [6, 2.0, 0xd9d5c9],
  [7, 2.4, 0x4f3a26],
  [9, 3.0, 0x5c4a2a],
  [5, 2.7, 0x6f6560],
  [7, 3.4, 0x3d2c1a],
  [6, 3.3, 0x4a2c2c],
];
const SPRUCE = 2;

export interface Area {
  x0: number;
  z0: number;
  x1: number;
  z1: number;
}

interface Region {
  x0: number;
  z0: number;
  nx: number;
  nz: number;
  step: number;
}

// Colours by kind of ground (the codes the Rust side sends), sRGB.
const GROUND_TOP: Record<number, number> = {
  1: 0x8a8580, // gravel
  2: 0xd9cc96, // sand under water
  3: 0xdccf9c, // beach sand
  4: 0x6aa84f, // grass
  5: 0x8c8c8c, // stone
  6: 0xf2f5f8, // snow
};
const GROUND_SIDE: Record<number, number> = {
  1: 0x8a8580,
  2: 0xd9cc96,
  3: 0xdccf9c,
  4: 0x8b6544, // dirt
  5: 0x8c8c8c,
  6: 0x8c8c8c, // stone under snow
};

const LAND: [number, [number, number, number]][] = [
  [0, [219, 207, 157]],
  [3, [104, 160, 72]],
  [30, [72, 124, 52]],
  [55, [128, 112, 90]],
  [80, [150, 150, 150]],
];

/** The colour of the smooth mesh at a height, in linear RGB for three.js. */
/** Lake water is kept as its y less this (see terrain::generate::LAKE_BASE). */
const LAKE_BASE = 63;

function meshColour(h: number, sea: number, snow: number, out: THREE.Color) {
  let rgb: [number, number, number];
  if (h < sea) {
    rgb = sea - h >= 12 ? [138, 133, 128] : [217, 204, 150];
  } else if (h >= snow) {
    rgb = [242, 245, 248];
  } else {
    const above = h - sea;
    rgb = LAND[LAND.length - 1][1];
    for (let i = 0; i + 1 < LAND.length; i++) {
      const [h0, c0] = LAND[i];
      const [h1, c1] = LAND[i + 1];
      if (above < h1) {
        const t = (above - h0) / (h1 - h0);
        rgb = [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t];
        break;
      }
    }
  }
  out.setRGB(rgb[0] / 255, rgb[1] / 255, rgb[2] / 255, THREE.SRGBColorSpace);
}

export class View3D {
  readonly element: HTMLElement;
  private renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(50, 1, 0.5, 30000);
  private controls: OrbitControls;
  private terrain: THREE.Mesh;
  private terrainMaterial: THREE.MeshLambertMaterial;
  private hole = { value: new THREE.Vector4(0, 0, 0, 0) };
  private water: THREE.Mesh;
  /** Lakes above the sea, each at its own water level. */
  private lakes: THREE.Mesh;
  private blocks = new THREE.Group();
  private trees = new THREE.Group();
  private structures = new THREE.Group();
  private palettes: Palettes | null = null;
  private region: Region | null = null;
  private sea = 62;
  private snow = 120;
  private open = false;
  private wantBlocks = false;
  private blockArea: { x0: number; z0: number } | null = null;
  private busy = new Set<string>();
  private again = new Set<string>();
  private framed = false;
  /** The side of the area the camera was placed for, in blocks. */
  private size = 0;
  /** The average ground height of the area, where the camera looks. */
  private groundY = 63;
  private needsRender = true;

  constructor(element: HTMLElement) {
    this.element = element;
    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(devicePixelRatio);
    element.prepend(this.renderer.domElement);
    this.scene.background = new THREE.Color(0x9cc4ec);
    this.scene.fog = new THREE.Fog(0x9cc4ec, 2000, 9000);

    this.scene.add(new THREE.HemisphereLight(0xdde8ff, 0x5a5040, 0.8));
    // Light from the north-west, as on the 2D map.
    const sun = new THREE.DirectionalLight(0xffffff, 2.4);
    sun.position.set(-1, 1.6, -1);
    this.scene.add(sun);

    this.terrainMaterial = new THREE.MeshLambertMaterial({ vertexColors: true });
    // Leave a hole where the blocks are, so the two don't show through each other.
    this.terrainMaterial.onBeforeCompile = (shader) => {
      shader.uniforms.hole = this.hole;
      shader.vertexShader = shader.vertexShader
        .replace("#include <common>", "#include <common>\nvarying vec2 vWorldXZ;")
        .replace(
          "#include <project_vertex>",
          "#include <project_vertex>\nvWorldXZ = (modelMatrix * vec4(transformed, 1.0)).xz;",
        );
      shader.fragmentShader = shader.fragmentShader
        .replace("#include <common>", "#include <common>\nvarying vec2 vWorldXZ;\nuniform vec4 hole;")
        .replace(
          "void main() {",
          "void main() {\nif (vWorldXZ.x > hole.x && vWorldXZ.x < hole.z && vWorldXZ.y > hole.y && vWorldXZ.y < hole.w) discard;",
        );
    };
    this.terrain = new THREE.Mesh(new THREE.BufferGeometry(), this.terrainMaterial);
    this.scene.add(this.terrain);

    this.water = new THREE.Mesh(
      new THREE.PlaneGeometry(1, 1).rotateX(-Math.PI / 2),
      new THREE.MeshLambertMaterial({ color: 0x3f76e4, transparent: true, opacity: 0.72, depthWrite: false }),
    );
    this.water.renderOrder = 1;
    this.scene.add(this.water);
    this.lakes = new THREE.Mesh(new THREE.BufferGeometry(), this.water.material);
    this.lakes.renderOrder = 1;
    this.scene.add(this.lakes);
    this.scene.add(this.blocks);
    this.scene.add(this.trees);
    this.scene.add(this.structures);

    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.maxPolarAngle = Math.PI * 0.49;
    this.controls.screenSpacePanning = false;
    this.controls.addEventListener("change", () => {
      this.needsRender = true;
    });
    this.controls.addEventListener("end", () => this.updateBlocks());

    new ResizeObserver(() => this.resize()).observe(element);
    const loop = () => {
      if (this.open && this.needsRender) {
        this.needsRender = false;
        this.renderer.render(this.scene, this.camera);
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  setOpen(open: boolean) {
    this.open = open;
    if (open) {
      this.resize();
      this.refreshAll();
    }
  }

  setBlocks(on: boolean) {
    this.wantBlocks = on;
    this.blockArea = null;
    this.updateBlocks();
  }

  setColours(sea: number, snow: number) {
    if (sea === this.sea && snow === this.snow) return;
    this.sea = sea;
    this.snow = snow;
    this.refreshAll();
  }

  /** The colours of painted ground types and trees. */
  setPalettes(p: Palettes) {
    this.palettes = p;
    this.refreshAll();
  }

  /** Forgets everything, for a newly opened project. */
  reset() {
    this.region = null;
    this.framed = false;
    this.size = 0;
    this.blockArea = null;
    this.clearBlocks();
    this.clearTrees();
    this.clearStructures();
    this.terrain.geometry.dispose();
    this.terrain.geometry = new THREE.BufferGeometry();
    this.needsRender = true;
  }

  /** Points the camera at the whole area again. */
  frame() {
    this.framed = false;
    if (this.region) this.placeCamera(this.region, true);
  }

  /** Follows the 2D map: shows `view`, the part of the map on screen, within `bounds`. */
  follow(view: Area, bounds: Area | null) {
    if (!bounds) return;
    let { x0, z0, x1, z1 } = view;
    const cx = (x0 + x1) / 2;
    const cz = (z0 + z1) / 2;
    const half = Math.max(x1 - x0, z1 - z0, MIN_AREA) / 2;
    x0 = Math.max(bounds.x0, Math.floor(cx - half));
    z0 = Math.max(bounds.z0, Math.floor(cz - half));
    x1 = Math.min(bounds.x1, Math.ceil(cx + half));
    z1 = Math.min(bounds.z1, Math.ceil(cz + half));
    if (x1 - x0 < 2 || z1 - z0 < 2) return;
    const step = Math.max(1, Math.ceil(Math.max(x1 - x0, z1 - z0) / MAX_SIDE));
    x0 = Math.floor(x0 / step) * step;
    z0 = Math.floor(z0 / step) * step;
    const region: Region = {
      x0,
      z0,
      step,
      nx: Math.floor((x1 - 1 - x0) / step) + 1,
      nz: Math.floor((z1 - 1 - z0) / step) + 1,
    };
    const old = this.region;
    if (old && old.x0 === region.x0 && old.z0 === region.z0 && old.nx === region.nx && old.nz === region.nz && old.step === region.step) {
      return;
    }
    this.region = region;
    if (this.open) {
      void this.loadHeights(region, true);
      void this.loadTrees();
      void this.loadStructures();
    }
  }

  /** Tiles changed by painting, undo or redo: reload what the view shows of them. */
  tilesChanged(tiles: [number, number][]) {
    if (!this.open || !this.region) return;
    const r = this.region;
    const rx1 = r.x0 + r.nx * r.step;
    const rz1 = r.z0 + r.nz * r.step;
    const touches = (ax0: number, az0: number, ax1: number, az1: number) =>
      tiles.some(([tx, tz]) => {
        const bx0 = tx * TILE - 1;
        const bz0 = tz * TILE - 1;
        return bx0 < ax1 && bx0 + TILE + 2 > ax0 && bz0 < az1 && bz0 + TILE + 2 > az0;
      });
    if (touches(r.x0, r.z0, rx1, rz1)) {
      void this.loadHeights(r, false);
      void this.loadTrees();
      void this.loadStructures();
    }
    const b = this.blockArea;
    if (b && touches(b.x0, b.z0, b.x0 + BLOCK_AREA, b.z0 + BLOCK_AREA)) void this.loadBlocks(b);
  }

  refreshAll() {
    if (!this.open) return;
    if (this.region) void this.loadHeights(this.region, true);
    void this.loadTrees();
    void this.loadStructures();
    if (this.blockArea) void this.loadBlocks(this.blockArea);
    else this.updateBlocks();
  }

  /** Structures were placed, moved or taken off. */
  structuresChanged() {
    if (this.open) void this.loadStructures();
  }

  private resize() {
    const w = this.element.clientWidth;
    const h = this.element.clientHeight;
    if (!w || !h) return;
    this.renderer.setSize(w, h, false);
    this.renderer.domElement.style.width = "100%";
    this.renderer.domElement.style.height = "100%";
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.needsRender = true;
  }

  /** Runs `work` once at a time per name; a call while busy runs it again afterwards. */
  private async once(name: string, work: () => Promise<void>) {
    if (this.busy.has(name)) {
      this.again.add(name);
      return;
    }
    this.busy.add(name);
    try {
      do {
        this.again.delete(name);
        await work();
      } while (this.again.has(name));
    } catch (e) {
      console.error("3D view", name, e);
    } finally {
      this.busy.delete(name);
    }
  }

  private loadHeights(region: Region, rebuild: boolean) {
    return this.once("heights", async () => {
      // The region may have moved on while waiting; use the newest one.
      const r = this.region ?? region;
      const [buffer, paint] = await Promise.all([
        api.heights(r.x0, r.z0, r.nx, r.nz, r.step),
        api.paintSamples(r.x0, r.z0, r.nx, r.nz, r.step),
      ]);
      if (r !== this.region) {
        this.again.add("heights");
        return;
      }
      this.applyHeights(r, new Float32Array(buffer), new Uint8Array(paint), rebuild);
    });
  }

  private applyHeights(r: Region, heights: Float32Array, samples: Uint8Array, rebuild: boolean) {
    const n = r.nx * r.nz;
    if (heights.length !== n) return;
    const paint = samples.subarray(0, n);
    // Lake water's y at each point, or 0 where there is none.
    const lake = new Float32Array(n);
    if (samples.length >= 2 * n) {
      for (let k = 0; k < n; k++) {
        const v = samples[n + k];
        if (v > 0 && heights[k] < LAKE_BASE + v) lake[k] = LAKE_BASE + v;
      }
    }
    let geometry = this.terrain.geometry;
    const fresh = rebuild || !geometry.getAttribute("position") || geometry.getAttribute("position").count !== n;
    if (fresh) {
      geometry.dispose();
      geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(new Float32Array(n * 3), 3));
      geometry.setAttribute("color", new THREE.BufferAttribute(new Float32Array(n * 3), 3));
      this.terrain.geometry = geometry;
    }
    const pos = geometry.getAttribute("position") as THREE.BufferAttribute;
    const col = geometry.getAttribute("color") as THREE.BufferAttribute;
    const c = new THREE.Color();
    let min = Infinity;
    let sum = 0;
    let count = 0;
    for (let j = 0; j < r.nz; j++) {
      for (let i = 0; i < r.nx; i++) {
        const k = j * r.nx + i;
        const h = heights[k];
        const valid = !Number.isNaN(h);
        // Mesh tops line up with block tops: a column's top block fills y to y + 1.
        pos.setXYZ(k, r.x0 + i * r.step + 0.5, valid ? h + 1 : 0, r.z0 + j * r.step + 0.5);
        if (valid) {
          min = Math.min(min, h);
          sum += h;
          count++;
          const level = Math.max(this.sea, lake[k]);
          meshColour(h, level, this.snow, c);
          const t = this.palettes?.terrains[paint[k] - 1];
          if (t) {
            const own = new THREE.Color().setRGB(t.colour[0] / 255, t.colour[1] / 255, t.colour[2] / 255, THREE.SRGBColorSpace);
            if (h < level) c.lerp(own, 0.5);
            else c.copy(own);
          }
          col.setXYZ(k, c.r, c.g, c.b);
        }
      }
    }
    pos.needsUpdate = true;
    col.needsUpdate = true;
    if (fresh) {
      // Triangles only where all four corners have ground.
      const index: number[] = [];
      for (let j = 0; j + 1 < r.nz; j++) {
        for (let i = 0; i + 1 < r.nx; i++) {
          const a = j * r.nx + i;
          const b = a + 1;
          const d = a + r.nx;
          const e = d + 1;
          if ([a, b, d, e].some((v) => Number.isNaN(heights[v]))) continue;
          index.push(a, d, b, b, d, e);
        }
      }
      geometry.setIndex(index);
    }
    geometry.computeVertexNormals();
    geometry.computeBoundingSphere();

    // Water across the whole area at the sea's surface.
    const w = r.nx * r.step;
    const d = r.nz * r.step;
    this.water.scale.set(w, 1, d);
    this.water.position.set(r.x0 + w / 2, this.sea + 1, r.z0 + d / 2);
    this.water.visible = Number.isFinite(min) && min < this.sea;
    this.buildLakes(r, heights, lake);

    // The camera turns around the ground, not the sea, so zooming in lands on the land.
    if (count) this.groundY = Math.max(this.sea, sum / count) + 1;
    if (fresh) this.placeCamera(r, !this.framed);
    this.needsRender = true;
  }

  /** Water over the lakes above the sea: a sheet at each lake's level over its points,
   * reaching one point past the shore so it meets the ground rising out of it. */
  private buildLakes(r: Region, heights: Float32Array, lake: Float32Array) {
    const { nx, nz } = r;
    const level = new Float32Array(nx * nz);
    let any = false;
    for (let j = 0; j < nz; j++) {
      for (let i = 0; i < nx; i++) {
        let y = 0;
        for (let dj = -1; dj <= 1; dj++) {
          for (let di = -1; di <= 1; di++) {
            const a = i + di;
            const b = j + dj;
            if (a >= 0 && b >= 0 && a < nx && b < nz) y = Math.max(y, lake[b * nx + a]);
          }
        }
        level[j * nx + i] = y;
        if (y > 0) any = true;
      }
    }
    this.lakes.geometry.dispose();
    const geometry = new THREE.BufferGeometry();
    this.lakes.geometry = geometry;
    this.lakes.visible = any;
    if (!any) return;
    const positions = new Float32Array(nx * nz * 3);
    for (let j = 0; j < nz; j++) {
      for (let i = 0; i < nx; i++) {
        const k = j * nx + i;
        positions.set([r.x0 + i * r.step + 0.5, level[k] + 1, r.z0 + j * r.step + 0.5], k * 3);
      }
    }
    const index: number[] = [];
    for (let j = 0; j + 1 < nz; j++) {
      for (let i = 0; i + 1 < nx; i++) {
        const a = j * nx + i;
        const corners = [a, a + 1, a + nx, a + nx + 1];
        // Only cells next to lake water, with ground at every corner.
        if (!corners.some((v) => lake[v] > 0)) continue;
        if (corners.some((v) => level[v] === 0 || Number.isNaN(heights[v]))) continue;
        index.push(a, a + nx, a + 1, a + 1, a + nx, a + nx + 1);
      }
    }
    geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
    geometry.setIndex(index);
    geometry.computeVertexNormals();
    geometry.computeBoundingSphere();
  }

  /** Moves the camera with the area; frames it the first time. */
  private placeCamera(r: Region, frame: boolean) {
    const cx = r.x0 + (r.nx * r.step) / 2;
    const cz = r.z0 + (r.nz * r.step) / 2;
    const size = Math.max(r.nx, r.nz) * r.step;
    const before = this.size;
    this.size = size;
    if (frame) {
      this.framed = true;
      // Far enough back that the whole area fits across the view, looking down at about 40°.
      const vfov = THREE.MathUtils.degToRad(this.camera.fov);
      const hfov = 2 * Math.atan(Math.tan(vfov / 2) * this.camera.aspect);
      const distance = (size * 0.42) / Math.tan(Math.min(vfov, hfov) / 2);
      this.controls.target.set(cx, this.groundY, cz);
      this.camera.position.set(cx, this.groundY + distance * 0.64, cz + distance * 0.77);
    } else {
      // Keep the angle; move in or out as the area grows or shrinks.
      const offset = this.camera.position.clone().sub(this.controls.target);
      if (before > 0) offset.multiplyScalar(size / before);
      this.controls.target.set(cx, this.groundY, cz);
      this.camera.position.copy(this.controls.target).add(offset);
    }
    this.controls.update();
    this.updateBlocks();
    this.needsRender = true;
  }

  // ---- Blocks ----

  private updateBlocks() {
    if (!this.open) return;
    if (!this.wantBlocks || !this.region) {
      this.blockArea = null;
      this.clearBlocks();
      return;
    }
    const t = this.controls.target;
    const half = BLOCK_AREA / 2;
    const area = { x0: Math.round((t.x - half) / 16) * 16, z0: Math.round((t.z - half) / 16) * 16 };
    if (this.blockArea && this.blockArea.x0 === area.x0 && this.blockArea.z0 === area.z0) return;
    this.blockArea = area;
    void this.loadBlocks(area);
  }

  private clearBlocks() {
    for (const child of [...this.blocks.children]) {
      const mesh = child as THREE.InstancedMesh;
      mesh.geometry.dispose();
      (mesh.material as THREE.Material).dispose();
      this.blocks.remove(mesh);
    }
    this.hole.value.set(0, 0, 0, 0);
    this.needsRender = true;
  }

  private loadBlocks(area: { x0: number; z0: number }) {
    return this.once("blocks", async () => {
      const a = this.blockArea ?? area;
      const [surface, caves] = await Promise.all([
        api.surface(a.x0, a.z0, BLOCK_AREA, BLOCK_AREA),
        api.caveRuns(a.x0, a.z0, BLOCK_AREA, BLOCK_AREA),
      ]);
      if (a !== this.blockArea) {
        if (this.blockArea) this.again.add("blocks");
        return;
      }
      this.buildBlocks(a, new DataView(surface), new DataView(caves));
    });
  }

  private buildBlocks(a: { x0: number; z0: number }, bytes: DataView, caveBytes: DataView) {
    const n = BLOCK_AREA;
    if (bytes.byteLength !== n * n * 4) return;
    const top = (i: number, j: number): number | null => {
      if (i < 0 || j < 0 || i >= n || j >= n) return null;
      const y = bytes.getInt16((j * n + i) * 4, true);
      return y === -32768 ? null : y;
    };
    const kind = (i: number, j: number) => bytes.getUint8((j * n + i) * 4 + 2);

    // Hollow runs carved by caves, by column: [lowest y, highest y, fill (0 air, 1 water,
    // 2 lava)], lowest first.
    const runs = new Map<number, [number, number, number][]>();
    for (let o = 0; o + 10 <= caveBytes.byteLength; o += 10) {
      const index = caveBytes.getUint32(o, true);
      const run: [number, number, number] = [
        caveBytes.getInt16(o + 4, true),
        caveBytes.getInt16(o + 6, true),
        caveBytes.getUint8(o + 8),
      ];
      const list = runs.get(index);
      if (list) list.push(run);
      else runs.set(index, [run]);
    }
    // The lowest open (air) block of a column that the blocks around it may be seen from:
    // just above its top, or the bottom of its lowest cave.
    const open = (i: number, j: number): number | null => {
      const y = top(i, j);
      if (y === null) return null;
      let low = y + 1;
      for (const [lo, , fill] of runs.get(j * n + i) ?? []) if (fill === 0) low = Math.min(low, lo);
      return low;
    };

    // Each column is solid from under its lowest open neighbour (or cave) up to its top,
    // less its caves. Every solid stretch is one stretched block.
    type Box = [number, number, number, number, number]; // x, z, bottom, top (both in), colour
    const caps: Box[] = [];
    const walls: Box[] = [];
    const fluids: Box[] = [];
    const c = new THREE.Color();
    const STONE = new THREE.Color().setHex(0x7d7d7d, THREE.SRGBColorSpace);
    for (let j = 0; j < n; j++) {
      for (let i = 0; i < n; i++) {
        const y = top(i, j);
        if (y === null) continue;
        const k = kind(i, j);
        const x = a.x0 + i;
        const z = a.z0 + j;
        const mine = runs.get(j * n + i) ?? [];
        const around = [open(i + 1, j), open(i - 1, j), open(i, j + 1), open(i, j - 1)];
        // At the edge of the area, show some depth instead of a hole.
        let lowest = around.some((v) => v === null) ? y - 6 : Math.min(...(around as number[]));
        for (const [lo, , fill] of mine) if (fill === 0) lowest = Math.min(lowest, lo - 1);
        const bottom = Math.max(Math.min(lowest, y), y - 64);
        // A little light and dark from block to block, so single blocks stand out.
        const jitter = 0.94 + (((x * 73856093) ^ (z * 19349663)) & 15) / 125;
        // Walk down from the top, cutting out the caves.
        let from = y;
        const cut = [...mine].sort((p, q) => q[1] - p[1]);
        const solid = (hi: number, lo: number) => {
          if (hi < lo || hi < bottom) return;
          lo = Math.max(lo, bottom);
          const isTop = hi === y;
          if (isTop) {
            caps.push([x, z, y, y, this.groundColour(k, true, c).multiplyScalar(jitter).getHex()]);
            if (y - 1 >= lo)
              walls.push([x, z, lo, y - 1, this.groundColour(k, false, c).multiplyScalar(jitter).getHex()]);
          } else {
            walls.push([x, z, lo, hi, c.copy(STONE).multiplyScalar(jitter).getHex()]);
          }
        };
        for (const [lo, hi, fill] of cut) {
          solid(from, hi + 1);
          if (fill !== 0 && hi >= bottom) {
            fluids.push([x, z, Math.max(lo, bottom), hi, fill === 1 ? 0x3f76e4 : 0xd96a1c]);
          }
          from = Math.min(from, lo - 1);
        }
        solid(from, bottom);
      }
    }
    const meshOf = (boxes: Box[], material: THREE.Material) => {
      const mesh = new THREE.InstancedMesh(new THREE.BoxGeometry(1, 1, 1), material, Math.max(1, boxes.length));
      const m = new THREE.Matrix4();
      boxes.forEach(([x, z, lo, hi, colour], idx) => {
        const height = hi - lo + 1;
        m.makeScale(1, height, 1).setPosition(x + 0.5, lo + height / 2, z + 0.5);
        mesh.setMatrixAt(idx, m);
        mesh.setColorAt(idx, c.setHex(colour, THREE.SRGBColorSpace));
      });
      mesh.count = boxes.length;
      mesh.instanceMatrix.needsUpdate = true;
      if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
      mesh.computeBoundingSphere();
      return mesh;
    };
    const tops = meshOf(caps, new THREE.MeshLambertMaterial());
    const sides = meshOf(walls, new THREE.MeshLambertMaterial());
    const liquid = meshOf(fluids, new THREE.MeshLambertMaterial({ transparent: true, opacity: 0.85 }));
    this.clearBlocks();
    this.blocks.add(tops, sides, liquid);
    this.hole.value.set(a.x0, a.z0, a.x0 + n, a.z0 + n);
    this.needsRender = true;
  }

  /** A block's colour from its ground code: the top, or the soil seen from the side. */
  private groundColour(code: number, top: boolean, out: THREE.Color): THREE.Color {
    const p = this.palettes;
    if (p && code >= p.painted_code) {
      const i = code - p.painted_code;
      const t = p.terrains[i];
      // Grass, podzol, mycelium, moss and snow sit on dirt, as the export builds them. An
      // add-on block (after the built-in types) only takes the top, so show soil under it.
      const builtIn = p.terrains.length - p.addon_terrains;
      if (!top && ([0, 3, 4, 5, 18].includes(i) || i >= builtIn)) return out.setHex(GROUND_SIDE[4], THREE.SRGBColorSpace);
      if (t) return out.setRGB(t.colour[0] / 255, t.colour[1] / 255, t.colour[2] / 255, THREE.SRGBColorSpace);
    }
    return out.setHex((top ? GROUND_TOP : GROUND_SIDE)[code] ?? 0xff00ff, THREE.SRGBColorSpace);
  }

  private clearTrees() {
    for (const child of [...this.trees.children]) {
      const mesh = child as THREE.InstancedMesh;
      mesh.geometry.dispose();
      (mesh.material as THREE.Material).dispose();
      this.trees.remove(mesh);
    }
    this.needsRender = true;
  }

  /** Trees an export grows, as simple trunks and crowns, when the area is small enough. */
  private loadTrees() {
    return this.once("trees", async () => {
      const r = this.region;
      if (!r || !this.palettes) return;
      const w = r.nx * r.step;
      const d = r.nz * r.step;
      if (w > TREE_AREA || d > TREE_AREA) {
        this.clearTrees();
        return;
      }
      const bytes = new DataView(await api.trees(r.x0, r.z0, w, d));
      if (r !== this.region) {
        this.again.add("trees");
        return;
      }
      this.buildTrees(bytes);
    });
  }

  private buildTrees(bytes: DataView) {
    const n = Math.floor(bytes.byteLength / 12);
    const features = this.palettes?.features ?? [];
    const trunks = new THREE.InstancedMesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshLambertMaterial(), Math.max(n, 1));
    const crowns = new THREE.InstancedMesh(new THREE.IcosahedronGeometry(1, 1), new THREE.MeshLambertMaterial({ flatShading: true }), Math.max(n, 1));
    const cones = new THREE.InstancedMesh(new THREE.ConeGeometry(1, 1, 7), new THREE.MeshLambertMaterial({ flatShading: true }), Math.max(n, 1));
    const m = new THREE.Matrix4();
    const c = new THREE.Color();
    let nt = 0;
    let nc = 0;
    let nk = 0;
    for (let i = 0; i < n; i++) {
      const o = i * 12;
      const x = bytes.getInt32(o, true);
      const z = bytes.getInt32(o + 4, true);
      const y = bytes.getInt16(o + 8, true) + 1;
      const kind = bytes.getUint8(o + 10);
      const shape = TREE[kind];
      if (!shape) continue;
      const [height, radius, wood] = shape;
      const wide = kind === 5 ? 2 : 1;
      const cx = x + wide / 2;
      const cz = z + wide / 2;
      m.makeScale(wide, height, wide).setPosition(cx, y + height / 2, cz);
      trunks.setMatrixAt(nt, m);
      trunks.setColorAt(nt++, c.setHex(wood, THREE.SRGBColorSpace));
      const leaf = features[kind]?.colour ?? [40, 100, 30];
      c.setRGB(leaf[0] / 255, leaf[1] / 255, leaf[2] / 255, THREE.SRGBColorSpace);
      if (kind === SPRUCE) {
        m.makeScale(radius, height, radius).setPosition(cx, y + 1 + height / 2, cz);
        cones.setMatrixAt(nk, m);
        cones.setColorAt(nk++, c);
      } else {
        const flat = kind === 4 ? 0.45 : 0.8;
        m.makeScale(radius, radius * flat, radius).setPosition(cx, y + height, cz);
        crowns.setMatrixAt(nc, m);
        crowns.setColorAt(nc++, c);
      }
    }
    trunks.count = nt;
    crowns.count = nc;
    cones.count = nk;
    this.clearTrees();
    for (const mesh of [trunks, crowns, cones]) {
      mesh.instanceMatrix.needsUpdate = true;
      if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
      mesh.computeBoundingSphere();
      this.trees.add(mesh);
    }
    this.needsRender = true;
  }

  private clearStructures() {
    for (const child of [...this.structures.children]) {
      const mesh = child as THREE.InstancedMesh;
      mesh.geometry.dispose();
      (mesh.material as THREE.Material).dispose();
      this.structures.remove(mesh);
    }
    this.needsRender = true;
  }

  /** The blocks of placed structures, as coloured cubes, when the area is small enough. */
  private loadStructures() {
    return this.once("structures", async () => {
      const r = this.region;
      if (!r) return;
      const w = r.nx * r.step;
      const d = r.nz * r.step;
      if (w > TREE_AREA || d > TREE_AREA) {
        this.clearStructures();
        return;
      }
      const bytes = new DataView(await api.structureBlocks(r.x0, r.z0, w, d));
      if (r !== this.region) {
        this.again.add("structures");
        return;
      }
      this.buildStructures(bytes);
    });
  }

  private buildStructures(bytes: DataView) {
    const n = Math.floor(bytes.byteLength / 16);
    let clear = 0;
    for (let i = 0; i < n; i++) if (bytes.getUint8(i * 16 + 15) < 255) clear++;
    const solid = new THREE.InstancedMesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshLambertMaterial(), Math.max(n - clear, 1));
    const glass = new THREE.InstancedMesh(
      new THREE.BoxGeometry(1, 1, 1),
      new THREE.MeshLambertMaterial({ transparent: true, opacity: 0.45, depthWrite: false }),
      Math.max(clear, 1),
    );
    const m = new THREE.Matrix4();
    const c = new THREE.Color();
    let ns = 0;
    let ng = 0;
    for (let i = 0; i < n; i++) {
      const o = i * 16;
      m.makeTranslation(bytes.getInt32(o, true) + 0.5, bytes.getInt32(o + 4, true) + 0.5, bytes.getInt32(o + 8, true) + 0.5);
      c.setRGB(bytes.getUint8(o + 12) / 255, bytes.getUint8(o + 13) / 255, bytes.getUint8(o + 14) / 255, THREE.SRGBColorSpace);
      if (bytes.getUint8(o + 15) < 255) {
        glass.setMatrixAt(ng, m);
        glass.setColorAt(ng++, c);
      } else {
        solid.setMatrixAt(ns, m);
        solid.setColorAt(ns++, c);
      }
    }
    solid.count = ns;
    glass.count = ng;
    this.clearStructures();
    for (const mesh of [solid, glass]) {
      mesh.instanceMatrix.needsUpdate = true;
      if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
      mesh.computeBoundingSphere();
      this.structures.add(mesh);
    }
    this.needsRender = true;
  }
}
