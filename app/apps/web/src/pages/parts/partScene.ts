/**
 * What the Parts view draws: the bodies the CAD worker built, their edges, and
 * the section plane. It is a `PreviewScene`, so the renderer, the light and
 * the framing are those of the Fabricate preview; only the content differs.
 *
 * Coordinates are the part's own, in millimetres, under one rotation to the
 * Y-up world, as there.
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { CUT_COLOR, FILE_TO_WORLD, PART_COLOR, type PreviewScene, type PreviewSolid } from "../fabricate/previewScene.ts";
import type { SectionAxis, SectionState } from "./partsUi.ts";
import { buildTopoMarks, type TopoMarks } from "./topoMarks.ts";

export const EDGE_COLOR = 0x4a5256;
const PLANE_COLOR = 0x61b5ad;

export interface PartBodyMesh {
  /** The body's lasting name. */
  body: string;
  mesh: PartMeshFile;
}

const INDEX: Record<SectionAxis, 0 | 1 | 2> = { x: 0, y: 1, z: 2 };
/** The side kept before the person flips it: the half away from the isometric camera, which stands at +X, -Y and +Z. */
const KEEP: Record<SectionAxis, 1 | -1> = { x: -1, y: 1, z: -1 };

export interface PartScene extends PreviewScene {
  /** Moves the cut (mm along its axis, in the part's own coordinates). */
  cut(section: SectionState): void;
  /** What is hovered or picked. */
  readonly marks: TopoMarks;
  /** What the chosen feature made. */
  readonly made: TopoMarks;
}

/** How far the plane can go along `axis`: from one side of the part to the other. */
export function sectionRange(box: THREE.Box3, axis: SectionAxis): { min: number; max: number } {
  if (box.isEmpty()) return { min: 0, max: 0 };
  const k = INDEX[axis];
  return { min: box.min.getComponent(k), max: box.max.getComponent(k) };
}

/** Where the plane is: where the person put it, held inside the part, or its middle. */
export function sectionAt(box: THREE.Box3, s: Pick<SectionState, "axis" | "at">): number {
  const { min, max } = sectionRange(box, s.axis);
  return s.at === null ? (min + max) / 2 : Math.min(max, Math.max(min, s.at));
}

/** The plane in the part's own coordinates; what is on its negative side is cut away. */
export function sectionPlane(box: THREE.Box3, s: SectionState): THREE.Plane {
  const n = new THREE.Vector3();
  const keep = KEEP[s.axis] * (s.flip ? -1 : 1);
  n.setComponent(INDEX[s.axis], keep);
  return new THREE.Plane(n, -keep * sectionAt(box, s));
}

/** The outline of the cut, a little larger than the part, as four lines. */
function planeOutline(box: THREE.Box3, s: SectionState): number[] {
  const k = INDEX[s.axis];
  const [u, v] = ([0, 1, 2] as const).filter((i) => i !== k) as [0 | 1 | 2, 0 | 1 | 2];
  const size = box.getSize(new THREE.Vector3());
  const m = 0.04 * Math.max(size.x, size.y, size.z);
  const at = sectionAt(box, s);
  const corner = (a: number, b: number): number[] => {
    const p = [0, 0, 0];
    p[k] = at;
    p[u] = a;
    p[v] = b;
    return p;
  };
  const u0 = box.min.getComponent(u) - m;
  const u1 = box.max.getComponent(u) + m;
  const v0 = box.min.getComponent(v) - m;
  const v1 = box.max.getComponent(v) + m;
  const ring = [corner(u0, v0), corner(u1, v0), corner(u1, v1), corner(u0, v1)];
  return ring.flatMap((p, i) => [...p, ...ring[(i + 1) % 4]!]);
}

/** A color the document gives a body or a face; a later one wins. */
export interface PartLook {
  kind: "body" | "face";
  name: string;
  color: string;
}

/** The colors of the document's appearances. */
export function looksOf(appearances: readonly unknown[] | undefined): PartLook[] {
  return (appearances ?? []).flatMap((a) => {
    const { on, color } = a as { on?: Record<string, string>[]; color?: string };
    if (color === undefined) return [];
    return (on ?? []).flatMap((r): PartLook[] => (r["body"] !== undefined ? [{ kind: "body", name: r["body"], color }] : r["face"] !== undefined ? [{ kind: "face", name: r["face"], color }] : []));
  });
}

/** A color for each vertex of a body, or null when it has none of its own. A face shares no vertex with another. */
function vertexColors(body: string, file: PartMeshFile, looks: readonly PartLook[]): Float32Array | null {
  const faces = new Map(file.faces.map((f) => [f.name, f]));
  const own = looks.filter((l) => (l.kind === "body" ? l.name === body : faces.has(l.name)));
  if (own.length === 0) return null;
  const out = new Float32Array(file.positions.length);
  const color = new THREE.Color(PART_COLOR);
  const fill = (first: number, count: number): void => {
    for (let i = 3 * first; i < 3 * (first + count); i++) color.toArray(out as unknown as number[], 3 * file.triangles[i]!);
  };
  fill(0, file.triangles.length / 3);
  for (const l of own) {
    color.set(l.color);
    const f = l.kind === "body" ? { firstTriangle: 0, triangleCount: file.triangles.length / 3 } : faces.get(l.name)!;
    fill(f.firstTriangle, f.triangleCount);
  }
  return out;
}

