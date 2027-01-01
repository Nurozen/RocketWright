/**
 * What a custom part can be placed on, and which of it is under the pointer.
 *
 * The frames are the ones the model knows by name: two ends, the middle and
 * the axis of everything, the bore and the outside of what is round and of one
 * size, and the mate frames of another custom part. Where each lies is the
 * Session's own rule (`parts/mount.rs` in `rw-model`), since a mark that is
 * drawn elsewhere than the part lands would be a lie. A click on a surface is
 * read off the mesh that is drawn: its direction says which of those it is.
 */
import * as THREE from "three/webgpu";
import { copyMatrices } from "./placed-parts.ts";
import { placedPart, type EvalComponent } from "./part-shapes.ts";

export interface MateTarget {
  component: string;
  /** A frame by its name, or a face by its lasting one. */
  frame: string;
  /** Given for a face: it in words, as it was when it was picked. */
  face?: string;
}

export interface MateFrame extends MateTarget {
  /** The frame's own axes to the body frame (x aft, z up), on the first copy. */
  at: THREE.Matrix4;
}

/** Kinds with a round wall of one size all along, which can have a bore and an outside. */
const ROUND: ReadonlySet<string> = new Set(["body_tube", "coupler", "inner_tube", "centering_ring", "engine_block", "launch_lug", "bulkhead"]);

/** x aft, z away from the axis, for a point above it on +Y; and the same with z towards the axis. */
const OUTWARD = new THREE.Matrix4().set(1, 0, 0, 0, 0, 0, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1);
const INWARD = new THREE.Matrix4().set(1, 0, 0, 0, 0, 0, -1, 0, 0, 1, 0, 0, 0, 0, 0, 1);

const move = (x: number, y = 0, z = 0) => new THREE.Matrix4().makeTranslation(x, y, z);

/** From the axis of `c` to where each of its copies is. */
function copies(c: EvalComponent): THREE.Matrix4[] {
  const all = c.instances.length > 0 ? c.instances : [{ roll: 0, offset: [0, 0, 0] as const }];
  return all.map((i) => {
    const roll = new THREE.Matrix4().makeRotationX(c.roll + i.roll);
    const at = new THREE.Vector3(0, c.radial, 0).applyMatrix4(roll);
    return move(at.x + i.offset[0], at.y + i.offset[1], at.z + i.offset[2]).multiply(roll);
  });
}

const radius = (c: EvalComponent, side: "bore" | "outer"): number | null => {
  if (!ROUND.has(c.shape.type)) return null;
  const d = (c.shape as unknown as Record<string, unknown>)[side === "bore" ? "id" : "od"];
  return typeof d === "number" && d > 0 ? d / 2 : null;
};

/** The axes at `origin` with this z, and with x as near to that one as z allows. */
export function axes(origin: readonly number[], x: readonly number[], z: readonly number[]): THREE.Matrix4 {
  const vz = new THREE.Vector3().fromArray([...z]).normalize();
  const vx = new THREE.Vector3().fromArray([...x]);
  vx.addScaledVector(vz, -vx.dot(vz)).normalize();
  return new THREE.Matrix4().makeBasis(vx, new THREE.Vector3().crossVectors(vz, vx), vz).setPosition(new THREE.Vector3().fromArray([...origin]));
}

/** Every frame of `c` a part can be placed on, by name. */
export function framesOf(c: EvalComponent): MateFrame[] {
  const part = placedPart(c);
  const ends = (lo: number, hi: number, m: THREE.Matrix4): MateFrame[] =>
    ([["fore", lo], ["mid", (lo + hi) / 2], ["aft", hi], ["axis", lo]] as const).map(([frame, x]) => ({ component: c.id, frame, at: m.clone().multiply(move(x)) }));
  if (c.shape.type === "part") {
    // One that is not built has no size to place anything by.
    if (part?.solid == null) return [];
    const { min, max, frames = {} } = part.solid;
    const m = copyMatrices(c, part, { min, max })[0]!;
    return [...ends(min[0], max[0], m), ...Object.entries(frames).flatMap(([frame, f]) => (f === undefined ? [] : [{ component: c.id, frame, at: m.clone().multiply(axes(f.origin, f.x, f.z)) }]))];
  }
  const m = copies(c)[0]!;
  const walls = (["bore", "outer"] as const).flatMap((frame) => {
    const r = radius(c, frame);
    return r === null ? [] : [{ component: c.id, frame, at: m.clone().multiply(move(c.x_fore, r)).multiply(frame === "bore" ? INWARD : OUTWARD) }];
  });
  return [...ends(c.x_fore, c.x_aft, m), ...walls];
}

