/**
 * The assembly as a three.js scene graph built from the rw-geom GLB (node
 * name = component id, body frame). Owns per-part state: explode offset (the
 * recursive layout in explode.ts, from the assembled bounds and the tree
 * parents), visibility, x-ray, section clipping, and the BVH used for picking. No renderer here, so it runs (and
 * is tested) without a GPU.
 */
import type { CutReport } from "./cuts.ts";
import { acceleratedRaycast, computeBoundsTree, disposeBoundsTree } from "three-mesh-bvh";
import * as THREE from "three/webgpu";
import { DEFAULT_SPACING, explodeOffsets, planExplode, type ExplodeItem, type ExplodePlan, type ExplodeSpacing } from "./explode.ts";
import { BODY_TO_YUP_RX } from "./probe.ts";
import { GHOST_OPACITY, lookFor, type PbrLook } from "./materials.ts";
import { RW_LOOKS, RW_STAND_IN } from "./placed-parts.ts";
import { applyLook, ensureTangents, lampColor, needsTangents, physicalMaterial } from "./presets.ts";
import { DIM_COLOR, DIM_OPACITY, MARK_COLORS, type MarkMap, type MarkStatus } from "./marks.ts";
import type { schema } from "@rw/contracts";
import { StencilCaps } from "../render/section.ts";

type Appearance = schema.Appearance;

/** Component kinds inside the airframe (mirrors rw-geom `frames::is_internal`). */
const AXIAL = new Set(["nose_cone", "body_tube", "transition"]);
const SURFACE = new Set(["trapezoidal_fin_set", "elliptical_fin_set", "freeform_fin_set", "tube_fin_set", "launch_lug", "rail_button"]);

export function isInternalKind(kind: string): boolean {
  return !AXIAL.has(kind) && !SURFACE.has(kind);
}

export interface PartMeta {
  name?: string;
  appearance?: Appearance | null;
  /** Tree parent (the host the part mounts in); drives the recursive explode. */
  parent?: string | null;
}

export interface Part {
  id: string;
  kind: string;
  internal: boolean;
  /** Top-level GLB node (body frame, child of the Y-up root). */
  node: THREE.Object3D;
  meshes: THREE.Mesh[];
  /** rw-geom `rw_explode`: its flat displacement at explode = 1 (body frame, metres). The viewport uses `AssemblyModel.plan`. */
  explode: THREE.Vector3;
  /** Its look; of a custom part with several, the one that covers most of it. */
  look: PbrLook;
  materials: THREE.MeshPhysicalNodeMaterial[];
  /** The look of each of `materials`. */
  looks: PbrLook[];
  /**
   * Visual-only detail group (M3.0, `detail/registry.ts`), parented under
   * `node`. While it shows, the base materials are hidden (the base meshes
   * stay the pick proxy); x-ray ghosting and compare marks show the base
   * instead, so those looks stay one material per part.
   */
  detail?: THREE.Object3D | null;
  /** Whether the detail replaces the base meshes (default true). */
  detailReplacesBase?: boolean;
}

export interface PartStateInput {
  explode: number;
  hidden: readonly string[];
  showInternals: boolean;
  section: boolean;
  /**
   * Where the section plane is, as a share of how far the visible parts reach
   * from the rocket's centre line: 0 (default) on it, 1 at the edge toward the
   * viewer, -1 at the far edge.
   */
  sectionAt?: number;
  /** Parts the section leaves whole, so that what is being placed is seen in what it goes in (an assembly drawing does not cut such parts either). */
  uncut?: readonly string[];
}

/** The furthest the plane goes either way: at the very edge it would cut nothing, or leave nothing. */
export const SECTION_AT_MAX = 0.98;

/**
 * Kinds whose rw-geom mesh is a solid stand-in for soft or detailed contents
 * drawn in its place (packed chute, streamer, a mass such as the flight
 * computer). Hatching the stand-in would hide the contents, so the live
 * section leaves them uncapped and their visual detail reads in the cut. A
 * shock cord is drawn as its block, which without a cut face is an empty shell.
 */
export const CAP_PROXY_KINDS = new Set(["parachute", "streamer", "mass_component"]);

/** The section plane as every model starts with it: keeps world z <= 0 (cuts away the half toward the Iso/Side camera). */
export const SECTION_PLANE = new THREE.Plane(new THREE.Vector3(0, 0, -1), 0);

/** The green of what the pointer is on, as on the Parts page (`topoMarks.ts`). */
const FACE_MARK = { color: 0x7fe0d6, opacity: 0.55 };

