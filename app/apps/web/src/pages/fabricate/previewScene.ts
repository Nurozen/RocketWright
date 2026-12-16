/**
 * The 3D preview's scene (R7.4, mockups 04, 05 and 08; deviation 20): the
 * solids `export.preview` returns, the same ones the export writes, drawn in
 * millimetres and in the request's placement, with their own pose and
 * framing rather than the assembly viewport's.
 *
 * - The solids sit in the file's frame (+Z up) under one rotation to the
 *   three.js Y-up world, so a solid's geometry bounds are the file's
 *   coordinates (`solidBounds`, the bounding-box probe).
 * - Several files in `print` placement each stand centred on their own
 *   origin; drawn as they are they would overlap, so files (never the solids
 *   inside one 3MF) are laid side by side for viewing. A file's own frame is
 *   unchanged: the probe reads bounds before that layout offset.
 * - Everything that is not exported is `decor`: the printer bed of the dry
 *   run's size (`print`), the origin marker (`design`) and the dimension
 *   lines. Decor never counts in bounds or framing.
 * - Section cuts the solids (never the decor) with one plane; back faces
 *   show where the cut opens a wall.
 *
 * No number shown comes from here: sizes on the dimension lines are the dry
 * run's `ExportOut.solids[].size_mm`; this places the lines only.
 */
import type { ExportPreviewSolid } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { previewSolidGeometry } from "../../render/meshGeometry.ts";

export type Vec3 = [number, number, number];

/** The part material: the light, slightly warm grey of the row thumbnails (`solidThumbs.ts`). */
export const PART_COLOR = 0xd4d1ca;
/** Inside of a cut wall (Section): the app's dark teal, so the cut reads as a cut. */
export const CUT_COLOR = 0x2f5f5a;
/** Bed plate and its grid (the viewport floor's charcoal, a teal cast). */
export const BED_COLOR = 0x34403f;
export const BED_GRID_MINOR = 0x46524f;
export const BED_GRID_MAJOR = 0x56645f;
/** Gap between files laid out on the bed (mm), as the 3MF writer leaves between solids. */
export const FILE_GAP_MM = 10;
/** Bed slab thickness (mm), below z = 0. */
export const BED_DEPTH_MM = 3;
/** The plate's top sits this far below z = 0 (mm) so a part's base does not fight it for depth. */
const BED_DROP_MM = 0.05;

/** File frame (+Z up) to three.js Y-up: (x, y, z) -> (x, z, -y). */
export const FILE_TO_WORLD = new THREE.Matrix4().makeRotationX(-Math.PI / 2);

export interface PreviewFileIn {
  /** Solid names the file holds (`ExportOut.files[].solids`). */
  solids: readonly string[];
}

export interface PreviewSceneIn {
  solids: readonly ExportPreviewSolid[];
  placement: "print" | "design";
  /** Files and the solids each holds, from the dry run; without them every solid is its own file. */
  files?: readonly PreviewFileIn[] | undefined;
  /** The dry run's bed (`ExportOut.options.bed_mm`); null draws no bed. */
  bedMm: readonly number[] | null;
  /** Draw dimension lines round the shown file when there is one (default true). */
  dimensions?: boolean | undefined;
}

export interface PreviewSolid {
  name: string;
  mesh: THREE.Mesh;
  /** Where the solid's file was moved for viewing (file frame, mm); zero in `design` and for one file. */
  layout: Vec3;
}

export interface PreviewScene {
  /** The Y-up root: add it to a scene. */
  root: THREE.Group;
  /** File-frame group (+Z up) everything below hangs from. */
  frame: THREE.Group;
  /** The exported solids, under the section's clipping group. */
  parts: THREE.ClippingGroup;
  /** Bed, origin marker, dimension lines: drawn, never exported. */
  decor: THREE.Group;
  solids: PreviewSolid[];
  /** Union of the laid-out solids in the file frame (mm). */
  box: THREE.Box3;
  /** The bed's centre in the file frame (mm), when a bed is drawn. */
  bedCentre: Vec3 | null;
  /** The section plane (world): through the solids' middle along their length, the half toward the camera cut away. */
  section: THREE.Plane;
  /** The dimension lines drawn (file frame), for one shown file; empty otherwise. */
  dimensions: DimensionLine[];
  dispose(): void;
}

/** A box's corners as plain arrays. */
export interface Bounds {
  min: Vec3;
  max: Vec3;
}

/**
 * Offsets that lay `boxes` (each file's bounds, file frame) out in rows
 * along +X, `gap` apart, wrapping to a new row past `rowWidth`, the whole
 * arrangement centred on the origin in X and Y. One box stays where it is.
 * cite: n/a viewing layout, no physics
 */
