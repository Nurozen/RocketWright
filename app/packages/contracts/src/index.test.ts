import { describe, expect, it } from "vitest";
import { EXPORT_FILE_TYPES, exportConflictOf, PACKAGE_NAME, PART_EXPORT_FORMATS, PROJECT_EXPORT_FORMATS } from "./index.ts";

describe("@rw/contracts", () => {
  it("tells a write refused because the design changed (A3) from any other error", () => {
    const refused = { code: "api_error", api: { code: "conflict", message: "the model changed after this export was approved; nothing written" } };
    expect(exportConflictOf(Object.assign(new Error("x"), refused))).toBe("the model changed after this export was approved; nothing written");
    expect(exportConflictOf({ code: "api_error", api: { code: "conflict", message: "" } })).toBe("the design changed; nothing written");
    // The app server's own `conflict` (a project that is already open) is not an export refused for a changed design.
    expect(exportConflictOf({ code: "conflict", message: "already" })).toBeNull();
    expect(exportConflictOf({ code: "api_error", api: { code: "invalid_input", message: "no" } })).toBeNull();
    for (const e of [null, undefined, "conflict", 3, new Error("conflict")]) expect(exportConflictOf(e)).toBeNull();
  });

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
