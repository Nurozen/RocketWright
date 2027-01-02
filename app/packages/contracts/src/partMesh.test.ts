/** The mesh file as the Rust reader's test has it (`crates/rw-part/tests/mesh.rs`), from the same bytes. */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { decodePartMesh, PartMeshError } from "./partMesh.ts";

const wedge = (): Uint8Array => new Uint8Array(readFileSync(new URL("../../../../crates/rw-part/tests/mesh/wedge.rwmesh", import.meta.url)));

/** `wedge` with one number of the file replaced. */
function withWord(at: number, value: number): Uint8Array {
  const b = wedge();
  new DataView(b.buffer).setUint32(at, value, true);
  return b;
}

// Where each section starts, from the documented sizes.
const POSITIONS = 40;
const TRIANGLES = POSITIONS + 24 * 7;
const FACES = TRIANGLES + 12 * 3;
const EDGES = FACES + 24 * 2;
const EDGE_POINTS = EDGES + 16 * 2;
const VERTICES = EDGE_POINTS + 12 * 5;
const TEXT = VERTICES + 20;
const NAN = 0x7fc00000;

describe("the mesh file of a part", () => {
  it("reads the bytes the Rust writer wrote", () => {
    const m = decodePartMesh(wedge());
    expect([...m.positions]).toEqual([0, 0, 0, 10, 0, 0, 10, 10, 0, 0, 10, 0, 0, 0, 0, 10, 0, 0, 0, 0, -2.5]);
    const up = [0, 0, 1];
    const front = [0, -1, 0];
    expect([...m.normals]).toEqual([up, up, up, up, front, front, front].flat());
    expect([...m.triangles]).toEqual([0, 1, 2, 0, 2, 3, 5, 4, 6]);
    expect(m.faces).toEqual([
      { firstTriangle: 0, triangleCount: 2, name: "f1/end", label: "top of Extrude 1" },
      { firstTriangle: 2, triangleCount: 1, name: "f1/side/c1", label: "side of Extrude 1, \u00d810" },
    ]);
    expect(m.edges.map((e) => [e.name, e.points.length / 3])).toEqual([
      ["f1/end|f1/side/c1", 2],
      ["", 3],
    ]);
    expect([...m.edges[0]!.points]).toEqual([0, 0, 0, 10, 0, 0]);
    expect(m.vertices.map((v) => v.name)).toEqual(["f1/v1"]);
  });

  it("reads a file that does not start on a multiple of 4", () => {
    const shifted = new Uint8Array(wedge().length + 1);
    shifted.set(wedge(), 1);
    expect(decodePartMesh(shifted.subarray(1))).toEqual(decodePartMesh(wedge()));
  });

  it("refuses a cut file and one with more in it", () => {
    const b = wedge();
    for (let n = 0; n < b.length; n++) expect(() => decodePartMesh(b.subarray(0, n)), `cut at ${n}`).toThrow(PartMeshError);
    expect(() => decodePartMesh(new Uint8Array([...b, 0]))).toThrow(PartMeshError);
  });

  it("refuses every bad number", () => {
    const bad: [string, number, number][] = [
      ["magic", 0, 0],
      ["version", 4, 2],
      ["a count that overflows 32 bits", 8, 0xffffffff],
      ["size", 36, 1],
      ["position", POSITIONS, NAN],
      ["normal", POSITIONS + 12 * 7, NAN],
      ["triangle", TRIANGLES, 7],
      ["first face", FACES, 1],
      ["face count", FACES + 4, 1],
      ["last face", FACES + 28, 2],
      ["face name", FACES + 12, 0xffffffff],
      ["edge order", EDGES, 1],
      ["edge of one point", EDGES + 4, 1],
      ["points left over", EDGES + 20, 2],
      ["edge point", EDGE_POINTS, NAN],
      ["corner", VERTICES, NAN],
      ["corner name", VERTICES + 16, 0xffffffff],
    ];
    for (const [what, at, value] of bad) expect(() => decodePartMesh(withWord(at, value)), what).toThrow(PartMeshError);
    const text = wedge();
    text[TEXT] = 0xff;
    expect(() => decodePartMesh(text)).toThrow("not UTF-8");
  });
});
