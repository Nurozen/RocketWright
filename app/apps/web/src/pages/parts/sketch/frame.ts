/**
 * Where a sketch lies on the part, and how the view looks at it. The axes are
 * the session's to say; while they are not known the sketch is drawn on a sheet
 * of its own.
 */
import * as THREE from "three/webgpu";
import type { PartMeshFile, schema } from "@rw/contracts";
import type { DeepReadonly } from "../../../state/types.ts";
import { flatNormal, pointerRay, project, type PickCamera } from "../../../viewport/topoPick.ts";
import type { ViewPose } from "../../../viewport/views.ts";
import type { P2 } from "./model.ts";

export interface SketchFrame {
  origin: THREE.Vector3;
  x: THREE.Vector3;
  y: THREE.Vector3;
  z: THREE.Vector3;
}

/** As the session gives it: of a sketch in `part.get`, and in an answer of `part.sketch`. */
export const axesOf = (f: DeepReadonly<schema.PartSketchFrame>): SketchFrame => {
  const v = (a: readonly number[]): THREE.Vector3 => new THREE.Vector3().fromArray(a);
  return { origin: v(f.origin_mm), x: v(f.x), y: v(f.y), z: v(f.normal) };
};

/** The face called `name` is one a sketch can lie on. */
export const isFlat = (bodies: readonly { mesh: PartMeshFile }[], name: string): boolean =>
  bodies.some(({ mesh }) => {
    const i = mesh.faces.findIndex((f) => f.name === name);
    return i !== -1 && flatNormal(mesh, i) !== null;
  });

/** The sheet of a sketch whose place on the part is not known. */
export const SHEET: SketchFrame = axesOf({ origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 1, 0], normal: [0, 0, 1] });

/** Square at it, its x to the right. The world is Y-up: the part's x, y, z are its x, -z, y. */
export function framePose(f: SketchFrame): ViewPose {
  const world = (v: THREE.Vector3): [number, number, number] => [v.x + 0, v.z + 0, -v.y + 0];
  return { dir: world(f.z), up: world(f.y), fovDeg: 24 };
}

export const toPart = (f: SketchFrame, p: P2): THREE.Vector3 => f.origin.clone().addScaledVector(f.x, p[0]).addScaledVector(f.y, p[1]);

export interface Sheet {
  /** To the canvas (CSS pixels); null behind the camera. */
  to(p: P2): { x: number; y: number } | null;
  /** From the canvas; null where the pointer's ray misses the plane. */
  from(x: number, y: number): P2 | null;
  /** Pixels for a millimetre, about the middle of the view. */
  scale: number;
  w: number;
  h: number;
}

/** The sketch's plane as the camera sees it. */
export function sheetOf(f: SketchFrame, c: PickCamera): Sheet {
  const plane = new THREE.Plane().setFromNormalAndCoplanarPoint(f.z, f.origin);
  const from = (x: number, y: number): P2 | null => {
    const at = pointerRay(c, x, y).intersectPlane(plane, new THREE.Vector3());
    if (at === null) return null;
    at.sub(f.origin);
    return [at.dot(f.x), at.dot(f.y)];
  };
  const to = (p: P2) => project(c, toPart(f, p));
  const [a, b] = [from(c.w / 2 - 20, c.h / 2), from(c.w / 2 + 20, c.h / 2)];
  const mm = a === null || b === null ? 0 : Math.hypot(a[0] - b[0], a[1] - b[1]);
  return { to, from, scale: mm > 0 ? 40 / mm : 1, w: c.w, h: c.h };
}
