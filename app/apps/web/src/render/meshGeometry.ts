/**
 * Triangle meshes to three.js geometry: positions and indices as the solid
 * layer hands them over (`export.preview`, R7.4), in their own units, with
 * creased normals so a revolved wall reads smooth and its rims stay sharp.
 *
 * The Fabricate page's row thumbnails (`solidThumbs.ts`) draw the exported
 * solids through it, and the 3D preview (step 7.8, `previewScene.ts`) is
 * meant to as well; `viewport/cuts.ts` has the same construction for a
 * Manifold result and can move onto `meshGeometry` with its own transform.
 */
import type { ExportPreviewSolid } from "@rw/contracts";
import { decodePreviewSolid } from "@rw/contracts";
import { toCreasedNormals } from "three/addons/utils/BufferGeometryUtils.js";
import * as THREE from "three/webgpu";

/** Faces meeting at more than this angle keep their own normals (a rim, a fin edge); below it they are smoothed. */
export const CREASE_ANGLE = Math.PI / 5;

export interface MeshGeometryOptions {
  /** Applied to the positions before the normals are worked out (a frame change, a unit scale). */
  transform?: THREE.Matrix4 | undefined;
  /** Defaults to {@link CREASE_ANGLE}. */
  creaseAngle?: number | undefined;
}

/**
 * A lit-ready geometry from `positions` (x, y, z triples) and `indices`
 * (three per triangle, counter-clockwise seen from outside). The result is
 * non-indexed (creased normals split shared vertices) and owned by the
 * caller, who disposes it.
 */
export function meshGeometry(positions: Float32Array, indices: Uint32Array, opts: MeshGeometryOptions = {}): THREE.BufferGeometry {
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  g.setIndex(new THREE.BufferAttribute(indices, 1));
  if (opts.transform !== undefined) g.applyMatrix4(opts.transform);
  const out = toCreasedNormals(g, opts.creaseAngle ?? CREASE_ANGLE);
  g.dispose();
  out.computeBoundingBox();
  out.computeBoundingSphere();
  return out;
}

/** One `export.preview` solid as geometry, in millimetres and the request's placement. Throws on a malformed mesh (`decodePreviewSolid`). */
export function previewSolidGeometry(solid: ExportPreviewSolid, opts: MeshGeometryOptions = {}): THREE.BufferGeometry {
  const { positions, indices } = decodePreviewSolid(solid);
  return meshGeometry(positions, indices, opts);
}

/** Triangles of a preview solid, without decoding it (its index buffer is base64 of u32s). */
export function previewTriangles(solid: ExportPreviewSolid): number {
  const b64 = solid.indices_u32_b64;
  const pad = b64.endsWith("==") ? 2 : b64.endsWith("=") ? 1 : 0;
  return Math.floor(((b64.length / 4) * 3 - pad) / 12);
}
