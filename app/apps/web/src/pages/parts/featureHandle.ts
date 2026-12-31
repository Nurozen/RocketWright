/**
 * Where a feature's size can be pulled in the view: the end of an extrusion or
 * a hole, the edge a round is on, the plane that stands off another. It goes
 * by what the form holds, so a kind of feature with such a size has a handle.
 * Null where the page cannot tell the direction; the size is typed there.
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import type { Units } from "../../state/index.ts";
import type { FeatureDialog } from "../../state/types.ts";
import { parseLiteral } from "../../ui/fields/units.ts";
import { anchorOf, flatNormal, neighbours } from "../../viewport/topoPick.ts";
import { quantity, refsOf, refTarget, shownFields, type FormField, type Ref } from "./featureForm.ts";
import type { PartDoc } from "./model.ts";
import type { PartBodyMesh } from "./partScene.ts";

export interface FeatureHandle {
  field: string;
  /** Before the value on the tag: `R` for a radius. */
  prefix: string;
  /** Where it is when the value is nothing (mm, the part's own axes). */
  origin: THREE.Vector3;
  dir: THREE.Vector3;
  /** How far along `dir` each millimetre of the value puts it. */
  rate: number;
  /** How much the value changes for each millimetre it is pulled. */
  pull: number;
  value: number;
  /** The value as its tag has it. */
  text: string;
  /** What the dialog holds, where another size is drawn: the handle goes by it while it is pulled. */
  typed: { value: number; text: string } | null;
  positive: boolean;
  /** An expression sets the size, so it is not pulled. */
  fixed: boolean;
  /** The plane being made, which nothing else in the view shows. */
  outline: THREE.Vector3[] | null;
}

export interface HandleIn {
  dialog: FeatureDialog;
  /** The dialog as it was filled in, where `dialog` has the size that is drawn. */
  typed?: FeatureDialog;
  doc: PartDoc;
  /** The part before the feature. */
  base: readonly PartBodyMesh[];
  /** The vertices of the faces the feature made, where it was built. */
  made: readonly THREE.Vector3[];
  units: Units;
}

interface Plane {
  origin: THREE.Vector3;
  normal: THREE.Vector3;
}

/** The sizes that are pulled, the likeliest first. */
const SIZES = ["distance", "depth", "radius", "offset", "thickness"];
const V = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);
const PLANES: Record<string, () => Plane> = {
  xy: () => ({ origin: V(0, 0, 0), normal: V(0, 0, 1) }),
  yz: () => ({ origin: V(0, 0, 0), normal: V(1, 0, 0) }),
  xz: () => ({ origin: V(0, 0, 0), normal: V(0, -1, 0) }),
};

const millimetres = (v: unknown, resolved: number | undefined, units: Units): number | null => {
  if (resolved !== undefined) return resolved;
  const q = quantity(String(v ?? ""), "length", units);
  const si = q === null ? null : parseLiteral(q);
  return si === null ? null : Number((si * 1000).toFixed(9));
};

function faceOf(bodies: readonly PartBodyMesh[], name: string): { mesh: PartMeshFile; body: string; index: number } | null {
  for (const { body, mesh } of bodies) {
    const index = mesh.faces.findIndex((f) => f.name === name);
    if (index !== -1) return { mesh, body, index };
  }
  return null;
}

/** The plane a reference is to, as far as the page can tell. */
function planeOf(ref: Ref | undefined, { doc, base, units }: HandleIn, depth = 0): Plane | null {
  if (ref === undefined || depth > 8) return null;
  const { kind, name } = refTarget(ref);
  if (kind === "frame" && name === "origin") return PLANES["xy"]!();
  if (kind === "face") {
    const f = faceOf(base, name);
    const normal = f === null ? null : flatNormal(f.mesh, f.index);
    const at = f === null ? null : anchorOf(f.mesh, { kind: "face", body: f.body, index: f.index, name });
    return normal === null || at === null ? null : { origin: at.point.clone(), normal: normal.clone() };
  }
  if (kind !== "plane") return null;
  if (PLANES[name] !== undefined) return PLANES[name]();
  const f = doc.features.find((x) => x.id === name);
  const fields = f?.fields ?? {};
  const flip = fields["flip"] === true ? -1 : 1;
  const on = planeOf((fields["by"] === "face" ? fields["face"] : fields["base"]) as Ref | undefined, { doc, base, units } as HandleIn, depth + 1);
  if (on === null) return null;
  const by = fields["by"] === "face" ? 0 : millimetres(fields["offset"], f?.resolved?.["/offset"], units);
  return by === null ? null : { origin: on.origin.addScaledVector(on.normal, by), normal: on.normal.multiplyScalar(flip) };
}

