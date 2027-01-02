/**
 * What the pointer is over on a custom part: its faces, edges and corners, as
 * the CAD worker's mesh file lists them. Pure: a camera goes in as one matrix
 * and lengths are the part's own millimetres, so it is tested without a page.
 *
 * Faces are found with a ray. Edges and corners have no width, so they are
 * found by how near they are on screen, and a face beside them loses to them.
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { topoKey, type Topo, type TopoKind } from "./topo.ts";

export interface TopoBody {
  body: string;
  mesh: PartMeshFile;
}

export interface PickCamera {
  /** From the part's coordinates to clip space. */
  clip: THREE.Matrix4;
  /** Where the camera stands, in the part's coordinates. */
  eye: THREE.Vector3;
  /** Without perspective: the one way it looks, in the part's coordinates. Every ray goes that way, from a plane through `eye`. */
  way?: THREE.Vector3;
  /** The canvas, in CSS pixels. */
  w: number;
  h: number;
}

export type PickFilter = "any" | TopoKind;

export interface PickOptions {
  filter?: PickFilter;
  /** Only these, whatever the filter says: what a field takes. */
  kinds?: readonly TopoKind[] | undefined;
  /** What is on the plane's negative side is cut away. */
  section?: THREE.Plane | null;
}

export interface Hit {
  topo: Topo;
  /** Where the pointer meets it, in the part's coordinates. */
  point: THREE.Vector3;
  /** Along the view, from the camera. */
  depth: number;
  /** Nothing is in front of it. */
  visible: boolean;
}

/** How near the pointer has to be, in CSS pixels. */
const EDGE_PX = 5;
const VERTEX_PX = 7;

const EPS = 1e-9;

interface BodyIndex extends TopoBody {
  sphere: THREE.Sphere;
  /** The face of each triangle. */
  faceOf: Uint32Array;
  /** A ball around each run of `RUN` triangles, so a ray looks into few of them. */
  runs: readonly THREE.Sphere[];
}

/** Neighbours in the file are near each other on the part. */
const RUN = 48;

function runsOf(mesh: PartMeshFile): THREE.Sphere[] {
  const v = new THREE.Vector3();
  const box = new THREE.Box3();
  const at = (i: number): THREE.Vector3 => v.fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[i]!);
  const out: THREE.Sphere[] = [];
  for (let from = 0; from < mesh.triangles.length; from += 3 * RUN) {
    box.makeEmpty();
    const to = Math.min(mesh.triangles.length, from + 3 * RUN);
    for (let i = from; i < to; i++) box.expandByPoint(at(i));
    const ball = new THREE.Sphere(box.getCenter(new THREE.Vector3()), 0);
    for (let i = from; i < to; i++) ball.radius = Math.max(ball.radius, ball.center.distanceTo(at(i)));
    out.push(ball);
  }
  return out;
}

export interface TopoIndex {
  bodies: readonly BodyIndex[];
  /** The part's size, for tolerances. */
  size: number;
}

export function buildTopoIndex(bodies: readonly TopoBody[]): TopoIndex {
  const all = new THREE.Box3();
  const out = bodies.map(({ body, mesh }): BodyIndex => {
    const box = new THREE.Box3().setFromArray(mesh.positions as unknown as number[]);
    all.union(box);
    const faceOf = new Uint32Array(mesh.triangles.length / 3);
    mesh.faces.forEach((f, i) => faceOf.fill(i, f.firstTriangle, f.firstTriangle + f.triangleCount));
    return { body, mesh, sphere: box.isEmpty() ? new THREE.Sphere() : box.getBoundingSphere(new THREE.Sphere()), faceOf, runs: runsOf(mesh) };
  });
  return { bodies: out, size: all.isEmpty() ? 1 : all.getSize(new THREE.Vector3()).length() };
}

/** Everything of one kind on the part, in the files' order. */
export function topoOf(index: TopoIndex, kind: TopoKind): Topo[] {
  return index.bodies.flatMap(({ body, mesh }): Topo[] => {
    if (kind === "body") return [{ kind, body, index: 0, name: body }];
    const list: readonly { name: string }[] = kind === "face" ? mesh.faces : kind === "edge" ? mesh.edges : mesh.vertices;
    return list.map((x, i) => ({ kind, body, index: i, name: x.name }));
  });
}

