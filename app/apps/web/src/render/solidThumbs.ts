/**
 * Thumbnails of exported solids (R7.4, mockups 07 and 09): each solid the
 * export writes, alone, whole and centred, in a neutral light material, so a
 * Files row shows the part in the file (one fin, not the fin set; a ring
 * with its vents cut). The meshes are `export.preview`'s, millimetres in the
 * request's placement (print placement stands a part on the bed, +Z up).
 *
 * Rendered in one small offscreen WebGPU renderer with a transparent
 * background, a three-quarter view from above. A part much taller than it
 * is wide (a tube, a lug) leans a little, as the mockup draws it, so it
 * fills its box instead of standing as a thin post. Without WebGPU nothing
 * is rendered and the table keeps the model thumbnails.
 */
import type { ExportPreviewSolid } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { fitCamera, type Pose } from "../detail/framing.ts";
import type { Vec3 } from "../detail/types.ts";
import { loadStudioEnvironment, STUDIO } from "../viewport/lighting.ts";
import { previewSolidGeometry } from "./meshGeometry.ts";
import { sampledVertices } from "./thumbnails.ts";

/** Pixel size of a solid thumbnail: 2x the Files table's 48 x 44 box. */
export const SOLID_THUMB_PX: readonly [number, number] = [96, 88];

/** The mockup's part material: a light, slightly warm grey, matte. */
export const SOLID_THUMB_COLOR = 0xd4d1ca;

/** Camera direction (Y up, target to camera): 35 degrees right of front, 45 above, so a flat part shows its outline and a ring its holes. */
const VIEW_DIR: Vec3 = [Math.sin((35 * Math.PI) / 180) * Math.SQRT1_2, Math.SQRT1_2, Math.cos((35 * Math.PI) / 180) * Math.SQRT1_2];
const FOV_DEG = 20;
/** Where the part's projection may reach, as viewport fractions. */
const FIT = { x0: 0.07, y0: 0.07, x1: 0.93, y1: 0.93 };
/** How far an upright part leans on screen (deg, top to the right). */
export const LEAN_DEG = 18;

/** A part leans when it stands at least this many times taller than it is wide. */
const LEAN_ASPECT = 1.6;

/** Whether a solid of `sizeMm` ([x, y, z], +Z up) is drawn leaning. */
export function leans(sizeMm: readonly [number, number, number]): boolean {
  return sizeMm[2] >= LEAN_ASPECT * Math.max(sizeMm[0], sizeMm[1], 1e-6);
}

/** The camera basis for a solid: level, or rolled by {@link LEAN_DEG} for an upright part. */
export function solidThumbPose(sizeMm: readonly [number, number, number]): Pose {
  const back = normalize(VIEW_DIR);
  // A level horizon: screen right is horizontal in the world.
  const right0 = normalize(cross([0, 1, 0], back));
  const up0 = cross(back, right0);
  const a = leans(sizeMm) ? (LEAN_DEG * Math.PI) / 180 : 0;
  // Rolling the camera by +a about `back` turns the image by -a: the part's top goes right.
  const c = Math.cos(a);
  const s = Math.sin(a);
  const right = normalize([right0[0] * c + up0[0] * s, right0[1] * c + up0[1] * s, right0[2] * c + up0[2] * s]);
  return { back, right, up: cross(back, right) };
}

function cross(a: Vec3, b: Vec3): Vec3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}

function normalize(v: Vec3): Vec3 {
  const l = Math.hypot(v[0], v[1], v[2]) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
}

/** Print placement is +Z up; three.js draws +Y up. */
const Z_UP_TO_Y_UP = new THREE.Matrix4().makeRotationX(-Math.PI / 2);

export class SolidThumbRenderer {
  private readonly scene = new THREE.Scene();
  private readonly material = new THREE.MeshStandardMaterial({ color: SOLID_THUMB_COLOR, roughness: 0.62, metalness: 0 });