export function layoutFiles(boxes: readonly Bounds[], rowWidth: number, gap = FILE_GAP_MM): Vec3[] {
  if (boxes.length <= 1) return boxes.map(() => [0, 0, 0]);
  const out: Vec3[] = [];
  let x = 0;
  let y = 0;
  let rowDepth = 0;
  let width = 0;
  for (const b of boxes) {
    const w = b.max[0] - b.min[0];
    const d = b.max[1] - b.min[1];
    if (x > 0 && x + w > rowWidth) {
      y -= rowDepth + gap;
      x = 0;
      rowDepth = 0;
    }
    // Box min to (x, y - d): rows run toward -Y (away from the iso camera's front).
    out.push([x - b.min[0], y - d - b.min[1], 0]);
    x += w + gap;
    width = Math.max(width, x - gap);
    rowDepth = Math.max(rowDepth, d);
  }
  const depth = -(y - rowDepth);
  return out.map(([ox, oy, oz]) => [ox - width / 2, oy + depth / 2, oz]);
}

/** Groups solid names into files, in the dry run's order; names it does not list are files of their own. */
export function filesOf(solids: readonly ExportPreviewSolid[], files: readonly PreviewFileIn[] | undefined): string[][] {
  const known = new Set(solids.map((s) => s.name));
  const out: string[][] = [];
  const seen = new Set<string>();
  for (const f of files ?? []) {
    const names = f.solids.filter((n) => known.has(n) && !seen.has(n));
    names.forEach((n) => seen.add(n));
    if (names.length > 0) out.push(names);
  }
  for (const s of solids) if (!seen.has(s.name)) out.push([s.name]);
  return out;
}

function unionBounds(list: readonly Bounds[]): Bounds {
  const min: Vec3 = [Infinity, Infinity, Infinity];
  const max: Vec3 = [-Infinity, -Infinity, -Infinity];
  for (const b of list)
    for (let k = 0; k < 3; k++) {
      min[k] = Math.min(min[k]!, b.min[k]!);
      max[k] = Math.max(max[k]!, b.max[k]!);
    }
  return { min, max };
}

/** At most this many grid lines run across the bed along each axis, whatever its size, so a huge bed cannot flood the scene. */
export const BED_GRID_MAX_LINES = 120;

/**
 * The grid's spacing for a bed `span` mm across (its longer side): 10 mm,
 * or 50, 250, ... mm when 10 would draw more than `BED_GRID_MAX_LINES` lines,
 * so a bed of any size the engine accepts (it takes every finite positive
 * length) draws a bounded grid. Every fifth line is a major one.
 */
export function bedGridStep(span: number): number {
  let step = 10;
  while (span / step > BED_GRID_MAX_LINES && Number.isFinite(step)) step *= 5;
  return step;
}

/** The printer bed: a slab with its top just under z = 0, a grid (`bedGridStep`) with every fifth line major, `centre` its middle (file frame). */
export function bedMesh(bedMm: readonly number[], centre: Vec3): THREE.Group {
  const w = bedMm[0] ?? 0;
  const d = bedMm[1] ?? 0;
  const g = new THREE.Group();
  g.name = "rw-fab-bed";
  const slab = new THREE.Mesh(new THREE.BoxGeometry(w, d, BED_DEPTH_MM), new THREE.MeshStandardMaterial({ color: BED_COLOR, roughness: 0.85, metalness: 0 }));
  slab.position.set(centre[0], centre[1], -BED_DROP_MM - BED_DEPTH_MM / 2);
  slab.receiveShadow = true;
  slab.name = "rw-fab-bed-plate";
  g.add(slab);
  const minor: number[] = [];
  const major: number[] = [];
  const top = -BED_DROP_MM + 0.02;
  const x0 = centre[0] - w / 2;
  const y0 = centre[1] - d / 2;
  const step = bedGridStep(Math.max(w, d));
  for (let i = 1; i <= BED_GRID_MAX_LINES && i * step < w - 1e-6; i++) (i % 5 === 0 ? major : minor).push(x0 + i * step, y0, top, x0 + i * step, y0 + d, top);
  for (let j = 1; j <= BED_GRID_MAX_LINES && j * step < d - 1e-6; j++) (j % 5 === 0 ? major : minor).push(x0, y0 + j * step, top, x0 + w, y0 + j * step, top);
  for (const [pts, color] of [
    [minor, BED_GRID_MINOR],
    [major, BED_GRID_MAJOR],
  ] as const) {
    const lg = new THREE.BufferGeometry();
    lg.setAttribute("position", new THREE.Float32BufferAttribute(pts, 3));
    g.add(new THREE.LineSegments(lg, new THREE.LineBasicMaterial({ color })));
  }
  return g;
}

