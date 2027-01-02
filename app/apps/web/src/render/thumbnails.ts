/**
 * Part thumbnails (M3.6, U14): small studio renders of each part, with its
 * visual detail, for the component tree, the inspector header card, mention
 * chips, and the motor list. Cached by `(model_hash, id)` in
 * `.rw/cache/thumbs/` (server `ThumbCache`); the window renders only what
 * the cache lacks (`bake`).
 *
 * Each subject is rendered alone, assembled (no explode), in a small
 * offscreen WebGPU renderer with a transparent background (the UI's panel
 * shows through). A clear carrier brings its riders (the recovery bay shows
 * its stowed chute, as concept 01's inspector card). Two variants:
 * - `tree`: portrait (2:3, the row icon box), body axis near vertical with the nose up (concept 01's
 *   row icons), `FRAMING_PRESETS.thumb`;
 * - `card`: wide, the `01-focus` angle, for the inspector header,
 *   `FRAMING_PRESETS.card`;
 * - `snap`: the whole assembled rocket on a shallow diagonal with its soft
 *   contact shadow (the shared studio floor, `productStage.ts`), for the
 *   Results run snapshot cards (`SNAPSHOT_KEY`, `FRAMING_PRESETS["04"]`).
 * Visual tier (I13): pictures only.
 */
import type { EvaluatedModel } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { fitCamera, FRAMING_PRESETS, presetPose, type FramingPreset } from "../detail/framing.ts";
import type { Vec3 } from "../detail/types.ts";
import { loadAssembly } from "../viewport/assembly-model.ts";
import { type GlbDeps } from "../viewport/glb-source.ts";
import { loadStudioEnvironment, STUDIO } from "../viewport/lighting.ts";
import { BODY_TO_YUP_RX } from "../viewport/probe.ts";
import { StudioFloor } from "../viewport/productStage.ts";
import type { AssemblyModel } from "../viewport/scene.ts";

export type ThumbVariant = "tree" | "card" | "snap";

/** Pixel size per variant (the UI scales them down; 2x the largest display size). */
export const THUMB_SIZES: Record<ThumbVariant, readonly [number, number]> = { tree: [64, 96], card: [400, 200], snap: [204, 124] };

const PRESET: Record<ThumbVariant, FramingPreset> = { tree: FRAMING_PRESETS.thumb, card: FRAMING_PRESETS.card, snap: FRAMING_PRESETS["04"] };

/** Cache key of the whole-rocket snapshot (Results run cards); not a component id (ids are snake_case). */
export const SNAPSHOT_KEY = "snap-assembly";

/** Cache key of a part thumbnail: the component id (tree) or `<id>--card`; the snapshot has one key. */
export function thumbKey(id: string, variant: ThumbVariant = "tree"): string {
  return variant === "snap" ? SNAPSHOT_KEY : variant === "tree" ? id : `${id}--card`;
}

/** Every key a model needs. */
export function thumbKeys(ids: readonly string[]): string[] {
  return ids.flatMap((id) => [thumbKey(id, "tree"), thumbKey(id, "card")]);
}

/**
 * `keys` in the order they are drawn: what every page's tree shows before the
 * cards, and the clear parts after the others. The first clear part has its
 * shaders made then, which without a fast graphics card takes many seconds, and
 * every row below it kept its icon for as long.
 */
export function bakeOrder(keys: readonly string[], isClear: (id: string) => boolean): string[] {
  const rank = (key: string): number => {
    const { id, variant } = parseThumbKey(key);
    return variant === "snap" ? 4 : (variant === "tree" ? 0 : 2) + (isClear(id) ? 1 : 0);
  };
  return keys.map((key, i) => ({ key, i, r: rank(key) })).sort((a, b) => a.r - b.r || a.i - b.i).map((k) => k.key);
}

/** Every key the baker keeps current: the part thumbnails plus the snapshot. */
export function bakeKeys(ids: readonly string[]): string[] {
  return [...thumbKeys(ids), SNAPSHOT_KEY];
}