/** The camera a renderer draws the part with; `frame` takes the part's coordinates to the world. */
export function pickCamera(camera: THREE.PerspectiveCamera | THREE.OrthographicCamera, frame: THREE.Matrix4, size: { w: number; h: number }): PickCamera {
  const clip = new THREE.Matrix4().multiplyMatrices(camera.projectionMatrix, camera.matrixWorldInverse).multiply(frame);
  const back = frame.clone().invert();
  const way = camera instanceof THREE.OrthographicCamera ? { way: camera.getWorldDirection(new THREE.Vector3()).transformDirection(back) } : {};
  return { clip, eye: camera.position.clone().applyMatrix4(back), ...way, ...size };
}

interface Screen {
  x: number;
  y: number;
  /** Clip w: the distance along the view; at or below 0 it is behind the camera. */
  w: number;
}

function toScreen(c: PickCamera, x: number, y: number, z: number): Screen {
  const e = c.clip.elements;
  const w = e[3]! * x + e[7]! * y + e[11]! * z + e[15]!;
  const k = w > EPS ? 1 / w : 0;
  return {
    x: (((e[0]! * x + e[4]! * y + e[8]! * z + e[12]!) * k + 1) / 2) * c.w,
    y: ((1 - (e[1]! * x + e[5]! * y + e[9]! * z + e[13]!) * k) / 2) * c.h,
    w,
  };
}

/** Where a point of the part is on the canvas; null when it is behind the camera. */
export function project(c: PickCamera, p: THREE.Vector3 | readonly [number, number, number]): { x: number; y: number } | null {
  const s = p instanceof THREE.Vector3 ? toScreen(c, p.x, p.y, p.z) : toScreen(c, ...p);
  return s.w > EPS ? { x: s.x, y: s.y } : null;
}

/** The ray under a point of the canvas. */
export function pointerRay(c: PickCamera, x: number, y: number): THREE.Ray {
  return rayTo(c, new THREE.Vector3((2 * x) / c.w - 1, 1 - (2 * y) / c.h, 0.5).applyMatrix4(c.clip.clone().invert()));
}

/** How far a place is from the camera, along the ray to it. */
export const farFrom = (c: PickCamera, p: THREE.Vector3): number => (c.way === undefined ? p.distanceTo(c.eye) : p.clone().sub(c.eye).dot(c.way));

/** The ray that meets a place. */
function rayTo(c: PickCamera, p: THREE.Vector3): THREE.Ray {
  if (c.way !== undefined) return new THREE.Ray(p.clone().addScaledVector(c.way, -farFrom(c, p)), c.way.clone());
  return new THREE.Ray(c.eye.clone(), p.clone().sub(c.eye).normalize());
}

interface RayHit {
  body: number;
  face: number;
  t: number;
  /** It meets the outside of the face. */
  front: boolean;
}

/** Every face the ray meets, in either direction, nearest first. */
function rayHits(index: TopoIndex, ray: THREE.Ray, section: THREE.Plane | null): RayHit[] {
  const { origin: o, direction: d } = ray;
  const hits: RayHit[] = [];
  index.bodies.forEach((b, body) => {
    if (!ray.intersectsSphere(b.sphere)) return;
    const { positions: p, triangles } = b.mesh;
    for (let i = 0; i < triangles.length; i += 3) {
      if (i % (3 * RUN) === 0 && !ray.intersectsSphere(b.runs[i / (3 * RUN)]!)) {
        i += 3 * (RUN - 1);
        continue;
      }
      const a = 3 * triangles[i]!;
      const q = 3 * triangles[i + 1]!;
      const r = 3 * triangles[i + 2]!;
      const ax = p[a]!;
      const ay = p[a + 1]!;
      const az = p[a + 2]!;
      const e1x = p[q]! - ax;
      const e1y = p[q + 1]! - ay;
      const e1z = p[q + 2]! - az;
      const e2x = p[r]! - ax;
      const e2y = p[r + 1]! - ay;
      const e2z = p[r + 2]! - az;
      const hx = d.y * e2z - d.z * e2y;
      const hy = d.z * e2x - d.x * e2z;
      const hz = d.x * e2y - d.y * e2x;
      const det = e1x * hx + e1y * hy + e1z * hz;
      if (Math.abs(det) < 1e-14) continue;
      const inv = 1 / det;
      const sx = o.x - ax;
      const sy = o.y - ay;
      const sz = o.z - az;
      const u = inv * (sx * hx + sy * hy + sz * hz);
      // A hair of slack, so a ray along the seam of two triangles does not pass between them.
      if (u < -1e-7 || u > 1 + 1e-7) continue;
      const kx = sy * e1z - sz * e1y;
      const ky = sz * e1x - sx * e1z;
      const kz = sx * e1y - sy * e1x;
      const v = inv * (d.x * kx + d.y * ky + d.z * kz);
      if (v < -1e-7 || u + v > 1 + 1e-7) continue;
      const t = inv * (e2x * kx + e2y * ky + e2z * kz);
      if (t <= EPS) continue;
      if (section !== null && section.normal.x * (o.x + t * d.x) + section.normal.y * (o.y + t * d.y) + section.normal.z * (o.z + t * d.z) + section.constant < 0) continue;
      hits.push({ body, face: b.faceOf[i / 3]!, t, front: det > 0 });
    }
  });
  return hits.sort((x, y) => x.t - y.t);
}

