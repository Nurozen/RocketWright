/**
 * The faces of the rocket's own components: what the session calls each, where
 * a part mounted on it goes, and the mesh that says which one is under a point.
 * The rocket that is drawn has no names, so a point of it is looked up here.
 */
import type { PartMeshFile, schema } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { RpcCallError, type RpcLike } from "../state/rpc.ts";
import { loadPartMesh, type KernelMeshDeps } from "./kernel-source.ts";
import { axes, framesOf } from "./mates.ts";
import type { EvalComponent } from "./part-shapes.ts";

export interface FaceSet {
  faces: readonly schema.ComponentFace[];
  /** In the rocket's axes, mm; null when there is none to pick on. */
  mesh: PartMeshFile | null;
  /** Where the faces are as the preview core takes it: in SI, and in the component's own axes, unlike a face's `frame`. */
  measured: readonly schema.LockedFace[];
}

export interface ComponentFaces {
  /**
   * The faces of a component of the rocket that has `modelHash`. Null for one
   * that has none, or when nothing can say. What was asked for last is fetched
   * first, and asking again is asking last. An answer is kept; what did not
   * come this time is fetched anew the next.
   */
  read(component: string, modelHash: string): Promise<FaceSet | null>;
}

/** One rocket's components and then some: the last rocket's are asked for again after an undo. */
const KEPT = 64;

/** The session has looked at the component and it has no faces: a shock cord, a parachute. Any other failure is of the moment. */
const hasNone = (e: unknown): boolean => e instanceof RpcCallError && (e.api?.code === "invalid_input" || e.api?.code === "not_found");

/** What was fetched stays while the rocket is the same: a change of one component can move and cut others. */
export function projectComponentFaces(client: Pick<RpcLike, "call">, projectId: string, httpBase: string, deps: KernelMeshDeps): ComponentFaces {
  const kept = new Map<string, Promise<FaceSet | null>>();
  // One at a time: each keeps the CAD worker busy, which also compares the shapes of what is being placed.
  const waiting: { key: string; start(): Promise<unknown> }[] = [];
  let busy = false;
  const next = (): void => {
    const one = busy ? undefined : waiting.pop();
    if (one === undefined) return;
    busy = true;
    void one.start().finally(() => {
      busy = false;
      next();
    });
  };
  /** `whole`: with the mesh, where the session has one. */
  const ask = async (component: string): Promise<{ set: FaceSet | null; whole: boolean }> => {
    const look = () => client.call("component.faces", { projectId, component });
    const out = await look();
    const mesh = out.mesh == null ? null : await loadPartMesh(httpBase, projectId, out.mesh.key, deps, look);
    return { set: out.faces.length === 0 ? null : { faces: out.faces, mesh, measured: out.measured ?? [] }, whole: out.mesh == null || mesh !== null };
  };
  return {
    read(component, modelHash) {
      const key = `${modelHash}:${component}`;
      const had = kept.get(key);
      if (had !== undefined) {
        const i = waiting.findIndex((w) => w.key === key);
        if (i >= 0) waiting.push(...waiting.splice(i, 1));
        return had;
      }
      const got = new Promise<FaceSet | null>((done) => {
        const end = (set: FaceSet | null, keep: boolean): void => {
          if (!keep && kept.get(key) === got) kept.delete(key);
          done(set);
        };
        // Without them, what the frames say is all there is.
        waiting.push({ key, start: () => ask(component).then(({ set, whole }) => end(set, whole), (e: unknown) => end(null, hasNone(e))) });
      });
      kept.set(key, got);
      next();
      while (kept.size > KEPT) kept.delete(kept.keys().next().value!);
      return got;
    },
  };
}

/** How far the drawn surface may be from the mesh of the faces (mm): each is made of flats of its own. */
const NEAR = 1.5;
/** What a wrong direction counts for, in mm: at a corner two faces are equally near. */
const TURNED = 4;

