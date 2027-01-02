/**
 * The mesh file of a custom part's body: its triangles, with the faces, edges
 * and corners a person can pick on it. The layout, and what a reader must
 * refuse, is written down in `crates/rw-part/src/mesh.rs`; this is its second
 * reader, and both read `crates/rw-part/tests/mesh/wedge.rwmesh`. Lengths are
 * millimetres in the part's own frame.
 */

export interface PartMeshFace {
  /** Its triangles: `firstTriangle` and how many, so indices `3 * firstTriangle` on. */
  firstTriangle: number;
  triangleCount: number;
  /** Its lasting name; empty when it can be seen and not referred to. */
  name: string;
  /** The face in words for a person. */
  label: string;
}

export interface PartMeshEdge {
  /** The polyline it is drawn as: x, y, z triples, at least two. */
  points: Float32Array;
  name: string;
}

export interface PartMeshVertex {
  position: readonly [number, number, number];
  name: string;
}

export interface PartMeshFile {
  /** x, y, z triples. */
  positions: Float32Array;
  /** One per position, unit length, pointing out of the solid. */
  normals: Float32Array;
  /** Three vertex indices a triangle, counter-clockwise seen from outside. */
  triangles: Uint32Array;
  /** In the order of their triangles, which they cover without gaps. */
  faces: PartMeshFace[];
  edges: PartMeshEdge[];
  /** The corners of the solid, not the mesh's vertices. */
  vertices: PartMeshVertex[];
}

/** The file is not a part mesh, or breaks a rule of the format. */
export class PartMeshError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PartMeshError";
  }
}

const HEADER_BYTES = 40;
const VERSION = 1;
const LITTLE_ENDIAN = new Uint8Array(new Uint32Array([1]).buffer)[0] === 1;

function words(b: Uint8Array): Uint32Array {
  if (LITTLE_ENDIAN) return new Uint32Array(b.buffer, b.byteOffset, b.byteLength / 4);
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  return Uint32Array.from({ length: b.byteLength / 4 }, (_, i) => v.getUint32(4 * i, true));
}

function floats(b: Uint8Array, table: string): Float32Array {
  const w = words(b);
  const out = new Float32Array(w.buffer, w.byteOffset, w.length);
  for (const x of out) if (!Number.isFinite(x)) throw new PartMeshError(`${table}: a coordinate is not finite`);
  return out;
}

/** Reads a mesh file. The arrays are views of `file` where they can be. Throws {@link PartMeshError} for a file that breaks any rule of the format. */
export function decodePartMesh(file: Uint8Array): PartMeshFile {
  if (file[0] !== 0x52 || file[1] !== 0x57 || file[2] !== 0x50 || file[3] !== 0x4d) throw new PartMeshError("not a RocketWright mesh file");
  if (file.byteLength < HEADER_BYTES) throw new PartMeshError(`the mesh file is ${file.byteLength} bytes, less than its header`);
  // Views need numbers on multiples of 4.
  const bytes = file.byteOffset % 4 === 0 ? file : file.slice();
  const [, version, v, t, f, e, l, n, s, size] = words(bytes.subarray(0, HEADER_BYTES)) as unknown as number[] as [number, number, number, number, number, number, number, number, number, number];
  if (version !== VERSION) throw new PartMeshError(`mesh file version ${version}; this build reads version ${VERSION}`);
  // Each count is below 2^32, so the sum is exact in a double.
  const want = HEADER_BYTES + 24 * v + 12 * t + 24 * f + 16 * e + 12 * l + 20 * n + s;
  if (bytes.byteLength !== want || size !== want) throw new PartMeshError(`the mesh file should be ${want} bytes and is ${bytes.byteLength}`);

  let at = HEADER_BYTES;
  const section = (length: number): Uint8Array => bytes.subarray(at, (at += length));
  const positions = floats(section(12 * v), "position");
  const normals = floats(section(12 * v), "normal");
  const triangles = words(section(12 * t));
  const faceTable = words(section(24 * f));
  const edgeTable = words(section(16 * e));
  const line = floats(section(12 * l), "edge");
  const vertexBytes = section(20 * n);
  const vertexTable = words(vertexBytes);
  const text = section(s);

  const utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const string = (from: number, length: number, what: string): string => {
    if (from + length > text.byteLength) throw new PartMeshError(`${what}: text outside the file`);
    try {
      return utf8.decode(text.subarray(from, from + length));
    } catch {
      throw new PartMeshError(`${what}: text that is not UTF-8`);
    }
  };

  for (const i of triangles) if (i >= v) throw new PartMeshError(`triangles: vertex ${i} does not exist`);
  const faces: PartMeshFace[] = [];
  let next = 0;
  for (let i = 0; i < f; i++) {
    const [firstTriangle, triangleCount, name, nameLength, label, labelLength] = faceTable.subarray(6 * i, 6 * i + 6) as unknown as [number, number, number, number, number, number];
    if (firstTriangle !== next) throw new PartMeshError(`face ${i}: its triangles are out of order`);
    next += triangleCount;
    faces.push({ firstTriangle, triangleCount, name: string(name, nameLength, `face ${i}`), label: string(label, labelLength, `face ${i}`) });
  }
  if (next !== t) throw new PartMeshError("the faces do not cover the triangles");
  const edges: PartMeshEdge[] = [];
  next = 0;
  for (let i = 0; i < e; i++) {
    const [first, count, name, nameLength] = edgeTable.subarray(4 * i, 4 * i + 4) as unknown as [number, number, number, number];
    if (first !== next || first + count > l) throw new PartMeshError(`edge ${i}: its points are out of order`);
    if (count < 2) throw new PartMeshError(`edge ${i}: has fewer than 2 points`);
    next += count;
    edges.push({ points: line.subarray(3 * first, 3 * next), name: string(name, nameLength, `edge ${i}`) });
  }
  if (next !== l) throw new PartMeshError("points without an edge");
  const vertices: PartMeshVertex[] = [];
  for (let i = 0; i < n; i++) {
    const [x, y, z] = floats(vertexBytes.subarray(20 * i, 20 * i + 12), `vertex ${i}`) as unknown as [number, number, number];
    vertices.push({ position: [x, y, z], name: string(vertexTable[5 * i + 3]!, vertexTable[5 * i + 4]!, `vertex ${i}`) });
  }
  return { positions, normals, triangles, faces, edges, vertices };
}