/** How far the view goes before something stops it: the first face, or the cut through a solid. */
function stopsAt(hits: readonly RayHit[], ray: THREE.Ray, section: THREE.Plane | null): number {
  const first = hits[0];
  if (first === undefined) return Infinity;
  if (first.front || section === null) return first.t;
  // The inside of a face with nothing before it: the ray went in through the cut.
  return ray.distanceToPlane(section) ?? first.t;
}

const kept = (section: THREE.Plane | null, p: THREE.Vector3): boolean => section === null || section.distanceToPoint(p) >= -1e-6;

/** Nothing of the part is before `p` as the camera sees it. */
function inSight(index: TopoIndex, c: PickCamera, p: THREE.Vector3, section: THREE.Plane | null): boolean {
  const ray = rayTo(c, p);
  return stopsAt(rayHits(index, ray, section), ray, section) >= farFrom(c, p) - 1e-4 * index.size;
}

/**
 * What is under the pointer: first what can be seen there, a corner before an
 * edge before a face, then what is behind it, nearest first.
 */
export function pickAt(index: TopoIndex, c: PickCamera, x: number, y: number, options: PickOptions = {}): Hit[] {
  const section = options.section ?? null;
  const filter = options.filter ?? "any";
  const wants = (k: TopoKind): boolean => (filter === "any" || filter === k) && (options.kinds?.includes(k) ?? true);
  const ray = pointerRay(c, x, y);
  const hits = rayHits(index, ray, section);
  const stop = stopsAt(hits, ray, section);
  const slack = 1e-6 * index.size;

  const near: (Hit & { px: number })[] = [];
  index.bodies.forEach(({ body, mesh }) => {
    if (wants("vertex")) {
      mesh.vertices.forEach((v, i) => {
        const s = toScreen(c, ...v.position);
        const px = Math.hypot(s.x - x, s.y - y);
        if (s.w <= EPS || px > VERTEX_PX) return;
        const point = new THREE.Vector3(...v.position);
        if (kept(section, point)) near.push({ topo: { kind: "vertex", body, index: i, name: v.name }, point, depth: farFrom(c, point), visible: false, px });
      });
    }
    if (!wants("edge")) return;
    mesh.edges.forEach((e, i) => {
      let best: { px: number; point: THREE.Vector3 } | null = null;
      let from: Screen | null = null;
      for (let k = 0; k < e.points.length; k += 3) {
        const to = toScreen(c, e.points[k]!, e.points[k + 1]!, e.points[k + 2]!);
        if (from !== null && from.w > EPS && to.w > EPS) {
          const s = along(from, to, x, y);
          const px = Math.hypot(from.x + s * (to.x - from.x) - x, from.y + s * (to.y - from.y) - y);
          if (px <= EDGE_PX && (best === null || px < best.px)) {
            // Even steps on screen are not even steps on an edge that runs away from the viewer.
            const t = (s * from.w) / (to.w + s * (from.w - to.w));
            const point = new THREE.Vector3(e.points[k - 3]!, e.points[k - 2]!, e.points[k - 1]!).lerp(new THREE.Vector3(e.points[k]!, e.points[k + 1]!, e.points[k + 2]!), t);
            if (kept(section, point)) best = { px, point };
          }
        }
        from = to;
      }
      if (best !== null) near.push({ topo: { kind: "edge", body, index: i, name: e.name }, point: best.point, depth: farFrom(c, best.point), visible: false, px: best.px });
    });
  });
  for (const n of near) n.visible = inSight(index, c, n.point, section);

  const surfaces: Hit[] = [];
  const seen = new Set<string>();
  for (const h of hits) {
    const b = index.bodies[h.body]!;
    const point = ray.at(h.t, new THREE.Vector3());
    const add = (topo: Topo) => {
      const key = topoKey(topo);
      if (seen.has(key)) return;
      seen.add(key);
      surfaces.push({ topo, point, depth: h.t, visible: h.t <= stop + slack });
    };
    if (wants("face")) add({ kind: "face", body: b.body, index: h.face, name: b.mesh.faces[h.face]!.name });
    if (filter === "body") add({ kind: "body", body: b.body, index: 0, name: b.body });
  }

  const rank = { vertex: 0, edge: 1, face: 2, body: 3 } as const;
  const shown = [...near.filter((n) => n.visible).sort((a, b) => rank[a.topo.kind] - rank[b.topo.kind] || a.px - b.px || a.depth - b.depth), ...surfaces.filter((s) => s.visible)];
  const behind = [...near.filter((n) => !n.visible), ...surfaces.filter((s) => !s.visible)].sort((a, b) => a.depth - b.depth || rank[a.topo.kind] - rank[b.topo.kind]);
  // The pixel distance was only for the order.
  return [...shown, ...behind].map(({ topo, point, depth, visible }) => ({ topo, point, depth, visible }));
}