/** Which frame of `c` a surface of it means: `point` and `normal` are in the body frame. */
export function frameOfSurface(c: EvalComponent, point: THREE.Vector3, normal: THREE.Vector3): string | null {
  const frames = framesOf(c);
  if (frames.length === 0) return null;
  if (c.shape.type === "part") {
    // Its faces have no name a mount can hold to; the nearest frame of its own is what is meant.
    const from = (f: MateFrame) => new THREE.Vector3().setFromMatrixPosition(f.at).distanceTo(point);
    return frames.filter((f) => f.frame !== "axis").reduce((a, b) => (from(b) < from(a) ? b : a)).frame;
  }
  if (Math.abs(normal.x) > 0.7) return point.x < (c.x_fore + c.x_aft) / 2 ? "fore" : "aft";
  // Of several copies, the one whose axis is nearest.
  const local = copies(c)
    .map((m) => {
      const back = m.clone().invert();
      return { p: point.clone().applyMatrix4(back), n: normal.clone().transformDirection(back) };
    })
    .reduce((a, b) => (Math.hypot(b.p.y, b.p.z) < Math.hypot(a.p.y, a.p.z) ? b : a));
  const wall = local.p.y * local.n.y + local.p.z * local.n.z > 0 ? "outer" : "bore";
  return frames.some((f) => f.frame === wall) ? wall : "axis";
}

/** What the engine answers about a point of the canvas and a point of the rocket. */
export interface MateSight {
  /** The nearest surface under a canvas point, of a part not in `skip`, in the body frame. */
  surfaceAt(x: number, y: number, skip: ReadonlySet<string>): { id: string; point: THREE.Vector3; normal: THREE.Vector3; distance: number } | null;
  /** Where a point of `id` (body frame) is on the canvas and how far from the eye; null when the part is not on screen. */
  see(id: string, point: THREE.Vector3): { x: number; y: number; distance: number } | null;
}

/** How near a frame's origin takes the pointer, and how near its axis does (px). */
const SNAP = 13;
const ON_AXIS = 6;
/** What still counts as being on the surface and not behind it (m). */
const DEPTH_SLACK = 0.002;

/** Frames whose origin can be pointed at: the axis has its own test, along its length, and a wall is pointed at anywhere on it. */
const isPoint = (f: MateTarget) => f.frame !== "axis" && f.frame !== "bore" && f.frame !== "outer";

/** What a point of a typed component's surface is, by the faces the session lists; null when they are not known, or that one cannot be mounted on. */
export type FaceOf = (c: EvalComponent, point: THREE.Vector3, normal: THREE.Vector3) => MateTarget | null;

/**
 * What the pointer is on: the origin of a frame in sight nearby (of what is
 * under the pointer first, since two parts often end at one place), else the
 * axis where it can be seen, else the surface itself.
 */
export function mateUnder(sight: MateSight, x: number, y: number, components: readonly EvalComponent[], skip: ReadonlySet<string>, faceOf?: FaceOf): MateTarget | null {
  const hit = sight.surfaceAt(x, y, skip);
  const open = (d: number) => hit === null || d <= hit.distance + DEPTH_SLACK;
  let best: { target: MateTarget; score: number } | null = null;
  for (const c of components) {
    if (skip.has(c.id)) continue;
    for (const f of framesOf(c).filter(isPoint)) {
      const s = sight.see(c.id, new THREE.Vector3().setFromMatrixPosition(f.at));
      if (s === null || !open(s.distance)) continue;
      const away = Math.hypot(s.x - x, s.y - y);
      if (away > SNAP) continue;
      const score = away + (c.id === hit?.id ? 0 : SNAP);
      if (best === null || score < best.score) best = { target: { component: c.id, frame: f.frame }, score };
    }
  }
  if (best !== null) return best.target;
  if (hit === null) return null;
  const c = components.find((o) => o.id === hit.id);
  if (c === undefined) return null;
  if (c.shape.type !== "part") {
    const [a, b] = ["fore", "aft"].map((n) => framesOf(c).find((f) => f.frame === n)!).map((f) => sight.see(c.id, new THREE.Vector3().setFromMatrixPosition(f.at)));
    if (a != null && b != null) {
      const [dx, dy] = [b.x - a.x, b.y - a.y];
      const long = Math.hypot(dx, dy);
      const t = long < 1 ? 0 : ((x - a.x) * dx + (y - a.y) * dy) / (long * long);
      const off = long < 1 ? Infinity : Math.abs((x - a.x) * dy - (y - a.y) * dx) / long;
      if (t > 0 && t < 1 && off <= ON_AXIS && open(a.distance + t * (b.distance - a.distance))) return { component: c.id, frame: "axis" };
    }
  }
  const face = c.shape.type === "part" ? null : (faceOf?.(c, hit.point, hit.normal) ?? null);
  if (face !== null) return face;
  const frame = frameOfSurface(c, hit.point, hit.normal);
  return frame === null ? null : { component: c.id, frame };
}
