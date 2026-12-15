/**
 * Exported-solid thumbnails (R7.4): the geometry built from `export.preview`
 * meshes, and the view each solid gets (upright parts lean, flat ones do not).
 */
import { encodePreviewSolid } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { meshGeometry, previewSolidGeometry, previewTriangles } from "./meshGeometry.ts";
import { leans, solidThumbPose } from "./solidThumbs.ts";

/** A closed tetrahedron, counter-clockwise from outside. */
const TET_POS = [0, 0, 0, 10, 0, 0, 0, 10, 0, 0, 0, 10];
const TET_IDX = [0, 2, 1, 0, 1, 3, 0, 3, 2, 1, 2, 3];

const dot = (a: readonly number[], b: readonly number[]) => a[0]! * b[0]! + a[1]! * b[1]! + a[2]! * b[2]!;

describe("meshGeometry", () => {
  it("builds every triangle with outward normals, in the mesh's own units", () => {
    const g = meshGeometry(new Float32Array(TET_POS), new Uint32Array(TET_IDX));
    expect(g.getAttribute("position").count).toBe(12);
    expect(g.boundingBox?.max.toArray()).toEqual([10, 10, 10]);
    // The first face, on z = 0, points -Z.
    const n = g.getAttribute("normal");
    expect(n.getZ(0)).toBeCloseTo(-1);
    g.dispose();
  });

  it("decodes an export.preview solid and counts its triangles without decoding", () => {
    const s = encodePreviewSolid("fins", TET_POS, TET_IDX);
    expect(previewTriangles(s)).toBe(4);
    const g = previewSolidGeometry(s);
    expect(g.getAttribute("position").count).toBe(12);
    g.dispose();
  });

  it("refuses a mesh whose index runs past its vertices", () => {
    expect(() => previewSolidGeometry(encodePreviewSolid("bad", [0, 0, 0], [0, 1, 2]))).toThrow(/past 1 vertices/);
  });
});

describe("the thumbnail view", () => {
  it("leans tubes and lugs standing on the bed, not rings, fins or buttons", () => {
    expect(leans([98, 98, 240])).toBe(true);
    expect(leans([10, 10, 40])).toBe(true);
    expect(leans([94, 94, 6])).toBe(false);
    expect(leans([100, 84, 3])).toBe(false);
    expect(leans([11, 11, 10])).toBe(false);
  });

  it("is an orthonormal basis with a level horizon for a flat part, rolled for an upright one", () => {
    for (const size of [[94, 94, 6], [98, 98, 240]] as const) {
      const p = solidThumbPose(size);
      expect(dot(p.back, p.back)).toBeCloseTo(1);
      expect(dot(p.right, p.right)).toBeCloseTo(1);
      expect(dot(p.right, p.up)).toBeCloseTo(0);
      expect(dot(p.back, p.up)).toBeCloseTo(0);
      // Looking down on the part.
      expect(p.back[1]).toBeGreaterThan(0.5);
    }
    expect(solidThumbPose([94, 94, 6]).right[1]).toBeCloseTo(0);
    expect(solidThumbPose([98, 98, 240]).right[1]).toBeGreaterThan(0.2);
  });
});