/** `<id>` / `<id>--card` / `SNAPSHOT_KEY` back to its parts (the snapshot's id is empty: every part). */
export function parseThumbKey(key: string): { id: string; variant: ThumbVariant } {
  if (key === SNAPSHOT_KEY) return { id: "", variant: "snap" };
  return key.endsWith("--card") ? { id: key.slice(0, -"--card".length), variant: "card" } : { id: key, variant: "tree" };
}

/** The parts drawn in `id`'s thumbnail: itself, plus the contents riding in it when it is clear. */
export function thumbSubject(model: AssemblyModel, id: string): string[] {
  const part = model.parts.get(id);
  if (!part) return [];
  if (!part.look.clear) return [id];
  const riders = [...model.plan.follows].filter(([, host]) => host === id).map(([rider]) => rider);
  return [id, ...riders.filter((r) => r !== id)];
}

/**
 * Whether the picture for a key would be of the real thing. A custom part
 * whose shape is not at hand has a box, or nothing, in the model; pictures are
 * kept under the model's hash, so one with that in it would stay.
 */
export function isWhole(model: AssemblyModel, id: string, variant: ThumbVariant, undrawn: ReadonlySet<string>): boolean {
  if (undrawn.size === 0) return true;
  return variant !== "snap" && !undrawn.has(id) && model.parts.get(id)?.look.clear !== true;
}

/**
 * The least linear luminance (Rec. 709) a part's base colour is drawn with in
 * a tree or card thumbnail. Those sit on the dark panels (#1b1e20 to
 * #25292c), where a black gloss lug or a carbon part renders as a shape the
 * panel swallows; at this floor it reads as a mid grey. Light parts are well
 * above it and are drawn as they are.
 */
export const THUMB_MIN_LUMINANCE = 0.16;

/** Linear Rec. 709 luminance of a linear RGB colour. */
export function luminance(rgb: readonly [number, number, number]): number {
  return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
}

/**
 * A linear RGB colour raised to at least `floor` luminance with its hue
 * kept (scaled), or grey at the floor for a black; unchanged when it is
 * already as light. Channels are clamped to 1.
 */
export function liftedColor(rgb: readonly [number, number, number], floor = THUMB_MIN_LUMINANCE): [number, number, number] {
  const l = luminance(rgb);
  if (l >= floor) return [rgb[0], rgb[1], rgb[2]];
  // Scale the colour up (its hue kept); a channel that saturates leaves a shortfall, made up toward white. A black is grey.
  if (l < 1e-6) return [floor, floor, floor];
  const k = floor / l;
  const scaled: [number, number, number] = [Math.min(1, rgb[0] * k), Math.min(1, rgb[1] * k), Math.min(1, rgb[2] * k)];
  const short = floor - luminance(scaled);
  if (short <= 1e-9) return scaled;
  const t = short / (1 - luminance(scaled));
  return [scaled[0] + (1 - scaled[0]) * t, scaled[1] + (1 - scaled[1]) * t, scaled[2] + (1 - scaled[2]) * t];
}

/**
 * Which instance of a part set around the body (a fin set) a thumbnail
 * shows: the one seen most nearly broadside, whose plane (the body axis and
 * its radial direction) faces the camera. `centres` are the instances'
 * centres (world), `axis` the body axis through the world origin, `back`
 * the camera's direction from its target. Index into `centres`, or -1 when
 * none lies off the axis.
 */
export function broadsideInstance(centres: readonly Vec3[], axis: Vec3, back: Vec3): number {
  let best = -1;
  let score = -Infinity;
  centres.forEach((c, i) => {
    const r = radial(c, axis);
    if (r === null) return;
    const n: Vec3 = [axis[1] * r[2] - axis[2] * r[1], axis[2] * r[0] - axis[0] * r[2], axis[0] * r[1] - axis[1] * r[0]];
    // Broadside first; between two equally broadside, the one on the camera's side.
    const s = Math.abs(n[0] * back[0] + n[1] * back[1] + n[2] * back[2]) + 1e-3 * (r[0] * back[0] + r[1] * back[1] + r[2] * back[2]);
    if (s > score + 1e-9) {
      score = s;
      best = i;
    }
  });
  return best;
}

