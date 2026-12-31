/**
 * Where a sketch lies on the part, and how the view looks at it. The rules are
 * those the CAD worker places sketches by (`rw-cad/src/place.rs`): the session
 * does not pass the axes on. A plane they are not known for gives null, and the
 * sketch is then drawn on a sheet of its own.
 */
import * as THREE from "three/webgpu";
import type { PartMeshFile } from "@rw/contracts";
import { flatNormal, pointerRay, project, type PickCamera } from "../../../viewport/topoPick.ts";
import { parseLiteral } from "../../../ui/fields/units.ts";
import type { ViewPose } from "../../../viewport/views.ts";
import type { Values } from "../featureForm.ts";
import { refTarget, type Ref } from "../featureForm.ts";
import type { PartDoc } from "../model.ts";
import type { P2, SketchFields } from "./model.ts";

type V3 = readonly [number, number, number];

export interface SketchFrame {
  origin: THREE.Vector3;
  x: THREE.Vector3;
  y: THREE.Vector3;
  z: THREE.Vector3;
}

export interface FrameInput {
  doc: PartDoc;
  /** The part as it is before the sketch. */
  bodies: readonly { body: string; mesh: PartMeshFile }[];
}

const frame = (origin: V3 | THREE.Vector3, x: V3 | THREE.Vector3, z: V3 | THREE.Vector3): SketchFrame => {
  const v = (a: V3 | THREE.Vector3): THREE.Vector3 => (a instanceof THREE.Vector3 ? a.clone() : new THREE.Vector3(...a));
  return { origin: v(origin), x: v(x), z: v(z), y: v(z).cross(v(x)) };
};

const BUILT_IN: Readonly<Record<string, SketchFrame>> = { xy: frame([0, 0, 0], [1, 0, 0], [0, 0, 1]), yz: frame([0, 0, 0], [0, 1, 0], [1, 0, 0]), xz: frame([0, 0, 0], [1, 0, 0], [0, -1, 0]) };

/** With z along `z`; x is the part's X, or its Y where z runs along X, squared to z. */
function facing(origin: THREE.Vector3, z: THREE.Vector3): SketchFrame {
  const squared = (a: THREE.Vector3): THREE.Vector3 | null => {
    const v = a.addScaledVector(z, -a.dot(z));
    return v.length() < 1e-6 ? null : v.normalize();
  };
  return frame(origin, squared(new THREE.Vector3(1, 0, 0)) ?? squared(new THREE.Vector3(0, 1, 0))!, z);
}

/** The flat face called `name`: the way it looks, and one point on it. */
export function flatFace(bodies: FrameInput["bodies"], name: string): { normal: THREE.Vector3; at: THREE.Vector3 } | null {
  for (const { mesh } of bodies) {
    const i = mesh.faces.findIndex((f) => f.name === name);
    const normal = i === -1 ? null : flatNormal(mesh, i);
    if (normal !== null) return { normal, at: new THREE.Vector3().fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[3 * mesh.faces[i]!.firstTriangle]!) };
  }
  return null;
}

/** In the unit's SI: metres and radians. Null for an expression. */
const literal = (v: unknown): number | null => parseLiteral(String(v ?? "0 deg"));

function planeOf(on: Ref, input: FrameInput, origin: unknown): SketchFrame | null {
  const { kind, name } = refTarget(on);
  if (kind === "face") {
    // The middle of a face is the kernel's to say.
    const face = origin === "center" ? null : flatFace(input.bodies, name);
    return face === null ? null : facing(face.normal.clone().multiplyScalar(face.normal.dot(face.at)), face.normal);
  }
  if (kind === "frame") {
    const f = input.doc.frames?.[name];
    return name === "origin" ? BUILT_IN["xy"]! : f === undefined ? null : frame(f.origin_mm as unknown as V3, f.x as unknown as V3, f.z as unknown as V3);
  }
  if (BUILT_IN[name] !== undefined) return BUILT_IN[name];
  const plane = input.doc.features.find((f) => f.id === name);
  const fields = (plane?.fields ?? {}) as Values;
  if (plane?.kind !== "plane" || fields["by"] !== "offset") return null;
  const base = planeOf(fields["base"] as Ref, input, "center");
  const offset = literal(fields["offset"]);
  const by = plane.resolved?.["/offset"] ?? (offset === null ? null : offset * 1000);
  if (base === null || by === null) return null;
  const moved = { ...base, origin: base.origin.clone().addScaledVector(base.z, by) };
  return fields["flip"] === true ? flipped(moved) : moved;
}

const flipped = (f: SketchFrame): SketchFrame => frame(f.origin, f.x.clone().negate(), f.z.clone().negate());

/** `resolved` is what the sketch's expressions come to, by the field's pointer. */
export function frameOf(fields: SketchFields, input: FrameInput, resolved: Readonly<Record<string, number | undefined>> = {}): SketchFrame | null {
  const plane = planeOf(fields.on, input, fields["origin"]);
  const turn = resolved["/turn"] === undefined ? literal(fields["turn"]) : (resolved["/turn"] * Math.PI) / 180;
  if (plane === null || turn === null) return null;
  const f = fields["flip"] === true ? flipped(plane) : plane;
  return turn === 0 ? f : frame(f.origin, f.x.clone().applyAxisAngle(f.z, turn), f.z);
}

/** The sheet of a sketch whose place on the part is not known. */
export const SHEET: SketchFrame = BUILT_IN["xy"]!;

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
