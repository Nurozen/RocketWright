import { describe, expect, it } from "vitest";
import { EXPORT_FILE_TYPES, PACKAGE_NAME, PART_EXPORT_FORMATS, PROJECT_EXPORT_FORMATS } from "./index.ts";

describe("@rw/contracts", () => {
  it("exports its package name", () => {
    expect(PACKAGE_NAME).toBe("@rw/contracts");
  });

  it("splits the export formats into what holds the rocket and what holds parts", () => {
    const all = Object.keys(EXPORT_FILE_TYPES);
    expect(all).toEqual(["ork", "rasp", "glb", "stl", "csv", "3mf", "step", "dxf", "svg"]);
    // File > Export keeps the five it always had; the part formats need a selection.
    expect(PROJECT_EXPORT_FORMATS).toEqual(["ork", "rasp", "glb", "stl", "csv"]);
    expect(PART_EXPORT_FORMATS.map((f) => f.label)).toEqual(["STL", "3MF", "STEP", "DXF", "SVG"]);
    const parts: readonly string[] = PART_EXPORT_FORMATS.map((f) => f.format);
    const project: readonly string[] = PROJECT_EXPORT_FORMATS;
    for (const f of all) expect(project.includes(f) || parts.includes(f), f).toBe(true);
    // STL alone holds either.
    expect(all.filter((f) => project.includes(f) && parts.includes(f))).toEqual(["stl"]);
    for (const f of PART_EXPORT_FORMATS) expect(EXPORT_FILE_TYPES[f.format].extension).toBe(f.format);
  });
});
