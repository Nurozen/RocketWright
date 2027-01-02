/**
 * The 3D preview's renderer (R7.4, deviation 20): one WebGPU canvas (WebGL 2
 * where WebGPU is missing) showing a `previewScene.ts` scene with its own
 * pose and millimetre framing, orbit controls, the studio light, the bed's
 * shadow, and Section. No Explode and no Show internals: the solids are the
 * export's, whole.
 *
 * Renders on demand (a camera move, a toggle, a new scene) and tells its
 * listener after each frame, so the page can place the dimension labels and
 * the axis gizmo over the canvas.
 */
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import * as THREE from "three/webgpu";
import { fitCamera, fitFlat, type FitRect } from "../../detail/framing.ts";
import { sampledVertices } from "../../render/thumbnails.ts";
import { loadStudioRig, STUDIO } from "../../viewport/lighting.ts";
import { cameraBasis, viewPose, type Vec3 as ViewVec3, type ViewPose } from "../../viewport/views.ts";
import type { ViewId } from "@rw/contracts";
import { pickCamera, type PickCamera } from "../../viewport/topoPick.ts";
import { FILE_TO_WORLD, partsWorldBox, type PreviewScene } from "./previewScene.ts";

export type PreviewBackend = "pending" | "webgpu" | "webgl" | "none";

export interface PreviewLook {
  view: ViewId;
  /** The bed is drawn (print placement only). */
  bed: boolean;
  shadows: boolean;
  section: boolean;
  /** Dimension lines and their labels. */
  dimensions: boolean;
  /** A direction of the page's own, in place of `view`'s (the Parts page's view cube). Compared by identity: a new object frames again. */
  pose?: ViewPose | undefined;
  /** World points to frame in place of the subject, with or without one: where a sketch is drawn. Read when the view is framed. */
  around?: readonly ViewVec3[] | undefined;
  /** Without perspective, as a drawing is: what lies above or below the plane that is looked at stands where it is. */
  flat?: boolean | undefined;
}

/** Where the subject may reach on screen (fractions, y down): room for the caption below and the gizmo at the right. */
const FIT: FitRect = { x0: 0.08, y0: 0.06, x1: 0.92, y1: 0.86 };
const FOV_DEG = 24;

/**
 * Camera poses in the Y-up world. `design` takes the assembly's presets (the
 * body frame: nose to the upper left in Iso, the open aft end toward the
 * viewer). `print` stands the part up: Iso from front-right and above, as a
 * slicer shows its plate; the others along the file's axes.
 */
export function previewPose(view: ViewId, placement: "print" | "design"): ViewPose {
  if (placement === "design") return { ...viewPose(view), fovDeg: FOV_DEG };
  switch (view) {
    case "top":
      return { dir: [0, 1, 0], up: [0, 0, -1], fovDeg: FOV_DEG };
    case "front": // from the file's -Y (world +Z)
      return { dir: [0, 0, 1], up: [0, 1, 0], fovDeg: FOV_DEG };
    case "side": // from +X
      return { dir: [1, 0, 0], up: [0, 1, 0], fovDeg: FOV_DEG };
    case "rear":
      return { dir: [0, 0, -1], up: [0, 1, 0], fovDeg: FOV_DEG };
    case "iso":
    default: {
      const d: ViewVec3 = [0.62, 0.62, 0.86];
      const l = Math.hypot(...d);
      return { dir: [d[0] / l, d[1] / l, d[2] / l], up: [0, 1, 0], fovDeg: FOV_DEG };
    }
  }
}

function boxCorners(b: THREE.Box3): ViewVec3[] {
  const out: ViewVec3[] = [];
  for (const x of [b.min.x, b.max.x]) for (const y of [b.min.y, b.max.y]) for (const z of [b.min.z, b.max.z]) out.push([x, y, z]);
  return out;
}

