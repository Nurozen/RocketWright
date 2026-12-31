/**
 * A custom part in the assembly model: one node per component, as rw-geom's
 * GLB has one per typed component, so what the scene does for those (section
 * caps, picking, the exploded view, outlines, thumbnails) it does for these
 * too. The pose and the choice of look are the Session's own rules
 * (`PlacedPart::pose` and `appearance::face` in `rw-model`, `model_instances`
 * in `rw-geom`).
 *
 * A part whose shape is not at hand is a box of its size, marked as one: it is
 * never a cut solid and never the part's picture.
 */
import * as THREE from "three/webgpu";
import type { schema } from "@rw/contracts";
import { faceLook, lookFor, STAND_IN_LOOK, type PbrLook } from "./materials.ts";
import type { EvalComponent, PartBody, PartBox, PlacedPart } from "./part-shapes.ts";

/** Mesh files are in millimetres, the assembly in metres. */
const MM = 0.001;

/** `userData` keys the scene reads. */
export const RW_LOOKS = "rwLooks";
export const RW_STAND_IN = "rwStandIn";

/** Metres in the part's axes to the body frame, before the component's roll and copies. */
function poseMatrix(c: EvalComponent, placed: PlacedPart, box: PartBox): THREE.Matrix4 {
  const p = placed.mount?.pose ?? null;
  if (p !== null) {
    const [a, b, d] = p.turn;
    return new THREE.Matrix4().set(...a, p.at[0], ...b, p.at[1], ...d, p.at[2], 0, 0, 0, 1);
  }
  // A part that is not built has no length in the model: the point it is attached by is all that is known.
  const length = box.max[0] - box.min[0];
  const back = c.x_aft - c.x_fore > 1e-9 ? 0 : c.attach?.at === "mid" ? length / 2 : c.attach?.at === "aft" ? length : 0;
  return new THREE.Matrix4().makeTranslation(c.x_fore - back - box.min[0], 0, 0);
}

/** Where each copy of `c` is: part metres to the body frame. */
export function copyMatrices(c: EvalComponent, placed: PlacedPart, box: PartBox): THREE.Matrix4[] {
  const pose = poseMatrix(c, placed, box);
  const copies = c.instances.length > 0 ? c.instances : [{ roll: 0, offset: [0, 0, 0] as const }];
  return copies.map((i) => {
    const roll = new THREE.Matrix4().makeRotationX(c.roll + i.roll);
    const [x, y, z] = new THREE.Vector3(0, c.radial, 0).applyMatrix4(roll).toArray();
    return new THREE.Matrix4().makeTranslation(x + i.offset[0], y + i.offset[1], z + i.offset[2]).multiply(roll).multiply(pose);
  });
}

function triangleArea(mesh: PartBody["mesh"], first: number, count: number): number {
  const a = new THREE.Vector3();
  const b = new THREE.Vector3();
  const c = new THREE.Vector3();
  let area = 0;
  for (let t = first; t < first + count; t++) {
    const [i, j, k] = [mesh.triangles[3 * t]!, mesh.triangles[3 * t + 1]!, mesh.triangles[3 * t + 2]!];
    a.fromArray(mesh.positions, 3 * i);
    b.fromArray(mesh.positions, 3 * j).sub(a);
    c.fromArray(mesh.positions, 3 * k).sub(a);
    area += b.cross(c).length() / 2;
  }
  return area;
}

/**
 * One body: a single mesh, so it stays the closed solid a cut needs, with its
 * triangles sorted into a group per look. The look of most of it comes first.
 */
function bodyGeometry(body: PartBody, own: PbrLook, looks: readonly schema.PartLook[]): { geometry: THREE.BufferGeometry; looks: PbrLook[] } {
  const { mesh } = body;
  const groups = new Map<string, { look: PbrLook; area: number; runs: Uint32Array[] }>();
  for (const f of mesh.faces) {
    const look = faceLook(own, looks, body.body, f.name);
    const id = JSON.stringify(look);
    const g = groups.get(id) ?? { look, area: 0, runs: [] };
    g.area += triangleArea(mesh, f.firstTriangle, f.triangleCount);
    g.runs.push(mesh.triangles.subarray(3 * f.firstTriangle, 3 * (f.firstTriangle + f.triangleCount)));
    groups.set(id, g);
  }
  const sorted = [...groups.values()].sort((a, b) => b.area - a.area);
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(mesh.positions, 3));
  geometry.setAttribute("normal", new THREE.BufferAttribute(mesh.normals, 3));
  // Its own index: the pick tree reorders the one it is built on, and the file's is kept for the next model.
  const index = new Uint32Array(mesh.triangles.length);
  let at = 0;
  sorted.forEach((g, i) => {
    const start = at;
    for (const run of g.runs) {
      index.set(run, at);
      at += run.length;
    }
    if (sorted.length > 1) geometry.addGroup(start, at - start, i);
  });
  geometry.setIndex(new THREE.BufferAttribute(index, 1));
  return { geometry, looks: sorted.map((g) => g.look) };
}

function partNode(c: EvalComponent, children: THREE.Mesh[], copies: readonly THREE.Matrix4[], scale: number): THREE.Group {
  const node = new THREE.Group();
  node.name = c.id;
  node.userData["rw_type"] = "part";
  node.userData["rw_external"] = c.containment !== "inner";
  for (const [i, m] of copies.entries()) {
    const copy = new THREE.Group();
    copy.name = `${c.id}/${i}`;
    copy.matrixAutoUpdate = false;
    copy.matrix.copy(m).scale(new THREE.Vector3(scale, scale, scale));
    for (const mesh of children) copy.add(i === 0 ? mesh : mesh.clone());
    node.add(copy);
  }
  return node;
}

/** The node of a part whose bodies are at hand. */
export function shapeNode(c: EvalComponent, placed: PlacedPart, bodies: readonly PartBody[], box: PartBox): THREE.Group {
  const own = lookFor(c.appearance, "part");
  const meshes = bodies.map((b) => {
    const { geometry, looks } = bodyGeometry(b, own, placed.solid?.looks ?? []);
    const mesh = new THREE.Mesh(geometry);
    mesh.name = b.body;
    mesh.userData[RW_LOOKS] = looks;
    return mesh;
  });
  return partNode(c, meshes, copyMatrices(c, placed, box), MM);
}

/** The node of a part that is only a size so far. */
export function standInNode(c: EvalComponent, placed: PlacedPart, box: PartBox): THREE.Group {
  const lo = new THREE.Vector3(...box.min);
  const size = new THREE.Vector3(...box.max).sub(lo);
  const geometry = new THREE.BoxGeometry(size.x, size.y, size.z);
  geometry.translate(...lo.addScaledVector(size, 0.5).toArray());
  // One look, so one draw: a box comes with a group a side.
  geometry.clearGroups();
  const mesh = new THREE.Mesh(geometry);
  mesh.name = "stand-in";
  mesh.userData[RW_LOOKS] = [STAND_IN_LOOK];
  mesh.userData[RW_STAND_IN] = true;
  const edges = new THREE.LineSegments(new THREE.EdgesGeometry(geometry), new THREE.LineBasicNodeMaterial({ color: STAND_IN_LOOK.color }));
  edges.name = "stand-in-edges";
  edges.raycast = () => undefined;
  mesh.add(edges);
  return partNode(c, [mesh], copyMatrices(c, placed, box), 1);
}
