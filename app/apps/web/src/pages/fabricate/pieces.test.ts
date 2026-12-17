/**
 * Which pieces of a loose solid rest on the bed, read from its preview mesh
 * (`pieces.ts`): two rings merged and stood on the bed, the forward one
 * hanging above the aft one, as `s-fab-warning` shows them.
 */
import { encodePreviewSolid } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { hangingPieces, meshPieces } from "./pieces.ts";

/** An axis-aligned box from `z0` to `z1`, eight vertices and twelve triangles, its vertices numbered from `base`. */
function box(z0: number, z1: number, base: number): { p: number[]; t: number[] } {
  const p: number[] = [];
  for (const z of [z0, z1]) for (const [x, y] of [[0, 0], [1, 0], [1, 1], [0, 1]] as const) p.push(x, y, z);
  const q = (a: number, b: number, c: number, d: number) => [a, b, c, a, c, d].map((i) => i + base);
  const t = [...q(0, 3, 2, 1), ...q(4, 5, 6, 7), ...q(0, 1, 5, 4), ...q(1, 2, 6, 5), ...q(2, 3, 7, 6), ...q(3, 0, 4, 7)];
  return { p, t };
}

function solid(name: string, boxes: [number, number][]) {
  const positions: number[] = [];
  const indices: number[] = [];
  boxes.forEach(([z0, z1], i) => {
    const b = box(z0, z1, i * 8);
    positions.push(...b.p);
    indices.push(...b.t);
  });
  return encodePreviewSolid(name, new Float32Array(positions), new Uint32Array(indices));
}

describe("loose pieces on the bed", () => {
  it("counts the pieces and the ones that stand clear of the bed", () => {
    expect(meshPieces(solid("one", [[0, 6]]))).toEqual({ pieces: 1, hanging: 0 });
    expect(meshPieces(solid("rings", [[0, 6], [88, 94]]))).toEqual({ pieces: 2, hanging: 1 });
    // Side by side, both on the bed.
    expect(meshPieces(solid("pair", [[0, 6], [0, 3]]))).toEqual({ pieces: 2, hanging: 0 });
    // A piece within a tenth of a millimetre of the bed rests on it.
    expect(meshPieces(solid("near", [[0, 6], [0.05, 3]]))).toEqual({ pieces: 2, hanging: 0 });
  });

  it("answers only when the mesh agrees with the engine's count", () => {
    const rings = solid("ring_fwd-merged", [[0, 6], [88, 94]]);
    expect(hangingPieces([{ name: "ring_fwd-merged", parts: 2 }], [rings])).toBe(1);
    expect(hangingPieces([{ name: "ring_fwd-merged", parts: 3 }], [rings])).toBeNull();
    expect(hangingPieces([{ name: "other", parts: 2 }], [rings])).toBeNull();
    expect(hangingPieces([{ name: "ring_fwd-merged", parts: 2 }], null)).toBeNull();
    expect(hangingPieces([], [rings])).toBeNull();
  });
});