/** The unit direction from the axis (through the origin) to `p`, or null on the axis. */
export function radial(p: Vec3, axis: Vec3): Vec3 | null {
  const along = p[0] * axis[0] + p[1] * axis[1] + p[2] * axis[2];
  const r: Vec3 = [p[0] - along * axis[0], p[1] - along * axis[1], p[2] - along * axis[2]];
  const l = Math.hypot(...r);
  return l < 1e-9 ? null : [r[0] / l, r[1] / l, r[2] / l];
}

/** Angle (rad, 0..pi) between the radial directions of two points about `axis`; pi when either is on the axis. */
export function rollApart(a: Vec3, b: Vec3, axis: Vec3): number {
  const ra = radial(a, axis);
  const rb = radial(b, axis);
  if (ra === null || rb === null) return Math.PI;
  return Math.acos(Math.max(-1, Math.min(1, ra[0] * rb[0] + ra[1] * rb[1] + ra[2] * rb[2])));
}

/** Fin sets: their thumbnails show one fin, framed (the row says how many). */
const ONE_INSTANCE = (kind: string): boolean => kind.endsWith("fin_set");
/** Meshes within this roll of the chosen fin's centre belong to it (fins are at least 30 degrees apart in practice). */
const SAME_ROLL = (12 * Math.PI) / 180;

export class ThumbnailRenderer {
  private readonly scene = new THREE.Scene();
  private readonly stage = new THREE.Group();
  /** The snapshot's contact shadow. */
  private readonly floor = new StudioFloor();

  private constructor(
    private readonly renderer: THREE.WebGPURenderer,
    private readonly canvas: HTMLCanvasElement,
  ) {
    this.stage.rotation.x = BODY_TO_YUP_RX;
    this.scene.add(this.stage, this.floor.mesh);
    this.scene.add(new THREE.HemisphereLight(0xe4ecf5, 0x1a1d21, STUDIO.hemisphere));
    const key = new THREE.DirectionalLight(0xffffff, STUDIO.key);
    key.position.set(-1, 2.5, 2);
    const rim = new THREE.DirectionalLight(0xa9c8ff, STUDIO.rim);
    rim.position.set(2, 1, -2);
    this.scene.add(key, rim);
  }

  /** A renderer on its own offscreen canvas; null without WebGPU (the UI keeps its line icons). */
  static async create(): Promise<ThumbnailRenderer | null> {
    if (typeof navigator === "undefined" || !("gpu" in navigator) || !navigator.gpu) return null;
    const canvas = document.createElement("canvas");
    canvas.width = THUMB_SIZES.card[0];
    canvas.height = THUMB_SIZES.card[1];
    const renderer = new THREE.WebGPURenderer({ canvas, antialias: true, alpha: true });
    try {
      await renderer.init();
    } catch {
      renderer.dispose();
      return null;
    }
    if (!(renderer.backend as { isWebGPUBackend?: boolean }).isWebGPUBackend) {
      renderer.dispose();
      return null;
    }
    renderer.setClearColor(0x000000, 0);
    renderer.toneMapping = THREE.NeutralToneMapping;
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.setPixelRatio(1);
    const t = new ThumbnailRenderer(renderer, canvas);
    try {
      t.scene.environment = await loadStudioEnvironment();
      t.scene.environmentIntensity = STUDIO.envIntensity;
    } catch {
      // Lights alone still read.
    }
    return t;
  }