  private constructor(
    private readonly renderer: THREE.WebGPURenderer,
    private readonly canvas: HTMLCanvasElement,
  ) {
    this.scene.add(new THREE.HemisphereLight(0xf2f4f7, 0x3a3d42, STUDIO.hemisphere));
    const key = new THREE.DirectionalLight(0xffffff, STUDIO.key);
    key.position.set(-1.2, 2.5, 1.6);
    const fill = new THREE.DirectionalLight(0xffffff, STUDIO.key * 0.35);
    fill.position.set(2, 0.6, 1.4);
    const rim = new THREE.DirectionalLight(0xdfe8ff, STUDIO.rim);
    rim.position.set(1, 1.5, -2);
    this.scene.add(key, fill, rim);
  }

  /** A renderer on its own offscreen canvas; null without WebGPU. */
  static async create(): Promise<SolidThumbRenderer | null> {
    if (typeof navigator === "undefined" || !("gpu" in navigator) || !navigator.gpu) return null;
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = SOLID_THUMB_PX;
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
    // Under the studio's exposure: a light part's top face keeps its shading instead of clipping to white.
    renderer.toneMappingExposure = 0.78;
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    renderer.setPixelRatio(1);
    renderer.setSize(SOLID_THUMB_PX[0], SOLID_THUMB_PX[1], false);
    const t = new SolidThumbRenderer(renderer, canvas);
    try {
      t.scene.environment = await loadStudioEnvironment();
      t.scene.environmentIntensity = STUDIO.envIntensity * 0.6;
    } catch {
      // The lights alone still read.
    }
    return t;
  }

  /** One solid as a PNG data URL; null for an empty or malformed mesh. */
  async render(solid: ExportPreviewSolid): Promise<string | null> {
    let geometry: THREE.BufferGeometry;
    try {
      geometry = previewSolidGeometry(solid, { transform: Z_UP_TO_Y_UP });
    } catch {
      return null;
    }
    const mesh = new THREE.Mesh(geometry, this.material);
    try {
      if ((geometry.getAttribute("position")?.count ?? 0) === 0) return null;
      this.scene.add(mesh);
      const size: [number, number, number] = [solid.max_mm[0] - solid.min_mm[0], solid.max_mm[1] - solid.min_mm[1], solid.max_mm[2] - solid.min_mm[2]];
      const pose = solidThumbPose(size);
      const [w, h] = SOLID_THUMB_PX;
      const fit = fitCamera(sampledVertices(mesh, 3000), pose, FOV_DEG, w / h, FIT);
      const cam = new THREE.PerspectiveCamera(FOV_DEG, w / h, 1, 1e5);
      cam.position.set(...fit.position);
      cam.up.set(...fit.up);
      cam.lookAt(...fit.target);
      const dist = cam.position.distanceTo(new THREE.Vector3(...fit.target));
      cam.near = dist / 100;
      cam.far = dist * 10;
      cam.updateProjectionMatrix();
      cam.updateMatrixWorld(true);
      await this.renderer.compileAsync(this.scene, cam);
      // Render and read in one task (a WebGPU canvas reads back only while its frame is current).
      this.renderer.render(this.scene, cam);
      return this.canvas.toDataURL("image/png");
    } finally {
      this.scene.remove(mesh);
      geometry.dispose();
    }
  }

  dispose(): void {
    this.material.dispose();
    this.renderer.dispose();
  }
}

/**
 * Renders every solid of a preview, handing each URL to `onThumb` as it
 * lands. Returns how many were rendered; 0 without WebGPU.
 */
export async function renderSolidThumbs(solids: readonly ExportPreviewSolid[], onThumb: (name: string, url: string) => void, isCancelled: () => boolean = () => false): Promise<number> {
  if (solids.length === 0) return 0;
  const r = await SolidThumbRenderer.create();
  if (r === null) return 0;
  let done = 0;
  try {
    for (const s of solids) {
      if (isCancelled()) break;
      const url = await r.render(s);
      if (url === null) continue;
      done++;
      onThumb(s.name, url);
    }
    return done;
  } finally {
    r.dispose();
  }
}
