/**
 * The walls of a part: what a feature raised that is thin one way. The two
 * broad faces of one are its outer and its inner face, by which looks away
 * from the middle of the part, and that is what a person calls them, however
 * the part is turned.
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { flatNormal } from "../../viewport/topoPick.ts";

export interface Wall {
  feature: string;
  /** From its outer to its inner face (mm). */
  thick: number;
  /** Which of the feature's walls it is, where there are more: "+Y side", "2 of 4". */
  which: string | null;
}

export interface WallFace {
  wall: Wall;
  /** Null for a face that is named as on any other part: the top. */
  noun: "outer face" | "inner face" | "end face" | null;
}

/** Faces of one feature nearer than this are of one piece (mm). */
const TOUCH_MM = 5e-3;
/** A wall is at most this thick, as a share of its length and of its height. */
const THIN = { long: 0.25, high: 0.5 };

interface Flat {
  index: number;
  box: THREE.Box3;
  normal: THREE.Vector3;
}

const boxOf = (mesh: PartMeshFile, first: number, count: number): THREE.Box3 => {
  const box = new THREE.Box3();
  const v = new THREE.Vector3();
  for (let i = 3 * first; i < 3 * (first + count); i++) box.expandByPoint(v.fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[i]!));
  return box;
};

function pieces(faces: readonly Flat[]): Flat[][] {
  const left = [...faces];
  const out: Flat[][] = [];
  while (left.length > 0) {
    const piece = [left.pop()!];
    for (let i = 0; i < piece.length; i++) {
      const near = piece[i]!.box.clone().expandByScalar(TOUCH_MM);
      for (let k = left.length - 1; k >= 0; k--) if (near.intersectsBox(left[k]!.box)) piece.push(...left.splice(k, 1));
    }
    out.push(piece);
  }
  return out;
}

const AXES = ["X", "Y", "Z"] as const;

/** By face number. `featureOf` names the feature a flat face is of, null for a face that is not flat or not said. */
export function wallsOf(mesh: PartMeshFile, featureOf: (label: string) => string | null): ReadonlyMap<number, WallFace> {
  const of = new Map<string, Flat[]>();
  mesh.faces.forEach((f, index) => {
    const feature = featureOf(f.label);
    const normal = feature === null ? null : flatNormal(mesh, index);
    if (normal !== null) of.set(feature!, [...(of.get(feature!) ?? []), { index, normal, box: boxOf(mesh, f.firstTriangle, f.triangleCount) }]);
  });
  const middle = boxOf(mesh, 0, mesh.triangles.length / 3).getCenter(new THREE.Vector3());
  const out = new Map<number, WallFace>();
  for (const [feature, faces] of of) {
    const walls = pieces(faces).flatMap((piece) => {
      const box = piece.reduce((b, f) => b.union(f.box), new THREE.Box3());
      const size = box.getSize(new THREE.Vector3());
      const thin = size.x < size.y ? 0 : 1;
      const thick = size.getComponent(thin);
      if (!(thick > 0 && thick <= THIN.long * size.getComponent(1 - thin) && thick <= THIN.high * size.z)) return [];
      return [{ piece, thin, thick, centre: box.getCenter(new THREE.Vector3()) }];
    });
    // Two walls are told apart by the axis they stand along, as the view's arrows show it.
    const spread = new THREE.Box3().setFromPoints(walls.map((w) => w.centre));
    const by = spread.getSize(new THREE.Vector3());
    const along = by.x > by.y ? 0 : 1;
    const between = spread.getCenter(new THREE.Vector3()).getComponent(along);
    walls.sort((a, b) => a.centre.getComponent(along) - b.centre.getComponent(along));
    walls.forEach(({ piece, thin, thick, centre }, i) => {
      const which = walls.length < 2 ? null : walls.length === 2 && by.getComponent(along) > 0 ? `${centre.getComponent(along) > between ? "+" : "−"}${AXES[along]} side` : `${i + 1} of ${walls.length}`;
      const wall: Wall = { feature, thick, which };
      const from = centre.getComponent(thin) - middle.getComponent(thin);
      for (const f of piece) {
        const n = f.normal.getComponent(thin);
        // A wall through the middle of the part has no outer side.
        const noun = Math.abs(f.normal.z) > 0.5 ? null : Math.abs(n) < 0.5 ? "end face" : Math.abs(from) <= thick ? null : n * from > 0 ? "outer face" : "inner face";
        out.set(f.index, { wall, noun });
      }
    });
  }
  return out;
}