/** How far along the segment, 0 to 1, its nearest point to (x, y) is. */
function along(a: { x: number; y: number }, b: { x: number; y: number }, x: number, y: number): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const l = dx * dx + dy * dy;
  return l < EPS ? 0 : Math.min(1, Math.max(0, ((x - a.x) * dx + (y - a.y) * dy) / l));
}

export interface Rect {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** `inside`: only what the box holds whole. `touch`: also what it crosses. */
export type BoxMode = "inside" | "touch";

const within = (r: Rect, s: Screen): boolean => s.x >= r.x0 && s.x <= r.x1 && s.y >= r.y0 && s.y <= r.y1;

/** The segment and the box have a point in common (Liang and Barsky's clip). */
function crosses(r: Rect, a: Screen, b: Screen): boolean {
  let t0 = 0;
  let t1 = 1;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  for (const [p, q] of [
    [-dx, a.x - r.x0],
    [dx, r.x1 - a.x],
    [-dy, a.y - r.y0],
    [dy, r.y1 - a.y],
  ] as const) {
    if (p === 0) {
      if (q < 0) return false;
      continue;
    }
    const t = q / p;
    if (p < 0) t0 = Math.max(t0, t);
    else t1 = Math.min(t1, t);
    if (t0 > t1) return false;
  }
  return true;
}

function holds(a: Screen, b: Screen, c: Screen, x: number, y: number): boolean {
  const side = (p: Screen, q: Screen): number => (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x);
  const s = [side(a, b), side(b, c), side(c, a)];
  return s.every((v) => v >= 0) || s.every((v) => v <= 0);
}

/**
 * What a box drawn on the canvas takes: through the part, so what is behind
 * is taken as well. Whatever the section cut away is not.
 */
export function pickBox(index: TopoIndex, c: PickCamera, box: Rect, mode: BoxMode, options: PickOptions = {}): Topo[] {
  const section = options.section ?? null;
  const filter = options.filter ?? "any";
  const wants = (k: TopoKind): boolean => (filter === "any" || filter === k) && (options.kinds?.includes(k) ?? true);
  const r = { x0: Math.min(box.x0, box.x1), x1: Math.max(box.x0, box.x1), y0: Math.min(box.y0, box.y1), y1: Math.max(box.y0, box.y1) };
  const out: Topo[] = [];
  const v = new THREE.Vector3();
  for (const { body, mesh } of index.bodies) {
    const shown = (a: ArrayLike<number>, k: number): boolean => kept(section, v.set(a[k]!, a[k + 1]!, a[k + 2]!));
    const at = (a: ArrayLike<number>, k: number): Screen => toScreen(c, a[k]!, a[k + 1]!, a[k + 2]!);
    if (wants("face") || filter === "body") {
      const taken = mesh.faces.map((f) => {
        let any = false;
        let every = true;
        for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i += 3) {
          const k = [3 * mesh.triangles[i]!, 3 * mesh.triangles[i + 1]!, 3 * mesh.triangles[i + 2]!] as const;
          if (!k.some((n) => shown(mesh.positions, n))) continue;
          const [p, q, s] = k.map((n) => at(mesh.positions, n)) as [Screen, Screen, Screen];
          const front = p.w > EPS && q.w > EPS && s.w > EPS;
          if (mode === "inside") {
            any = true;
            every &&= front && within(r, p) && within(r, q) && within(r, s);
            if (!every) break;
          } else if (front && (crosses(r, p, q) || crosses(r, q, s) || crosses(r, s, p) || holds(p, q, s, r.x0, r.y0))) {
            any = true;
            break;
          }
        }
        return any && every;
      });
      if (filter === "body") {
        if (mode === "inside" ? taken.length > 0 && taken.every(Boolean) : taken.some(Boolean)) out.push({ kind: "body", body, index: 0, name: body });
        continue;
      }
      taken.forEach((yes, i) => yes && out.push({ kind: "face", body, index: i, name: mesh.faces[i]!.name }));
    }
    if (wants("edge")) {
      mesh.edges.forEach((e, i) => {
        let any = false;
        let every = true;
        for (let k = 3; k < e.points.length; k += 3) {
          if (!shown(e.points, k - 3) && !shown(e.points, k)) continue;
          const p = at(e.points, k - 3);
          const q = at(e.points, k);
          const front = p.w > EPS && q.w > EPS;
          if (mode === "inside") {
            any = true;
            every &&= front && within(r, p) && within(r, q);
          } else any ||= front && crosses(r, p, q);
        }
        if (any && every) out.push({ kind: "edge", body, index: i, name: e.name });
      });
    }
    if (wants("vertex")) {
      mesh.vertices.forEach((x, i) => {
        const s = toScreen(c, ...x.position);
        if (s.w > EPS && within(r, s) && kept(section, v.set(...x.position))) out.push({ kind: "vertex", body, index: i, name: x.name });
      });
    }
  }
  return out;
}