/** The design origin (the nose tip): a small axis triad, X red, Y green, Z blue, `len` long. */
export function originMarker(len: number): THREE.Group {
  const g = new THREE.Group();
  g.name = "rw-fab-origin";
  const axes: [Vec3, number][] = [
    [[1, 0, 0], 0xe5675b],
    [[0, 1, 0], 0x6cc070],
    [[0, 0, 1], 0x5b9be5],
  ];
  for (const [d, color] of axes) {
    const lg = new THREE.BufferGeometry();
    lg.setAttribute("position", new THREE.Float32BufferAttribute([0, 0, 0, d[0] * len, d[1] * len, d[2] * len], 3));
    const line = new THREE.Line(lg, new THREE.LineBasicMaterial({ color, depthTest: false }));
    line.renderOrder = 10;
    g.add(line);
  }
  const dot = new THREE.Mesh(new THREE.SphereGeometry(len * 0.06, 16, 12), new THREE.MeshBasicMaterial({ color: 0xf2f4f7, depthTest: false }));
  dot.renderOrder = 11;
  g.add(dot);
  return g;
}

/** One dimension: a line from `a` to `b` (file frame, mm) with short ticks, and where its label goes. */
export interface DimensionLine {
  axis: 0 | 1 | 2;
  a: Vec3;
  b: Vec3;
  /** Label anchor: the line's middle (file frame, mm). */
  mid: Vec3;
}

/**
 * Where the three dimension lines of a box go (file frame): X along the
 * front bottom edge, Y along the right bottom edge, Z up the left front
 * edge, each pushed `off` outward so it clears the part. The preview's
 * cameras look from +X, -Y and above, so these edges face them.
 * cite: n/a drawing layout, no physics
 */
export function dimensionLines(box: Bounds, off: number): DimensionLine[] {
  const { min, max } = box;
  const line = (axis: 0 | 1 | 2, a: Vec3, b: Vec3): DimensionLine => ({ axis, a, b, mid: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2, (a[2] + b[2]) / 2] });
  return [
    line(0, [min[0], min[1] - off, min[2]], [max[0], min[1] - off, min[2]]),
    line(1, [max[0] + off, min[1], min[2]], [max[0] + off, max[1], min[2]]),
    line(2, [min[0] - off, min[1] - off, min[2]], [min[0] - off, min[1] - off, max[2]]),
  ];
}

/** Dimension lines as one line set (with end ticks `tick` long), drawn over the part. */
export function dimensionMesh(lines: readonly DimensionLine[], tick: number, color = 0x7cc4bb): THREE.LineSegments {
  const pts: number[] = [];
  for (const l of lines) {
    pts.push(...l.a, ...l.b);
    // Ticks across the line, in the plane the box edge leaves free.
    const across: Vec3 = l.axis === 2 ? [tick, 0, 0] : [0, 0, tick];
    for (const p of [l.a, l.b]) pts.push(p[0] - across[0], p[1] - across[1], p[2] - across[2], p[0] + across[0], p[1] + across[1], p[2] + across[2]);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(pts, 3));
  const m = new THREE.LineSegments(g, new THREE.LineBasicMaterial({ color, depthTest: false }));
  m.renderOrder = 9;
  m.name = "rw-fab-dimensions";
  return m;
}