/** What the shape is drawn on: its sketch's plane. */
function drawnOn(input: HandleIn): Plane | null {
  const { dialog, doc } = input;
  const profiles = dialog.values["profiles"] as { sketch?: string } | undefined;
  const point = refsOf(dialog.values["points"]).map(refTarget).find((r) => r.kind === "sketch_point");
  const id = profiles?.sketch ?? point?.name.split("/")[0];
  const sketch = doc.features.find((f) => f.id === id);
  if (sketch?.kind !== "sketch") return null;
  const on = planeOf(sketch.fields?.["on"] as Ref | undefined, input);
  if (on !== null && sketch.fields?.["flip"] === true) on.normal.negate();
  return on;
}

function edgeAnchor(refs: readonly Ref[], base: readonly PartBodyMesh[]): { origin: THREE.Vector3; dir: THREE.Vector3 } | null {
  for (const r of refs.toReversed()) {
    const { kind, name } = refTarget(r);
    for (const { body, mesh } of base) {
      const near = neighbours(mesh);
      let index = kind === "edge" ? mesh.edges.findIndex((e) => e.name === name) : -1;
      if (kind === "face") {
        const face = mesh.faces.findIndex((f) => f.name === name);
        index = face === -1 ? -1 : mesh.edges.findIndex((_, i) => near.edge(i).includes(face));
      }
      if (index === -1) continue;
      const at = anchorOf(mesh, { kind: "edge", body, index, name });
      if (at === null) continue;
      const dir = V(0, 0, 0);
      for (const f of near.edge(index)) dir.sub(flatNormal(mesh, f) ?? V(0, 0, 0));
      if (dir.lengthSq() < 1e-6) dir.set(0, 0, -1);
      return { origin: at.point.clone(), dir: dir.normalize() };
    }
  }
  return null;
}

function boxOf(bodies: readonly PartBodyMesh[]): THREE.Box3 {
  const box = new THREE.Box3();
  const v = V(0, 0, 0);
  for (const { mesh } of bodies) for (let i = 0; i < mesh.positions.length; i += 3) box.expandByPoint(v.fromArray(mesh.positions as unknown as number[], i));
  return box.isEmpty() ? new THREE.Box3(V(-20, -20, 0), V(20, 20, 0)) : box;
}

