/**
 * The preview of a part export (R7.4, I18): the hand-written twin of the
 * sidecar's internal `export_preview` result (`Session::export_preview` in
 * `crates/rw-project`, unlisted in `tools/list` and refused for a call Lecturn
 * proxied). It is not in `schema/`: no agent sees it, and the meshes travel
 * as base64 so the JSON stays small. Keep the field names and meanings here
 * in step with the Rust type.
 *
 * The request is the Fabricate panel's dry-run request (`ExportFileIn`); the
 * preview writes nothing, so `path`, `allow_outside`, `dry_run` and
 * `approved` do not apply and the server drops them. The meshes are the solids the export
 * would write, at the request's tolerance, in its placement and in
 * millimetres. Every number the page shows still comes from the dry run's
 * `ExportOut`; the preview is geometry only.
 */
import type { ExportFileIn } from "./generated/types.ts";

/** `export.preview` params beside `projectId`: a dry-run request less what only a write uses. */
export type ExportPreviewIn = Omit<ExportFileIn, "path" | "allow_outside" | "dry_run" | "approved">;

/** One solid the export would write. */
export interface ExportPreviewSolid {
  /** The solid's name, as `ExportOut.solids[].name` gives it (`fins`, `nose-part1`). */
  name: string;
  /** Vertex positions: little-endian f32 `x, y, z` triples in millimetres, base64. */
  positions_f32_b64: string;
  /** Triangles: little-endian u32 vertex indices, three per triangle, counter-clockwise seen from outside, base64. */
  indices_u32_b64: string;
  /** Bounding box corners in millimetres, in the request's placement. */
  min_mm: [number, number, number];
  max_mm: [number, number, number];
}

/**
 * `export.preview` result. A solid format (`stl`, `3mf`, `step`) fills
 * `solids` and leaves `svg` null; a flat format (`dxf`, `svg`) gives the 1:1
 * outline as SVG text (R5.4) and no solids. For STEP the meshes are the mesh
 * backend's solids for the same tree. A custom part (`part`) is meshed by the
 * CAD worker, so the answer can take as long as a build of it.
 */
export interface ExportPreview {
  solids: ExportPreviewSolid[];
  svg: string | null;
  /**
   * True when the meshes were made coarser than the request's tolerance to
   * keep the whole response under {@link EXPORT_PREVIEW_MAX_BYTES}; the page
   * says so. The export itself is never coarsened.
   */
  coarsened: boolean;
}

/** The sidecar coarsens a preview whose serialised response would pass this (deviation 14; the stdio link reads at most 10 MiB per line). */
export const EXPORT_PREVIEW_MAX_BYTES = 6 * 1024 * 1024;

const LITTLE_ENDIAN = new Uint8Array(new Uint32Array([1]).buffer)[0] === 1;

function fromBase64(b64: string, field: string): Uint8Array {
  const bin = atob(b64);
  if (bin.length % 4 !== 0) throw new Error(`${field}: ${bin.length} bytes is not a whole number of 4-byte values`);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

function toBase64(bytes: Uint8Array): string {
  let bin = "";
  // Chunked: `String.fromCharCode(...bytes)` overflows the stack on a large mesh.
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

/** Decodes one solid's mesh. Throws when a buffer is not whole values, an index is out of range, or the triangle list is ragged. */
export function decodePreviewSolid(s: ExportPreviewSolid): { positions: Float32Array; indices: Uint32Array } {
  const p = fromBase64(s.positions_f32_b64, "positions_f32_b64");
  const t = fromBase64(s.indices_u32_b64, "indices_u32_b64");
  let positions: Float32Array;
  let indices: Uint32Array;
  if (LITTLE_ENDIAN) {
    positions = new Float32Array(p.buffer, p.byteOffset, p.byteLength / 4);
    indices = new Uint32Array(t.buffer, t.byteOffset, t.byteLength / 4);
  } else {
    const pv = new DataView(p.buffer, p.byteOffset, p.byteLength);
    const tv = new DataView(t.buffer, t.byteOffset, t.byteLength);
    positions = Float32Array.from({ length: p.byteLength / 4 }, (_, i) => pv.getFloat32(i * 4, true));
    indices = Uint32Array.from({ length: t.byteLength / 4 }, (_, i) => tv.getUint32(i * 4, true));
  }
  if (positions.length % 3 !== 0) throw new Error(`${s.name}: ${positions.length} position values is not whole vertices`);
  if (indices.length % 3 !== 0) throw new Error(`${s.name}: ${indices.length} indices is not whole triangles`);
  const vertices = positions.length / 3;
  for (const i of indices) if (i >= vertices) throw new Error(`${s.name}: index ${i} is past ${vertices} vertices`);
  return { positions, indices };
}

/** Encodes a mesh as the sidecar does (the mock server and tests use it). Bounds are taken from the positions. */
export function encodePreviewSolid(name: string, positions: ArrayLike<number>, indices: ArrayLike<number>): ExportPreviewSolid {
  const p = new DataView(new ArrayBuffer(positions.length * 4));
  for (let i = 0; i < positions.length; i++) p.setFloat32(i * 4, positions[i]!, true);
  const t = new DataView(new ArrayBuffer(indices.length * 4));
  for (let i = 0; i < indices.length; i++) t.setUint32(i * 4, indices[i]!, true);
  const min: [number, number, number] = [Infinity, Infinity, Infinity];
  const max: [number, number, number] = [-Infinity, -Infinity, -Infinity];
  for (let i = 0; i < positions.length; i++) {
    const v = positions[i]!;
    const k = i % 3;
    if (v < min[k]!) min[k] = v;
    if (v > max[k]!) max[k] = v;
  }
  return {
    name,
    positions_f32_b64: toBase64(new Uint8Array(p.buffer)),
    indices_u32_b64: toBase64(new Uint8Array(t.buffer)),
    min_mm: positions.length === 0 ? [0, 0, 0] : min,
    max_mm: positions.length === 0 ? [0, 0, 0] : max,
  };
}