  /** Renders `id` (and its riders) of `model` as a PNG (base64). */
  async render(model: AssemblyModel, id: string, variant: ThumbVariant): Promise<string | null> {
    // The snapshot: every part shown assembled (internals stay hidden, as the closed rocket).
    const ids = variant === "snap" ? [...model.parts.values()].filter((p) => p.node.visible).map((p) => p.id) : thumbSubject(model, id);
    if (ids.length === 0) return null;
    this.stage.clear();
    const [w, h] = THUMB_SIZES[variant];
    const preset = PRESET[variant];
    const pose = presetPose(preset);
    for (const pid of ids) {
      const part = model.parts.get(pid)!;
      const clone = part.node.clone(true);
      clone.position.set(0, 0, 0);
      clone.visible = true;
      this.stage.add(clone);
      if (variant !== "snap" && ONE_INSTANCE(part.kind)) {
        this.stage.updateMatrixWorld(true);
        keepOneInstance(clone, pose.back);
      }
    }
    // On the dark panels a dark part needs a floor on its colour to read; the snapshot keeps the true colours.
    const lifted = variant === "snap" ? [] : liftDarkMaterials(this.stage);
    this.stage.updateMatrixWorld(true);
    const box = new THREE.Box3().setFromObject(this.stage, true);
    if (box.isEmpty()) {
      for (const m of lifted) m.dispose();
      return null;
    }
    if (variant === "snap") {
      // Soft contact shadow just under the body (fins dip past it), scaled to the body radius.
      const radius = Math.max(1e-3, model.plan.diameter / 2);
      this.floor.place(this.stage, box.min.y - 0.02 * radius, radius);
    } else this.floor.mesh.visible = false;
    // The fit points: the meshes' own vertices, so the geometry that is there fills the frame (a long body
    // on a diagonal, a spool or a ring seen at an angle fills far less than its box); the box corners
    // only when there are none.
    const pts: Vec3[] = sampledVertices(this.stage, variant === "snap" ? 4000 : 2000);
    if (pts.length === 0) for (const x of [box.min.x, box.max.x]) for (const y of [box.min.y, box.max.y]) for (const z of [box.min.z, box.max.z]) pts.push([x, y, z]);
    const fit = fitCamera(pts, pose, preset.fovDeg, w / h, preset.fit);
    const cam = new THREE.PerspectiveCamera(preset.fovDeg, w / h, 1e-4, 100);
    cam.position.set(...fit.position);
    cam.up.set(...fit.up);
    cam.lookAt(...fit.target);
    const dist = cam.position.distanceTo(new THREE.Vector3(...fit.target));
    cam.near = dist / 100;
    cam.far = dist * 10;
    cam.updateProjectionMatrix();
    cam.updateMatrixWorld(true);
    this.renderer.setSize(w, h, false);
    await this.renderer.compileAsync(this.scene, cam);
    // Render and read in one task (a WebGPU canvas reads back only while its frame is current).
    this.renderer.render(this.scene, cam);
    const url = this.canvas.toDataURL("image/png");
    this.stage.clear();
    for (const m of lifted) m.dispose();
    this.floor.mesh.visible = false;
    return url.slice(url.indexOf(",") + 1);
  }

  dispose(): void {
    this.stage.clear();
    this.floor.dispose();
    this.renderer.dispose();
  }
}

/**
 * Leaves only the most broadside instance of a part set around the body
 * axis in `clone` (already in the stage, world matrices current): its
 * meshes are those whose centres share its roll about the axis. The axis is
 * the part's body X through the body origin.
 */
function keepOneInstance(clone: THREE.Object3D, back: Vec3): void {
  const meshes: { mesh: THREE.Mesh; centre: Vec3 }[] = [];
  clone.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    const b = new THREE.Box3().setFromObject(o, true);
    if (b.isEmpty()) return;
    const c = b.getCenter(new THREE.Vector3());
    meshes.push({ mesh: o, centre: [c.x, c.y, c.z] });
  });
  if (meshes.length < 2) return;
  const origin = new THREE.Vector3().setFromMatrixPosition(clone.matrixWorld);
  const ax = new THREE.Vector3(1, 0, 0).transformDirection(clone.matrixWorld);
  const axis: Vec3 = [ax.x, ax.y, ax.z];
  const rel = meshes.map((m) => [m.centre[0] - origin.x, m.centre[1] - origin.y, m.centre[2] - origin.z] as Vec3);
  const pick = broadsideInstance(rel, axis, back);
  if (pick < 0) return;
  const drop = meshes.filter((_, i) => rollApart(rel[i]!, rel[pick]!, axis) > SAME_ROLL);
  // Every mesh on one roll is one part, not a set: nothing to choose.
  if (drop.length === 0) return;
  for (const m of drop) m.mesh.removeFromParent();
}

