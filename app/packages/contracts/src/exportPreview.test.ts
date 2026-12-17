import { describe, expect, it } from "vitest";
import { decodePreviewSolid, encodePreviewSolid, EXPORT_PREVIEW_MAX_BYTES } from "./exportPreview.ts";

describe("export preview twin", () => {
  it("round-trips a mesh as little-endian f32 positions and u32 indices", () => {
    const positions = [0, 0, 0, 12.5, 0, 0, 0, 7.25, 0, 0, 0, -3];
    const indices = [0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3];
    const s = encodePreviewSolid("fins", positions, indices);
    expect(s).toMatchObject({ name: "fins", min_mm: [0, 0, -3], max_mm: [12.5, 7.25, 0] });
    // Byte order is fixed on the wire: the first position after 0, 0, 0 is 12.5 = 0x41480000, little-endian.
    expect(atob(s.positions_f32_b64).slice(12, 16)).toBe(String.fromCharCode(0x00, 0x00, 0x48, 0x41));
    const back = decodePreviewSolid(s);
    expect([...back.positions]).toEqual(positions);
    expect([...back.indices]).toEqual(indices);
  });

  it("refuses ragged buffers and indices past the last vertex", () => {
    const good = encodePreviewSolid("a", [0, 0, 0, 1, 0, 0, 0, 1, 0], [0, 1, 2]);
    expect(() => decodePreviewSolid({ ...good, indices_u32_b64: encodePreviewSolid("a", [0, 0, 0, 1, 0, 0, 0, 1, 0], [0, 1, 3]).indices_u32_b64 })).toThrow(/past 3 vertices/);
    expect(() => decodePreviewSolid({ ...good, indices_u32_b64: encodePreviewSolid("a", [], [0, 1]).indices_u32_b64 })).toThrow(/whole triangles/);
    expect(() => decodePreviewSolid({ ...good, positions_f32_b64: btoa("abc") })).toThrow(/4-byte/);
  });

  it("keeps the response cap under the sidecar link's 10 MiB line", () => {
    expect(EXPORT_PREVIEW_MAX_BYTES).toBeLessThan(10 * 1024 * 1024);
  });
});