const depthOf = (b: THREE.Box3): number => (b.isEmpty() ? 0 : Math.max(Math.abs(b.min.z), Math.abs(b.max.z)));

export class AssemblyModel {
  /** This model's section plane; `apply` moves it (`sectionAt`). */
  readonly sectionPlane = SECTION_PLANE.clone();
  /** Clipping group around the Y-up root (section toggle). */
  readonly root: THREE.ClippingGroup;
  /** Body-frame group rotated once to Y-up. */
  readonly body: THREE.Group;
  /**
   * Decorative groups under `body` that are not parts (page 05's aeroshell
   * panels): no pick, label, or outline, but the camera fit frames them and
   * leader labels avoid them (`ViewportEngine.partFootprints`).
   */
  readonly decor: THREE.Object3D[] = [];
  /**
   * Scene-level companions of `root` that must stay outside the clipping
   * group: the live section cap quad (M3.3). Add it to the scene beside `root`.
   */
  readonly overlay: THREE.Group;
  /** Live section caps (M3.3): stencil writers on every base mesh plus the cap quad in `overlay`. */
  readonly caps: StencilCaps;
  readonly parts = new Map<string, Part>();
  /** `asset.extras.model_hash` of the GLB, if any. */
  readonly modelHash: string | null;
  /** Recursive exploded-view layout (explode.ts), from the assembled bounds and the tree parents. */
  readonly plan: ExplodePlan;
  private explodeFactor = 0;
  private sectionOn = false;
  /** Where the parts the section leaves whole hang while it is on: as `body`, outside the clipping group. */
  readonly whole: THREE.Group;
  private uncut = "";
  /** Compare marks (M2.7); null when not comparing. */
  private markState: MarkMap | null = null;
  /** Share of the light its parts give off that is drawn (`setEmission`). */
  private emission = 1;
  private lamps = false;
  /** Where each part's bounds were last found, and what they were. */
  private readonly boxes = new Map<string, { detail: Part["detail"]; at: THREE.Matrix4; box: THREE.Box3 }>();
  private readonly disposers: (() => void)[] = [];
  /** Takes the marked face off (`markFace`). */
  private faceMark: (() => void) | null = null;
  /** What `applyDetail` built (M3.0), for the probe. */
  detailReport: readonly { id: string; builder: string; meshes: number; triangles: number }[] = [];
  /** What `applyCuts` subtracted before this model was built (R2.4), for the DOM and probes. */
  cutReport: CutReport | null = null;