export class PreviewView {
  readonly scene = new THREE.Scene();
  private readonly lens = new THREE.PerspectiveCamera(FOV_DEG, 1, 1, 1e5);
  private readonly level = new THREE.OrthographicCamera(-1, 1, 1, -1, 1, 1e5);
  /** The one that is looked through: `level` while the look is flat. */
  private camera: THREE.PerspectiveCamera | THREE.OrthographicCamera = this.lens;
  backend: PreviewBackend = "pending";
  error: string | null = null;
  private renderer: THREE.WebGPURenderer | null = null;
  private controls: OrbitControls | null = null;
  private readonly key = new THREE.DirectionalLight(0xffffff, STUDIO.key);
  private content: PreviewScene | null = null;
  private placement: "print" | "design" = "print";
  private look: PreviewLook = { view: "iso", bed: true, shadows: true, section: false, dimensions: true };
  private size = { w: 1, h: 1 };
  private readonly target = new THREE.Vector3();
  /** Of the subject as last framed (mm). */
  private radius = 1;
  private dirty = true;
  private disposed = false;
  private readonly listeners = new Set<() => void>();
  /** Frames drawn since the last scene was set (the page waits for two). */
  framesSinceScene = 0;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly fit: FitRect = FIT,
  ) {
    this.scene.add(new THREE.HemisphereLight(0xe4ecf5, 0x1a1d21, STUDIO.hemisphere));
    this.key.castShadow = true;
    this.key.shadow.mapSize.set(2048, 2048);
    this.key.shadow.bias = -0.0004;
    this.key.shadow.normalBias = 0.4;
    this.key.shadow.radius = 4;
    this.scene.add(this.key, this.key.target);
    const fill = new THREE.DirectionalLight(0xffffff, STUDIO.key * 0.3);
    fill.position.set(1.5, 0.6, 1.2);
    const rim = new THREE.DirectionalLight(0xa9c8ff, STUDIO.rim);
    rim.position.set(-3, 1.5, -2);
    this.scene.add(fill, rim);
  }

  /** Creates the renderer. Never throws: failure leaves backend `none` and `error` set. */
  async init(): Promise<PreviewBackend> {
    try {
      const renderer = new THREE.WebGPURenderer({ canvas: this.canvas, antialias: true, alpha: true });
      await renderer.init();
      if (this.disposed) {
        renderer.dispose();
        return this.backend;
      }
      renderer.setClearColor(0x000000, 0);
      renderer.toneMapping = THREE.NeutralToneMapping;
      renderer.toneMappingExposure = 0.9;
      renderer.outputColorSpace = THREE.SRGBColorSpace;
      renderer.shadowMap.enabled = true;
      renderer.shadowMap.type = THREE.PCFSoftShadowMap;
      renderer.setPixelRatio(window.devicePixelRatio);
      renderer.setSize(this.size.w, this.size.h, false);
      this.renderer = renderer;
      this.backend = (renderer.backend as { isWebGPUBackend?: boolean }).isWebGPUBackend ? "webgpu" : "webgl";
      try {
        this.scene.environment = await loadStudioRig();
        this.scene.environmentIntensity = STUDIO.envIntensity * 0.7;
      } catch {
        try {
          this.scene.environment = new THREE.PMREMGenerator(renderer).fromScene(new RoomEnvironment(), 0.04).texture;
        } catch {
          // The lights alone still read.
        }
      }
      if (this.disposed) return this.backend;
      const controls = new OrbitControls(this.camera, this.canvas);
      controls.enableDamping = false;
      controls.addEventListener("change", () => {
        this.clip();
        this.invalidate();
      });
      this.controls = controls;
      renderer.setAnimationLoop(() => this.tick());
    } catch (e) {
      this.backend = "none";
      this.error = e instanceof Error ? e.message : String(e);
    }
    this.invalidate();
    return this.backend;
  }

  onFrame(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  invalidate(): void {
    this.dirty = true;
  }

  resize(w: number, h: number): void {
    const nw = Math.max(1, Math.round(w));
    const nh = Math.max(1, Math.round(h));
    if (nw === this.size.w && nh === this.size.h) return;
    this.size = { w: nw, h: nh };
    this.renderer?.setSize(nw, nh, false);
    this.lens.aspect = nw / nh;
    this.level.left = (-this.level.top * nw) / nh;
    this.level.right = (this.level.top * nw) / nh;
    this.camera.updateProjectionMatrix();
    this.frame();
    this.invalidate();
  }

  viewSize(): { w: number; h: number } {
    return this.size;
  }

  /**
   * Shows `content` (the view owns it from now on and disposes the one it
   * replaces). `keepCamera` leaves the person's own view of a model that only
   * changed.
   */
  setScene(content: PreviewScene | null, placement: "print" | "design", keepCamera = false): void {
    if (this.content !== null) {
      this.scene.remove(this.content.root);
      this.content.dispose();
    }
    this.content = content;
    this.placement = placement;
    this.framesSinceScene = 0;
    if (content !== null) {
      this.scene.add(content.root);
      this.applyLook();
      if (!keepCamera) this.frame();
    }
    this.invalidate();
  }

  get current(): PreviewScene | null {
    return this.content;
  }

  setLook(look: PreviewLook): void {
    const reframe = look.view !== this.look.view || look.pose !== this.look.pose || look.bed !== this.look.bed || look.dimensions !== this.look.dimensions || (look.flat === true) !== (this.look.flat === true);
    this.look = look;
    this.camera = look.flat === true ? this.level : this.lens;
    if (this.controls !== null) this.controls.object = this.camera;
    this.applyLook();
    if (reframe) this.frame();
    this.invalidate();
  }

  private applyLook(): void {
    const c = this.content;
    if (c === null) return;
    const bed = c.decor.getObjectByName("rw-fab-bed");
    if (bed !== undefined) bed.visible = this.look.bed;
    const dims = c.decor.getObjectByName("rw-fab-dimensions");
    if (dims !== undefined) dims.visible = this.look.dimensions;
    c.parts.enabled = this.look.section;
    c.parts.clippingPlanes = [c.section];
    for (const s of c.solids) s.mesh.castShadow = this.look.shadows;
    this.key.castShadow = this.look.shadows;
  }

  /**
   * What the camera frames (world points): points on the solids, the
   * bed's corners when it is shown, and the dimension lines' ends when they
   * are, each set on its own so empty air above the bed is not framed.
   */
  private subjectPoints(): ViewVec3[] {
    const c = this.content!;
    // Surface samples, not the box: a tube's empty box corners would leave the part small.
    if (partsWorldBox(c).isEmpty()) return [];
    const points: ViewVec3[] = sampledVertices(c.parts, 6000).map((p) => [p[0], p[1], p[2]]);
    const bed = c.decor.getObjectByName("rw-fab-bed");
    if (bed !== undefined && bed.visible) points.push(...boxCorners(new THREE.Box3().setFromObject(bed)));
    if (this.look.dimensions) {
      c.frame.updateMatrixWorld(true);
      for (const d of c.dimensions)
        for (const p of [d.a, d.b]) {
          const w = new THREE.Vector3(...p).applyMatrix4(c.frame.matrixWorld);
          points.push([w.x, w.y, w.z]);
        }
    }
    return points;
  }

  /** Moves the camera as a drag or the wheel does, for the keys: turned by angles (rad), slid by pixels, or closer by a factor. */
  steer(by: { turn?: readonly [number, number]; slide?: readonly [number, number]; closer?: number }): void {
    const c = this.controls;
    if (c === null) return;
    if (by.turn !== undefined) {
      c.rotateLeft(by.turn[0]);
      c.rotateUp(by.turn[1]);
    }
    if (by.slide !== undefined) c.pan(...by.slide);
    if (by.closer !== undefined) c.dollyOut(by.closer);
  }

  /** Frames the subject again from where the camera looks now: the person's own turn of it is kept. */
  fitView(): void {
    const { up, back } = this.basis();
    this.frame({ dir: back, up, fovDeg: FOV_DEG });
  }

  /** Frames the subject from the current view's pose and aims the key light and its shadow at it. */
  frame(from?: ViewPose): void {
    const c = this.content;
    const around = this.look.around;
    const subject = c === null || c.solids.length === 0 ? [] : this.subjectPoints();
    const points = around === undefined ? subject : [...around];
    // The light and the clipping planes are for all there is, however little of it is framed.
    const box = new THREE.Box3().setFromArray([...subject, ...points].flat());
    if (box.isEmpty()) return;
    const pose = from ?? this.look.pose ?? previewPose(this.look.view, this.placement);
    const basis = cameraBasis(pose);
    const radius = box.getBoundingSphere(new THREE.Sphere()).radius;
    const fit = this.camera === this.level ? this.fitLevel(points, basis, radius) : fitCamera(points, basis, FOV_DEG, this.size.w / this.size.h, this.fit);
    this.camera.position.set(...fit.position);
    this.camera.up.set(...fit.up);
    this.camera.lookAt(...fit.target);
    this.target.set(...fit.target);
    this.radius = radius;
    this.controls?.target.copy(this.target);
    this.clip();
    this.controls?.update();
    // Key light from upper left front, its shadow box around the subject.
    const centre = box.getCenter(new THREE.Vector3());
    this.key.target.position.copy(centre);
    this.key.position.copy(centre).add(new THREE.Vector3(-0.5, 1.6, 0.9).normalize().multiplyScalar(radius * 3));
    const cam = this.key.shadow.camera as THREE.OrthographicCamera;
    cam.left = -radius * 1.3;
    cam.right = radius * 1.3;
    cam.top = radius * 1.3;
    cam.bottom = -radius * 1.3;
    cam.near = radius * 0.5;
    cam.far = radius * 6;
    cam.updateProjectionMatrix();
    this.key.target.updateMatrixWorld();
    this.invalidate();
  }

  /** From where makes no difference to what it shows, as long as all of it is before the camera. */
  private fitLevel(points: readonly ViewVec3[], pose: ReturnType<typeof cameraBasis>, radius: number): { position: ViewVec3; target: ViewVec3; up: ViewVec3 } {
    const { target, up, height } = fitFlat(points, pose, this.size.w / this.size.h, this.fit);
    const half = height / 2;
    Object.assign(this.level, { top: half, bottom: -half, left: (-half * this.size.w) / this.size.h, right: (half * this.size.w) / this.size.h, zoom: 1 });
    const far = 6 * Math.max(radius, 1e-3);
    return { position: [target[0] + far * pose.back[0], target[1] + far * pose.back[1], target[2] + far * pose.back[2]], target, up };
  }

  /** The near and far planes for where the camera is: a closer look must not cut into the subject. */
  private clip(): void {
    const dist = this.camera.position.distanceTo(this.controls?.target ?? this.target);
    this.camera.near = Math.max(this.radius * 0.002, 1e-3, dist - this.radius * 3);
    this.camera.far = dist + this.radius * 6;
    this.camera.updateProjectionMatrix();
  }

  /** A world point to canvas pixels (y down); `z` > 1 is behind the camera. */
  project(p: THREE.Vector3): { x: number; y: number; z: number } {
    const v = p.clone().project(this.camera);
    return { x: ((v.x + 1) / 2) * this.size.w, y: ((1 - v.y) / 2) * this.size.h, z: v.z };
  }

  /** The camera as the picking reads it: in the file's own coordinates and the canvas's pixels. */
  pickCamera(): PickCamera {
    this.camera.updateMatrixWorld();
    return pickCamera(this.camera, FILE_TO_WORLD, this.size);
  }

  /** The camera's right, up and back in the world, for the axis gizmo. */
  basis(): { right: ViewVec3; up: ViewVec3; back: ViewVec3 } {
    const e = this.camera.matrixWorld.elements;
    return { right: [e[0]!, e[1]!, e[2]!], up: [e[4]!, e[5]!, e[6]!], back: [e[8]!, e[9]!, e[10]!] };
  }

  private tick(): void {
    if (!this.dirty || this.renderer === null) return;
    this.dirty = false;
    this.camera.updateMatrixWorld();
    this.renderer.render(this.scene, this.camera);
    this.framesSinceScene++;
    for (const fn of this.listeners) fn();
  }

  dispose(): void {
    this.disposed = true;
    this.listeners.clear();
    this.controls?.dispose();
    this.renderer?.setAnimationLoop(null);
    if (this.content !== null) {
      this.scene.remove(this.content.root);
      this.content.dispose();
      this.content = null;
    }
    this.renderer?.dispose();
    this.renderer = null;
  }
}