const a = new THREE.Vector3();
const b = new THREE.Vector3();
const c = new THREE.Vector3();
const n = new THREE.Vector3();
const near = new THREE.Vector3();
const triangle = new THREE.Triangle();

/** Which of its faces `point` lies on; both in the body frame, in metres. Null where the mesh has none there, or one it cannot tell from another. */
export function faceUnder(mesh: PartMeshFile, point: THREE.Vector3, normal: THREE.Vector3): number | null {
  const p = point.clone().multiplyScalar(1000);
  const at = mesh.positions as unknown as number[];
  let best = Infinity;
  let found: number | null = null;
  mesh.faces.forEach((f, i) => {
    for (let t = 3 * f.firstTriangle; t < 3 * (f.firstTriangle + f.triangleCount); t += 3) {
      a.fromArray(at, 3 * mesh.triangles[t]!);
      b.fromArray(at, 3 * mesh.triangles[t + 1]!);
      c.fromArray(at, 3 * mesh.triangles[t + 2]!);
      triangle.set(a, b, c).getNormal(n);
      const wrong = TURNED * (1 - n.dot(normal));
      // The plane is nearer than the triangle, and quick to ask about.
      if (wrong + Math.abs(n.dot(near.subVectors(p, a))) >= best) continue;
      const away = triangle.closestPointToPoint(p, near).distanceTo(p);
      if (away > NEAR || away + wrong >= best) continue;
      best = away + wrong;
      found = i;
    }
  });
  return found;
}

/** Where a part mounted on `face` goes, in the body frame (m). */
export function faceFrame(face: schema.ComponentFace): THREE.Matrix4 | null {
  if (face.frame == null) return null;
  const { origin_mm, x, z } = face.frame;
  return axes(origin_mm.map((v) => v / 1000), x, z);
}

/** Nothing anybody could see (m). */
const SAME = 1e-6;

/**
 * The frame of `c` that puts a part where `face` does, which is then the
 * shorter way to say it: the wall of a tube always, and a flat end for a part
 * that goes by its own end or middle (`along`). The frame there is that of the
 * rocket, along which such a part lies; the face's own looks out of it, which
 * is what a part's mate frame is set against.
 */
export function frameOfFace(c: EvalComponent, face: schema.ComponentFace, along: boolean): string | null {
  const at = faceFrame(face);
  const frame = framesOf(c).find((f) => f.frame === face.name);
  if (at === null || frame === undefined) return null;
  const [p, q] = [at, frame.at].map((m) => new THREE.Vector3().setFromMatrixPosition(m)) as [THREE.Vector3, THREE.Vector3];
  if (p.distanceTo(q) > SAME) return null;
  const end = Math.abs(at.elements[8]!) > 0.999;
  return end ? (along ? face.name : null) : face.name;
}

/** The corners of a face's triangles, three numbers each, in the body frame (m). */
export function faceCorners(mesh: PartMeshFile, index: number): Float32Array {
  const f = mesh.faces[index]!;
  const out = new Float32Array(9 * f.triangleCount);
  for (let i = 0; i < 3 * f.triangleCount; i++) for (let k = 0; k < 3; k++) out[3 * i + k] = mesh.positions[3 * mesh.triangles[3 * f.firstTriangle + i]! + k]! / 1000;
  return out;
}

const WORDS: Record<string, string> = { outer: "outer surface", bore: "inner bore", inner: "inner surface", fore: "fore face", aft: "aft face", flat_a: "side A", flat_b: "side B" };

/** `aft bore`, `side A of copy 2`: a face by its lasting name, which says more to a person than it looks. */
export function faceWords(name: string): string {
  const [, own = name, copy] = /^(.*?)(?:\.(\d+))?$/.exec(name) ?? [];
  const words = WORDS[own] ?? own.replaceAll("_", " ");
  return copy === undefined ? words : `${words} of copy ${copy}`;
}