/** Gives every mesh under `root` whose colour is darker than the floor its own copy of the material, lifted; returns the copies to dispose. */
function liftDarkMaterials(root: THREE.Object3D): THREE.Material[] {
  const copies = new Map<THREE.Material, THREE.Material>();
  const lift = (m: THREE.Material): THREE.Material => {
    const color = (m as THREE.Material & { color?: unknown }).color;
    if (!(color instanceof THREE.Color)) return m;
    const rgb: [number, number, number] = [color.r, color.g, color.b];
    if (luminance(rgb) >= THUMB_MIN_LUMINANCE) return m;
    let copy = copies.get(m);
    if (copy === undefined) {
      copy = m.clone();
      (copy as THREE.Material & { color: THREE.Color }).color.setRGB(...liftedColor(rgb));
      copies.set(m, copy);
    }
    return copy;
  };
  root.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    o.material = Array.isArray(o.material) ? o.material.map(lift) : lift(o.material as THREE.Material);
  });
  return [...copies.values()];
}

/** World positions of the visible meshes' vertices under `root`, about `max` of them (fit points). */
export function sampledVertices(root: THREE.Object3D, max: number): Vec3[] {
  const meshes: THREE.Mesh[] = [];
  let total = 0;
  root.updateMatrixWorld(true);
  root.traverseVisible((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    const n = (o.geometry as THREE.BufferGeometry).getAttribute("position")?.count ?? 0;
    if (n === 0) return;
    meshes.push(o);
    total += n;
  });
  const step = Math.max(1, Math.ceil(total / Math.max(1, max)));
  const out: Vec3[] = [];
  const v = new THREE.Vector3();
  for (const m of meshes) {
    const pos = (m.geometry as THREE.BufferGeometry).getAttribute("position");
    for (let i = 0; i < pos.count; i += step) {
      v.fromBufferAttribute(pos, i).applyMatrix4(m.matrixWorld);
      out.push([v.x, v.y, v.z]);
    }
  }
  return out;
}

/**
 * Renders the thumbnails `keys` of `evaluated` (its own GLB, detail
 * applied; the live viewport is untouched) and hands each to `onThumb` as
 * it lands. Returns the keys rendered; empty without WebGPU.
 */
export async function bakeThumbnails(
  evaluated: EvaluatedModel,
  glbDeps: GlbDeps,
  keys: readonly string[],
  onThumb: (key: string, png: string) => void,
  isCancelled: () => boolean = () => false,
): Promise<string[]> {
  if (keys.length === 0) return [];
  const r = await ThumbnailRenderer.create();
  if (!r) return [];
  let model: AssemblyModel | null = null;
  const done: string[] = [];
  try {
    const loaded = await loadAssembly(evaluated, glbDeps);
    model = loaded.model;
    if (loaded.source !== "rw-wasm") return [];
    const undrawn = new Set(loaded.undrawn.map((p) => p.id));
    model.apply({ explode: 0, hidden: [], showInternals: false, section: false });
    const drawn = model;
    for (const key of bakeOrder(keys, (id) => drawn.parts.get(id)?.look.clear === true)) {
      if (isCancelled()) break;
      const { id, variant } = parseThumbKey(key);
      if (!isWhole(model, id, variant, undrawn)) continue;
      const png = await r.render(model, id, variant);
      if (png === null) continue;
      done.push(key);
      onThumb(key, png);
    }
    return done;
  } finally {
    model?.dispose();
    r.dispose();
  }
}