/**
 * The faces that meet at each edge and corner of a mesh. The file does not
 * say, and a face is not always divided at the points its edges are drawn
 * through, so an edge is taken to belong to the two faces it lies on.
 */
export interface Neighbours {
  edge(i: number): readonly number[];
  vertex(i: number): readonly number[];
}

/** A corner is on every face that comes this near (mm): the file's numbers are rounded. */
const CORNER_MM = 5e-3;
/** Points of an edge that are tried: its ends and some between. */
const TRIED = 7;

export function neighbours(mesh: PartMeshFile): Neighbours {
  const at = (i: number, v: THREE.Vector3): THREE.Vector3 => v.fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[i]!);
  const boxes = mesh.faces.map((f) => {
    const box = new THREE.Box3();
    const v = new THREE.Vector3();
    for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++) box.expandByPoint(at(i, v));
    return box;
  });
  const tri = new THREE.Triangle();
  const near = new THREE.Vector3();
  /** How far `p` is from the face, or Infinity once that is more than `limit`. */
  const distance = (face: number, p: THREE.Vector3, limit: number): number => {
    if (boxes[face]!.distanceToPoint(p) > limit) return Infinity;
    const f = mesh.faces[face]!;
    let best = Infinity;
    for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount) && best > 1e-6; i += 3) {
      at(i, tri.a);
      at(i + 1, tri.b);
      at(i + 2, tri.c);
      best = Math.min(best, tri.closestPointToPoint(p, near).distanceTo(p));
    }
    return best <= limit ? best : Infinity;
  };
  return {
    edge(i) {
      const p = mesh.edges[i]!.points;
      const n = p.length / 3;
      const points = Array.from({ length: Math.min(n, TRIED) }, (_, k) => new THREE.Vector3().fromArray(p as unknown as number[], 3 * Math.round((k * (n - 1)) / (Math.min(n, TRIED) - 1))));
      // A curved face is drawn with flat pieces, so its own edge stands off it a little.
      const limit = Math.max(CORNER_MM, 0.06 * new THREE.Box3().setFromPoints(points).getSize(near).length());
      const off = mesh.faces.map((_, face) => {
        let worst = 0;
        for (const x of points) {
          worst = Math.max(worst, distance(face, x, limit));
          if (worst === Infinity) break;
        }
        return { face, worst };
      });
      return off
        .filter((o) => o.worst < Infinity)
        .sort((a, b) => a.worst - b.worst)
        .slice(0, 2)
        .map((o) => o.face)
        .sort((a, b) => a - b);
    },
    vertex(i) {
      const p = new THREE.Vector3(...mesh.vertices[i]!.position);
      return mesh.faces.flatMap((_, face) => (distance(face, p, CORNER_MM) < Infinity ? [face] : []));
    },
  };
}

