/**
 * The renderer for the Parts page's tests: it draws nothing, remembers what it
 * was given and looks at it with a real camera, so pointing works. Stands in
 * for `fabricate/previewView.ts`. Test data only.
 */
import * as THREE from "three/webgpu";
import { pickCamera, type PickCamera } from "../../viewport/topoPick.ts";
import { cameraBasis } from "../../viewport/views.ts";
import { FILE_TO_WORLD } from "../fabricate/previewScene.ts";
import type { PreviewLook } from "../fabricate/previewView.ts";
import type { PartScene } from "./partScene.ts";

export const SIZE = { w: 800, h: 600 };

export const canvas = { backend: "webgl", look: null as PreviewLook | null, scene: null as PartScene | null, kept: [] as boolean[], fits: 0, frames: 0, steered: [] as object[] };

export function resetCanvas(): void {
  Object.assign(canvas, { backend: "webgl", look: null, scene: null, kept: [], fits: 0, frames: 0, steered: [] });
}

export const scene = (): PartScene => canvas.scene!;

export class PreviewView {
  private fns = new Set<() => void>();
  init = async () => canvas.backend;
  resize = () => undefined;
  onFrame = (fn: () => void) => {
    this.fns.add(fn);
    return () => this.fns.delete(fn);
  };
  invalidate = () =>
    void setTimeout(() => {
      canvas.frames++;
      for (const f of this.fns) f();
    }, 0);
  setScene = (next: PartScene | null, _: string, keep = false) => {
    canvas.scene = next;
    canvas.kept.push(keep);
    this.invalidate();
  };
  setLook = (look: PreviewLook) => {
    canvas.look = look;
    this.invalidate();
  };
  fitView = () => {
    canvas.fits++;
    this.invalidate();
  };
  steer = (by: object) => void canvas.steered.push(by);
  basis = () => cameraBasis(canvas.look!.pose!);
  pickCamera = (): PickCamera => {
    const { dir, up } = canvas.look!.pose!;
    const { around } = canvas.look!;
    const box = around === undefined ? (canvas.scene?.box ?? new THREE.Box3()).clone().applyMatrix4(FILE_TO_WORLD) : new THREE.Box3().setFromArray(around.flat());
    const ball = box.getBoundingSphere(new THREE.Sphere());
    // As far to the side of its middle as the other shows at that distance.
    const half = ball.radius * 6 * Math.tan((12 * Math.PI) / 180);
    const camera = canvas.look!.flat === true ? new THREE.OrthographicCamera((-half * SIZE.w) / SIZE.h, (half * SIZE.w) / SIZE.h, half, -half, 0.1, 1e4) : new THREE.PerspectiveCamera(24, SIZE.w / SIZE.h, 0.1, 1e4);
    camera.up.set(...up);
    camera.position.copy(ball.center).addScaledVector(new THREE.Vector3(...dir), ball.radius * 6);
    camera.lookAt(ball.center);
    camera.updateMatrixWorld();
    return pickCamera(camera, FILE_TO_WORLD, SIZE);
  };
  dispose = () => undefined;
}