  constructor(glbScene: THREE.Object3D, meta: Record<string, PartMeta> = {}, modelHash: string | null = null, spacing: ExplodeSpacing = DEFAULT_SPACING) {
    this.modelHash = modelHash;
    this.root = new THREE.ClippingGroup();
    this.root.name = "rw-assembly";
    this.root.clippingPlanes = [this.sectionPlane];
    this.root.enabled = false;
    this.body = new THREE.Group();
    this.body.name = "rw-body";
    this.body.rotation.x = BODY_TO_YUP_RX;
    this.root.add(this.body);

    for (const node of [...glbScene.children]) {
      // A cutter (`cut = true`) is never a drawn part: `applyCuts` subtracts it from its parent.
      if (node.userData["rw_cut"] === true) continue;
      const ex = node.userData["rw_explode"] as unknown;
      const kind = typeof node.userData["rw_type"] === "string" ? (node.userData["rw_type"] as string) : "body_tube";
      const id = node.name;
      const explode = Array.isArray(ex) && ex.length === 3 ? new THREE.Vector3(Number(ex[0]), Number(ex[1]), Number(ex[2])) : new THREE.Vector3();
      const look = lookFor(meta[id]?.appearance, kind);
      const external = node.userData["rw_external"] === true;
      const part: Part = { id, kind, internal: isInternalKind(kind) && !external, node, meshes: [], explode, look, materials: [], looks: [] };
      // The GLB writer bakes `explode · rw_explode` into the translation; start from zero.
      node.position.set(0, 0, 0);
      node.traverse((o) => {
        if (!(o instanceof THREE.Mesh)) return;
        // A custom part's faces can have looks of their own: a material a group (`placed-parts.ts`).
        const own = o.userData[RW_LOOKS] as PbrLook[] | undefined;
        const looks = own ?? [look];
        if (own !== undefined && part.meshes.length === 0) part.look = own[0] ?? look;
        const mats = looks.map((l) => physicalMaterial(l));
        o.material = mats.length === 1 ? mats[0]! : mats;
        if (needsTangents(mats)) ensureTangents(o.geometry as THREE.BufferGeometry);
        o.castShadow = o.userData[RW_STAND_IN] !== true;
        o.receiveShadow = true;
        o.userData["rwPart"] = id;
        const geom = o.geometry as THREE.BufferGeometry & { computeBoundsTree?: typeof computeBoundsTree; boundsTree?: unknown };
        // Fin instances share one geometry; build its BVH once.
        if (geom.boundsTree === undefined) {
          geom.computeBoundsTree = computeBoundsTree;
          geom.computeBoundsTree();
        }
        o.raycast = acceleratedRaycast;
        part.meshes.push(o);
        part.materials.push(...mats);
        part.looks.push(...looks);
      });
      this.body.add(node);
      this.parts.set(id, part);
    }
    this.overlay = new THREE.Group();
    this.overlay.name = "rw-assembly-overlay";
    this.whole = new THREE.Group();
    this.whole.name = "rw-body-whole";
    this.whole.rotation.x = BODY_TO_YUP_RX;
    this.overlay.add(this.whole);
    // Proxy volumes (stowed chute, streamer, avionics mass) get no cap: their detail shows through the cut.
    // Nor does the box a custom part has while its shape is not at hand: it is no solid.
    this.caps = new StencilCaps(
      [...this.parts.values()].filter((p) => !CAP_PROXY_KINDS.has(p.kind)).flatMap((p) => p.meshes.filter((m) => m.userData[RW_STAND_IN] !== true)),
      this.sectionPlane,
    );
    this.overlay.add(...this.caps.caps);
    this.root.updateMatrixWorld(true);
    // Assembled bounds; world (x, y, z) = body (x, z, -y).
    const items: ExplodeItem[] = [];
    const box = new THREE.Box3();
    const c = new THREE.Vector3();
    for (const p of this.parts.values()) {
      box.setFromObject(p.node, true);
      if (box.isEmpty()) box.set(new THREE.Vector3(), new THREE.Vector3());
      box.getCenter(c);
      items.push({
        id: p.id,
        kind: p.kind,
        parent: meta[p.id]?.parent ?? null,
        lo: box.min.x,
        hi: box.max.x,
        centreYZ: [-c.z, c.y],
        diameter: Math.max(box.max.y - box.min.y, box.max.z - box.min.z),
        clear: p.look.clear,
        ...(p.node.userData["rw_external"] === true ? { external: true } : {}),
      });
    }
    this.plan = planExplode(items, spacing);
  }

  get explode(): number {
    return this.explodeFactor;
  }

  get section(): boolean {
    return this.sectionOn;
  }

  /** The compare marks in force (null: the normal look). */
  get marks(): MarkMap | null {
    return this.markState;
  }

  /** The mark of one part, or null (unmarked or not comparing). */
  markOf(id: string): MarkStatus | null {
    return this.markState?.[id] ?? null;
  }

  /**
   * Compare marks (M2.7): marked parts take their mark colour (removed red,
   * changed amber, added green), every other part a dim translucent grey.
   * Null restores each part's look. Opacity is applied by `apply`.
   */
  setMarks(marks: MarkMap | null): boolean {
    const same = (a: MarkMap | null, b: MarkMap | null) => {
      if (a === b) return true;
      if (a === null || b === null) return false;
      const ka = Object.keys(a);
      return ka.length === Object.keys(b).length && ka.every((k) => a[k] === b[k]);
    };
    if (same(marks, this.markState)) return false;
    this.markState = marks === null ? null : { ...marks };
    for (const p of this.parts.values()) {
      const m = this.markOf(p.id);
      const color = m !== null ? MARK_COLORS[m] : DIM_COLOR;
      for (const [i, mat] of p.materials.entries()) {
        if (marks === null) applyLook(mat, p.looks[i]!);
        else {
          mat.color.set(color);
          mat.metalness = 0;
          mat.roughness = 0.6;
          mat.clearcoat = 0;
          mat.anisotropy = 0;
          mat.sheen = 0;
          // Marked and dimmed parts blend (apply sets the opacity); a transmissive mark would hide its colour.
          mat.transmission = 0;
          mat.depthWrite = true;
          mat.needsUpdate = true;
          mat.emissive.set(m !== null ? color : "#000000");
          mat.emissiveIntensity = m !== null ? 0.25 : 0;
        }
      }
    }
    this.emit();
    return true;
  }

  /** Draws the light the parts give off at `share` of what their looks say; 1 is the look itself. */
  setEmission(share: number): void {
    this.emission = share;
    this.emit();
  }