/** The way a flat face looks, out of the solid; null for one that is not flat. */
export function flatNormal(mesh: PartMeshFile, face: number): THREE.Vector3 | null {
  const f = mesh.faces[face];
  if (f === undefined || f.triangleCount === 0) return null;
  const n = (i: number) => new THREE.Vector3().fromArray(mesh.normals as unknown as number[], 3 * mesh.triangles[i]!);
  const first = n(3 * f.firstTriangle);
  for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++) if (n(i).dot(first) < 1 - 1e-6) return null;
  return first;
}

/** A middle point on the thing itself, and which way a face looks there (out of the solid). */
export function anchorOf(mesh: PartMeshFile, t: Topo): { point: THREE.Vector3; normal: THREE.Vector3 | null } | null {
  if (t.kind === "vertex") {
    const v = mesh.vertices[t.index];
    return v === undefined ? null : { point: new THREE.Vector3(...v.position), normal: null };
  }
  if (t.kind === "edge") {
    const e = mesh.edges[t.index];
    if (e === undefined) return null;
    const p = (k: number) => new THREE.Vector3(e.points[3 * k]!, e.points[3 * k + 1]!, e.points[3 * k + 2]!);
    const n = e.points.length / 3;
    // Between two points of a curve the drawn line leaves it; a point it is drawn through is on it.
    return { point: n === 2 ? p(0).lerp(p(1), 0.5) : p(Math.floor(n / 2)), normal: null };
  }
  const f = t.kind === "face" ? mesh.faces[t.index] : { firstTriangle: 0, triangleCount: mesh.triangles.length / 3 };
  if (f === undefined || f.triangleCount === 0) return null;
  // The middle of the largest triangle is on the face, where the middle of all of them may be in a hole.
  let best = { area: -1, point: new THREE.Vector3(), normal: new THREE.Vector3() };
  const tri = new THREE.Triangle();
  const at = (i: number, v: THREE.Vector3) => v.fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[i]!);
  for (let i = f.firstTriangle; i < f.firstTriangle + f.triangleCount; i++) {
    at(3 * i, tri.a);
    at(3 * i + 1, tri.b);
    at(3 * i + 2, tri.c);
    const area = tri.getArea();
    if (area > best.area) best = { area, point: tri.getMidpoint(new THREE.Vector3()), normal: tri.getNormal(new THREE.Vector3()) };
  }
  return { point: best.point, normal: best.normal };
}

/** This far from an edge a point is still on it (mm): a mesh edge is a chain of chords. */
const ON_EDGE_MM = 0.2;

/** The edge through a point of the part, by its lasting name. */
export const edgeAt = (bodies: readonly TopoBody[], at: readonly [number, number, number]): string | null => edgeOf(bodies, at)?.name ?? null;

/** The edge with a lasting name through a point of the part. */
export function edgeOf(bodies: readonly TopoBody[], at: readonly [number, number, number]): Topo | null {
  const p = new THREE.Vector3(...at);
  const line = new THREE.Line3();
  const near = new THREE.Vector3();
  let best: { topo: Topo; d: number } | null = null;
  for (const { body, mesh } of bodies)
    for (const [index, e] of mesh.edges.entries()) {
      if (e.name === "") continue;
      for (let i = 3; i < e.points.length; i += 3) {
        line.start.fromArray(e.points as unknown as number[], i - 3);
        line.end.fromArray(e.points as unknown as number[], i);
        const d = line.closestPointToPoint(p, true, near).distanceTo(p);
        if (d < (best?.d ?? ON_EDGE_MM)) best = { topo: { kind: "edge", body, index, name: e.name }, d };
      }
    }
  return best?.topo ?? null;
}