export function featureHandle(input: HandleIn): FeatureHandle | null {
  const { dialog, doc, base, made, units } = input;
  const shown = shownFields(dialog.form, dialog.values);
  const sizes = shown.filter((f): f is FormField & { type: "quantity" } => f.type === "quantity" && f.dim === "length" && SIZES.includes(f.key));
  const size = sizes.toSorted((a, b) => SIZES.indexOf(a.key) - SIZES.indexOf(b.key))[0];
  if (size === undefined) return null;
  const typed = dialog.values[size.key];
  const fixed = String(typed ?? "").trimStart().startsWith("=");
  const saved = doc.features.find((f) => f.id === dialog.feature);
  const named = /^\s*=\s*params\.(\w+)\s*$/.exec(String(typed ?? ""))?.[1];
  const known = !fixed ? undefined : saved?.fields?.[size.key] === typed ? saved?.resolved?.[`/${size.key}`] : (doc.params.find((p) => p.name === named)?.resolved ?? undefined);
  const value = millimetres(typed, known, units);
  if (value === null) return null;
  const asked = input.typed === undefined ? null : String(input.typed.values[size.key] ?? "");
  const held = asked === null || asked === String(typed ?? "") ? null : millimetres(asked, undefined, units);
  const text = fixed ? `${Number(value.toFixed(3))} mm` : String(typed ?? "");
  const out = { field: size.key, prefix: size.key === "radius" ? "R " : "", value, text, typed: held === null ? null : { value: held, text: asked! }, positive: size.positive, fixed, outline: null };

  const edges = shown.find((f) => f.type === "refs" && f.takes.includes("edge") && f.many && f.min > 0);
  if (edges !== undefined) {
    const at = edgeAnchor(refsOf(dialog.values[edges.key]), base);
    // On a square edge the middle of a round is this far in from the corner, and that of a cut a little more.
    return at === null ? null : { ...out, ...at, rate: size.key === "radius" ? Math.SQRT2 - 1 : Math.SQRT1_2, pull: 1 };
  }

  const on = shown.find((f) => f.type === "refs" && f.takes.includes("plane"));
  if (size.key === "offset") {
    const plane = on === undefined ? null : planeOf(refsOf(dialog.values[on.key])[0], input);
    if (plane === null) return null;
    const box = boxOf(base);
    const middle = box.getCenter(V(0, 0, 0));
    const origin = middle.addScaledVector(plane.normal, plane.origin.clone().sub(middle).dot(plane.normal));
    const u = Math.abs(plane.normal.z) > 0.9 ? V(1, 0, 0) : V(0, 0, 1).cross(plane.normal).normalize();
    const v = plane.normal.clone().cross(u);
    const half = box.getSize(V(0, 0, 0));
    const reach = (d: THREE.Vector3): number => 0.6 * (Math.abs(half.x * d.x) + Math.abs(half.y * d.y) + Math.abs(half.z * d.z)) || 20;
    const end = origin.clone().addScaledVector(plane.normal, value);
    const corner = (a: number, b: number) => end.clone().addScaledVector(u, a * reach(u)).addScaledVector(v, b * reach(v));
    return { ...out, origin, dir: plane.normal, rate: 1, pull: 1, outline: [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)] };
  }

  const plane = drawnOn(input);
  if (plane === null) return null;
  const extent = String(dialog.values["extent"] ?? "");
  const start = extent === "symmetric" ? 0 : (millimetres(dialog.values["start_offset"] ?? "0 mm", undefined, units) ?? 0);
  // Which way it goes shows in what was built. Before that: forward from its sketch, and for a hole backward, into what the sketch lies on.
  let way = (dialog.values["flip"] === true ? -1 : 1) * (size.key === "depth" ? -1 : 1);
  const middle = V(0, 0, 0);
  if (made.length > 0) {
    let [low, high] = [Infinity, -Infinity];
    for (const p of made) {
      middle.addScaledVector(p, 1 / made.length);
      const h = p.clone().sub(plane.origin).dot(plane.normal);
      low = Math.min(low, h);
      high = Math.max(high, h);
    }
    if (extent !== "symmetric" && Math.abs(Math.abs(high) - Math.abs(low)) > 1e-3) way = Math.abs(high) > Math.abs(low) ? 1 : -1;
  } else boxOf(base).getCenter(middle);
  const dir = plane.normal.clone().multiplyScalar(way);
  const origin = middle.addScaledVector(plane.normal, plane.origin.clone().sub(middle).dot(plane.normal)).addScaledVector(dir, start);
  const rate = extent === "symmetric" ? 0.5 : 1;
  return { ...out, origin, dir, rate, pull: 1 / rate };
}

/** A pulled value on a round step that a few pixels of the pointer make. */
export function roundPulled(mm: number, pxPerMm: number, positive: boolean): number {
  const step = Math.min(10, Math.max(0.01, 10 ** Math.floor(Math.log10(4 / Math.max(pxPerMm, 1e-6)))));
  const v = Math.round(mm / step) * step;
  return Number((positive ? Math.max(step, v) : v).toFixed(4));
}