/** `over` is what is picked when that is not what is drawn: the part as it was before the change on show. */
export function buildPartScene(bodies: readonly PartBodyMesh[], over: readonly PartBodyMesh[] = bodies, looks: readonly PartLook[] = []): PartScene {
  const root = new THREE.Group();
  root.name = "rw-part";
  const frame = new THREE.Group();
  frame.matrixAutoUpdate = false;
  frame.matrix.copy(FILE_TO_WORLD);
  root.add(frame);
  const parts = new THREE.ClippingGroup();
  parts.enabled = false;
  frame.add(parts);
  const decor = new THREE.Group();
  frame.add(decor);

  // Faces step back a little so an edge drawn on them is not lost in them; the inside comes forward, so a cut hides the edges behind it.
  const front = new THREE.MeshStandardMaterial({ color: PART_COLOR, roughness: 0.55, metalness: 0, side: THREE.FrontSide, polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 });
  const colored = front.clone();
  colored.color.set(0xffffff);
  colored.vertexColors = true;
  const back = new THREE.MeshBasicMaterial({ color: CUT_COLOR, side: THREE.BackSide, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 });
  const line = new THREE.LineBasicMaterial({ color: EDGE_COLOR });
  const outline = new THREE.LineBasicMaterial({ color: PLANE_COLOR });

  const solids: PreviewSolid[] = [];
  // Drawn only while a cut lets them be seen: at a whole part's outline they would show as a rim.
  const insides: THREE.Mesh[] = [];
  const geometries: THREE.BufferGeometry[] = [];
  const box = new THREE.Box3();
  for (const { body, mesh: file } of bodies) {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(file.positions, 3));
    geometry.setAttribute("normal", new THREE.BufferAttribute(file.normals, 3));
    geometry.setIndex(new THREE.BufferAttribute(file.triangles, 1));
    geometry.computeBoundingBox();
    geometries.push(geometry);
    box.union(geometry.boundingBox!);
    const colors = vertexColors(body, file, looks);
    if (colors !== null) geometry.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    const mesh = new THREE.Mesh(geometry, colors === null ? front : colored);
    mesh.name = body;
    mesh.castShadow = true;
    mesh.receiveShadow = true;
    const inside = new THREE.Mesh(geometry, back);
    insides.push(inside);
    mesh.add(inside);
    const segments: number[] = [];
    for (const e of file.edges)
      for (let i = 3; i < e.points.length; i += 3) for (let k = i - 3; k < i + 3; k++) segments.push(e.points[k]!);
    if (segments.length > 0) {
      const eg = new THREE.BufferGeometry();
      eg.setAttribute("position", new THREE.Float32BufferAttribute(segments, 3));
      geometries.push(eg);
      mesh.add(new THREE.LineSegments(eg, line));
    }
    parts.add(mesh);
    solids.push({ name: body, mesh, layout: [0, 0, 0] });
  }

  const outlineGeometry = new THREE.BufferGeometry();
  outlineGeometry.setAttribute("position", new THREE.Float32BufferAttribute(new Float32Array(24), 3));
  geometries.push(outlineGeometry);
  const cutLine = new THREE.LineSegments(outlineGeometry, outline);
  cutLine.visible = false;
  cutLine.frustumCulled = false;
  decor.add(cutLine);

  const section = new THREE.Plane(new THREE.Vector3(0, 0, -1), 0);
  const marks = buildTopoMarks(over);
  const made = over === bodies ? marks : buildTopoMarks(bodies);
  for (const m of new Set([marks, made])) {
    m.group.clippingPlanes = [section];
    frame.add(m.group);
  }
  return {
    marks,
    made,
    root,
    frame,
    parts,
    decor,
    solids,
    box,
    bedCentre: null,
    section,
    dimensions: [],
    cut(s) {
      // The renderer clips in the world.
      section.copy(sectionPlane(box, s)).applyMatrix4(FILE_TO_WORLD);
      for (const m of insides) m.visible = s.on;
      marks.group.enabled = s.on;
      made.group.enabled = s.on;
      cutLine.visible = s.on && !box.isEmpty();
      const at = outlineGeometry.getAttribute("position") as THREE.BufferAttribute;
      at.set(planeOutline(box, s));
      at.needsUpdate = true;
    },
    dispose() {
      marks.dispose();
      if (made !== marks) made.dispose();
      for (const g of geometries) g.dispose();
      for (const m of [front, colored, back, line, outline]) m.dispose();
    },
  };
}