  /**
   * Shows what gives off light by its colour (`lampColor`) and not as light: in
   * the studio's light a lit white face is as white as the strip it is on.
   */
  showLamps(on: boolean): void {
    if (this.lamps === on) return;
    this.lamps = on;
    this.emit();
  }

  private emit(): void {
    // A mark's colour is its own light.
    if (this.markState !== null) return;
    for (const p of this.parts.values())
      for (const [i, m] of p.materials.entries()) {
        const { emission, emissionStrength = 1, color } = p.looks[i]!;
        if (emission === undefined) continue;
        const lamp = this.lamps && emissionStrength > 0;
        m.color.set(lamp ? "#000000" : color);
        m.emissive.set(lamp ? lampColor(emission) : emission);
        m.emissiveIntensity = lamp ? 1 : emissionStrength * this.emission;
      }
  }

  /** Applies explode, visibility, x-ray, and section. Returns true when anything changed. */
  apply(s: PartStateInput): boolean {
    let changed = false;
    const f = Number.isFinite(s.explode) ? Math.min(1, Math.max(0, s.explode)) : 0;
    if (f !== this.explodeFactor) changed = true;
    this.explodeFactor = f;
    const hidden = new Set(s.hidden);
    const offsets = explodeOffsets(this.plan, f);
    for (const p of this.parts.values()) {
      const o = offsets.get(p.id);
      // Explicit zero when assembled (no -0 from negative directions).
      const pos = f === 0 || !o ? new THREE.Vector3() : new THREE.Vector3(o[0], o[1], o[2]);
      if (!pos.equals(p.node.position)) {
        p.node.position.copy(pos);
        changed = true;
      }
      const visible = !hidden.has(p.id);
      if (p.node.visible !== visible) {
        p.node.visible = visible;
        changed = true;
      }
      const ghost = s.showInternals && !p.internal && !p.look.clear;
      const marks = this.markState;
      const opacity = marks !== null ? (marks[p.id] !== undefined ? 1 : DIM_OPACITY) : ghost ? GHOST_OPACITY : null;
      // Detail shows only in the normal look; ghosting and marks recolour the base (one material per part).
      const detailOn = p.detail != null && !ghost && marks === null;
      if (p.detail != null && p.detail.visible !== detailOn) {
        p.detail.visible = detailOn;
        changed = true;
      }
      for (const [i, m] of p.materials.entries()) {
        const own = opacity ?? p.looks[i]!.opacity;
        const baseVisible = !detailOn || p.detailReplacesBase === false;
        if (m.visible !== baseVisible) {
          m.visible = baseVisible;
          changed = true;
        }
        if (m.opacity !== own) {
          m.opacity = own;
          m.transparent = own < 1;
          // Clear (transmissive) layers keep their RL1 depth rule at full opacity.
          m.depthWrite = own < 1 ? false : m.userData["rwClear"] === true && m.transmission > 0 ? m.userData["rwDepthWrite"] === true : true;
          m.needsUpdate = true;
          changed = true;
        }
      }
    }
    if (this.sectionOn !== s.section) {
      this.sectionOn = s.section;
      this.root.enabled = s.section;
      this.caps.setEnabled(s.section);
      changed = true;
    }
    const uncut = s.section ? (s.uncut ?? []).filter((id) => this.parts.has(id)).sort() : [];
    if (this.uncut !== uncut.join()) {
      this.uncut = uncut.join();
      const nodes = new Set(uncut.map((id) => this.parts.get(id)!.node));
      for (const { node } of this.parts.values()) {
        const home = nodes.has(node) ? this.whole : this.body;
        if (node.parent !== home) home.add(node);
      }
      this.caps.setUncut(nodes);
      changed = true;
    }
    this.root.updateMatrixWorld(true);
    this.overlay.updateMatrixWorld(true);
    if (this.sectionOn) {
      const b = this.bounds();
      const at = Math.min(SECTION_AT_MAX, Math.max(-SECTION_AT_MAX, s.sectionAt ?? 0)) * depthOf(b);
      if (this.sectionPlane.constant !== at) {
        this.sectionPlane.constant = at;
        changed = true;
      }
      this.caps.fit(b);
    }
    return changed;
  }

  /** How far the visible parts reach from the centre line toward and away from the viewer (m): what `sectionAt` is a share of. */
  sectionDepth(): number {
    return depthOf(this.bounds());
  }

  /** Whether the section passes a part by (`PartStateInput.uncut`). */
  isUncut(id: string): boolean {
    return this.parts.get(id)?.node.parent === this.whole;
  }