/** Builds the scene for one `export.preview` answer. Throws on a malformed mesh. */
export function buildPreviewScene(input: PreviewSceneIn): PreviewScene {
  const root = new THREE.Group();
  root.name = "rw-fab-preview";
  const frame = new THREE.Group();
  frame.matrixAutoUpdate = false;
  frame.matrix.copy(FILE_TO_WORLD);
  root.add(frame);
  const parts = new THREE.ClippingGroup();
  parts.name = "rw-fab-parts";
  // The section plane is set by the view; off until then.
  parts.enabled = false;
  frame.add(parts);
  const decor = new THREE.Group();
  decor.name = "rw-fab-decor";
  decor.userData["decor"] = true;
  frame.add(decor);

  const front = new THREE.MeshStandardMaterial({ color: PART_COLOR, roughness: 0.55, metalness: 0, side: THREE.FrontSide });
  const back = new THREE.MeshBasicMaterial({ color: CUT_COLOR, side: THREE.BackSide });
  const byName = new Map(input.solids.map((s) => [s.name, s]));
  const groups = filesOf(input.solids, input.files);
  const fileBoxes = groups.map((names) => unionBounds(names.map((n) => ({ min: [...byName.get(n)!.min_mm] as Vec3, max: [...byName.get(n)!.max_mm] as Vec3 }))));
  const rowWidth = input.bedMm?.[0] ?? Math.max(...fileBoxes.map((b) => b.max[0] - b.min[0]), 1) * 4;
  const offsets: Vec3[] = input.placement === "print" ? layoutFiles(fileBoxes, rowWidth) : groups.map(() => [0, 0, 0]);

  const solids: PreviewSolid[] = [];
  const geometries: THREE.BufferGeometry[] = [];
  groups.forEach((names, i) => {
    const layout = offsets[i]!;
    for (const name of names) {
      const geometry = previewSolidGeometry(byName.get(name)!);
      geometries.push(geometry);
      const mesh = new THREE.Mesh(geometry, front);
      mesh.name = name;
      mesh.position.set(...layout);
      mesh.castShadow = true;
      mesh.receiveShadow = true;
      // The inside of the walls, seen only where the section opens them.
      const inside = new THREE.Mesh(geometry, back);
      inside.name = `${name}:inside`;
      mesh.add(inside);
      parts.add(mesh);
      solids.push({ name, mesh, layout });
    }
  });

  const laid = unionBounds(solids.map((s) => ({ min: [0, 1, 2].map((k) => byName.get(s.name)!.min_mm[k]! + s.layout[k]!) as Vec3, max: [0, 1, 2].map((k) => byName.get(s.name)!.max_mm[k]! + s.layout[k]!) as Vec3 })));
  const box = solids.length === 0 ? new THREE.Box3(new THREE.Vector3(), new THREE.Vector3()) : new THREE.Box3(new THREE.Vector3(...laid.min), new THREE.Vector3(...laid.max));

  let bedCentre: Vec3 | null = null;
  if (input.placement === "print" && input.bedMm !== null && (input.bedMm[0] ?? 0) > 0 && (input.bedMm[1] ?? 0) > 0) {
    const c = box.getCenter(new THREE.Vector3());
    bedCentre = [c.x, c.y, 0];
    decor.add(bedMesh(input.bedMm, bedCentre));
  }
  if (input.placement === "design") {
    const size = box.getSize(new THREE.Vector3());
    decor.add(originMarker(Math.max(8, 0.14 * Math.max(size.x, size.y, size.z))));
  }

  let dimensions: DimensionLine[] = [];
  if (input.dimensions !== false && groups.length === 1 && !box.isEmpty()) {
    const size = box.getSize(new THREE.Vector3());
    const big = Math.max(size.x, size.y, size.z);
    dimensions = dimensionLines({ min: [box.min.x, box.min.y, box.min.z], max: [box.max.x, box.max.y, box.max.z] }, big * 0.08);
    decor.add(dimensionMesh(dimensions, big * 0.02));
  }

  // Lengthwise through the middle of the solids, facing the cameras (world z = -file y): the near half goes, the walls show in profile.
  const cz = box.isEmpty() ? 0 : -(box.min.y + box.max.y) / 2;
  const section = new THREE.Plane(new THREE.Vector3(0, 0, -1), cz);

  return {
    root,
    frame,
    parts,
    decor,
    solids,
    box,
    bedCentre,
    section,
    dimensions,
    dispose() {
      for (const g of geometries) g.dispose();
      front.dispose();
      back.dispose();
      decor.traverse((o) => {
        if (o instanceof THREE.Mesh || o instanceof THREE.Line) {
          o.geometry.dispose();
          (o.material as THREE.Material).dispose();
        }
      });
    },
  };
}

/** Each solid's bounds in its file's frame (mm), from the drawn geometry: the bounding-box probe. */
export function solidBounds(scene: PreviewScene): Record<string, Bounds> {
  const out: Record<string, Bounds> = {};
  for (const s of scene.solids) {
    const b = s.mesh.geometry.boundingBox;
    if (b === null) continue;
    out[s.name] = { min: [b.min.x, b.min.y, b.min.z], max: [b.max.x, b.max.y, b.max.z] };
  }
  return out;
}

/** Union of the drawn solids in the world (Y-up), decor left out: what the camera frames. */
export function partsWorldBox(scene: PreviewScene): THREE.Box3 {
  scene.root.updateMatrixWorld(true);
  const box = new THREE.Box3();
  for (const s of scene.solids) box.expandByObject(s.mesh, false);
  return box;
}