  /** Lays a colour over a piece of part `id`, given as triangles in the body frame (m); null takes it off. Cut where the part is. */
  markFace(id: string, corners: Float32Array | null): void {
    this.faceMark?.();
    this.faceMark = null;
    const part = this.parts.get(id);
    if (corners === null || part === undefined) return;
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(corners, 3));
    const material = new THREE.MeshBasicMaterial({ ...FACE_MARK, transparent: true, depthWrite: false, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -2 });
    const mesh = new THREE.Mesh(geometry, material);
    mesh.position.copy(part.node.position);
    const cut = new THREE.ClippingGroup();
    cut.clippingPlanes = [this.sectionPlane];
    cut.enabled = this.sectionOn;
    cut.rotation.x = BODY_TO_YUP_RX;
    cut.add(mesh);
    this.overlay.add(cut);
    this.faceMark = () => {
      this.overlay.remove(cut);
      geometry.dispose();
      material.dispose();
    };
  }

  isVisible(id: string): boolean {
    return this.parts.get(id)?.node.visible ?? false;
  }

  /** World-space bounds of the visible parts (current explode). */
  bounds(target = new THREE.Box3()): THREE.Box3 {
    target.makeEmpty();
    const b = new THREE.Box3();
    for (const p of this.parts.values()) {
      if (!p.node.visible) continue;
      target.union(this.partBounds(p.id, b)!);
    }
    return target;
  }

  /** World-space bounds of one part. */
  partBounds(id: string, target = new THREE.Box3()): THREE.Box3 | null {
    const p = this.parts.get(id);
    if (!p) return null;
    p.node.updateWorldMatrix(true, false);
    const known = this.boxes.get(id);
    if (known?.detail === p.detail && known?.at.equals(p.node.matrixWorld)) return target.copy(known.box);
    // Every corner of every triangle: asked for with each frame of an orbit, which moves no part.
    target.setFromObject(p.node, true);
    this.boxes.set(id, { detail: p.detail, at: p.node.matrixWorld.clone(), box: target.clone() });
    return target;
  }

  /** Visible base meshes (pick candidates; BVH). Visual-only detail never picks: its base mesh is the proxy. */
  pickables(): THREE.Mesh[] {
    const out: THREE.Mesh[] = [];
    for (const p of this.parts.values()) if (p.node.visible) for (const m of p.meshes) if (m.userData["rwProvenance"] !== "visual") out.push(m);
    return out;
  }

  /** Runs `fn` when the model is disposed (detail teardown). */
  onDispose(fn: () => void): void {
    this.disposers.push(fn);
  }

  /** The component id owning `object`, walking up to the part node. */
  partOf(object: THREE.Object3D | null): string | null {
    for (let o = object; o; o = o.parent) {
      const id = o.userData["rwPart"];
      if (typeof id === "string") return id;
      if (this.parts.get(o.name)?.node === o) return o.name;
    }
    return null;
  }

  dispose(): void {
    for (const fn of this.disposers.splice(0)) fn();
    this.faceMark?.();
    this.caps.dispose();
    const seen = new Set<THREE.BufferGeometry>();
    for (const p of this.parts.values()) {
      for (const m of p.meshes) {
        const g = m.geometry as THREE.BufferGeometry & { disposeBoundsTree?: typeof disposeBoundsTree };
        if (seen.has(g)) continue;
        seen.add(g);
        g.disposeBoundsTree = disposeBoundsTree;
        g.disposeBoundsTree();
        g.dispose();
      }
      for (const m of p.materials) m.dispose();
    }
  }
}

/** The nearest visible surface under a normalised device coordinate, skipping the clipped-away side while the section is on, and the parts in `skip`. */
export function hitPart(model: AssemblyModel, camera: THREE.Camera, ndc: { x: number; y: number }, raycaster = new THREE.Raycaster(), skip?: ReadonlySet<string>): { id: string; hit: THREE.Intersection } | null {
  raycaster.setFromCamera(new THREE.Vector2(ndc.x, ndc.y), camera);
  for (const hit of raycaster.intersectObjects(model.pickables(), false)) {
    const id = model.partOf(hit.object);
    if (model.section && model.sectionPlane.distanceToPoint(hit.point) < 0 && (id === null || !model.isUncut(id))) continue;
    if (id !== null && skip?.has(id) !== true) return { id, hit };
  }
  return null;
}

/** The part `hitPart` finds. */
export function pickPart(model: AssemblyModel, camera: THREE.Camera, ndc: { x: number; y: number }, raycaster = new THREE.Raycaster()): string | null {
  return hitPart(model, camera, ndc, raycaster)?.id ?? null;
}
