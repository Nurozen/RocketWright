/**
 * The Fabricate view model (R7.4): the panel's request, and everything shown
 * read from `ExportOut` alone (R6.1, deviation 14).
 */
import { EXPORT_FILE_TYPES } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { QUICK_FORMAT_DESCRIPTION } from "../assembly/quickExport.ts";
import { approvalOf, kitDry, KIT_COMPONENTS, ringsMerged } from "./fixtures.ts";
import {
  approvedOut,
  approximatedIds,
  componentIndex,
  contourWords,
  DEFAULT_PANEL,
  destinationOf,
  exportFileRequest,
  fileRows,
  fmtLength,
  fmtMm,
  fmtSize,
  fmtVolume,
  formatCards,
  formatReasons,
  holdsFins,
  IDLE_DRY,
  layerCounts,
  pageState,
  pageSubtitle,
  pageTitle,
  previewSubtitle,
  partOptionsOf,
  writeArgsOf,
  partRequest,
  primaryAction,
  resultCounts,
  settingsLines,
  skippedLine,
  skippedParts,
  slotOptions,
  subjectOf,
  surfaceWords,
  type DryState,
} from "./model.ts";

const index = componentIndex(KIT_COMPONENTS);
const ready = (out = kitDry()): DryState => ({ status: "ready", out, error: null, key: "k" });

describe("the panel's request", () => {
  it("is nothing with no component chosen: Fabricate never sends an empty selection", () => {
    expect(partRequest([], DEFAULT_PANEL)).toBeNull();
  });

  it("leaves every option the person did not set to the sidecar's default", () => {
    expect(partRequest(["body"], DEFAULT_PANEL)).toEqual({ format: "stl", components: ["body"] });
  });

  it("sends lengths in millimetres as quantities, and an empty field as the default", () => {
    const r = partRequest(["body", "fins"], { ...DEFAULT_PANEL, format: "3mf", includeChildren: true, instances: "all", placement: "design", tolerance: "0.05", tabSlots: false, slotClearance: " 0.2 ", minWall: "", bed: ["200", "200", "180"] });
    expect(r).toEqual({ format: "3mf", components: ["body", "fins"], include_children: true, instances: "all", placement: "design", tolerance: "0.05 mm", tab_slots: false, slot_clearance: "0.2 mm", bed: ["200 mm", "200 mm", "180 mm"] });
  });

  it("with Merge, leaves instances to the sidecar", () => {
    expect(partRequest(["body", "fins"], { ...DEFAULT_PANEL, merge: true, instances: "one" })).toEqual({ format: "stl", components: ["body", "fins"], merge: true });
  });

  it("passes a length typed with its unit as typed", () => {
    expect(partRequest(["body"], { ...DEFAULT_PANEL, tolerance: "0.1in" })?.tolerance).toBe("0.1in");
  });

  it("names the dry run's files to main, and keeps main's fields out of the sidecar's options", () => {
    const request = partRequest(["body"], { ...DEFAULT_PANEL, includeChildren: true })!;
    const r = exportFileRequest("p", request, kitDry());
    expect(r).toEqual({ projectId: "p", format: "stl", components: ["body"], include_children: true, fileNames: ["body.stl", "fins.stl", "ring_fwd.stl"], defaultName: "body.stl" });
    expect(partOptionsOf(r)).toEqual({ components: ["body"], include_children: true });
    expect(writeArgsOf(r)).toEqual({ components: ["body"], include_children: true });
  });

  it("binds the write to the dry run it came from (finding A3): its approval goes to main and on to the sidecar", () => {
    const request = partRequest(["body"], { ...DEFAULT_PANEL, includeChildren: true })!;
    const approval = approvalOf(["body.stl", "fins.stl", "ring_fwd.stl"]);
    const dry = kitDry({ approval });
    const r = exportFileRequest("p", request, dry);
    expect(r.approved).toEqual(approval);
    // A copy: nothing the page does to the answer later changes what was approved.
    expect(r.approved).not.toBe(dry.approval);
    expect(r.approved!.files).not.toBe(approval.files);
    expect(r.fileNames).toEqual(approval.files);
    // The part options alone are not the binding; the write sends both.
    expect(partOptionsOf(r)).toEqual({ components: ["body"], include_children: true });
    expect(writeArgsOf(r)).toEqual({ components: ["body"], include_children: true, approved: approval });
    // The request the dry runs are keyed by never holds it, so a new answer is never mistaken for another request.
    expect(request).not.toHaveProperty("approved");
  });
});

describe("the Files view, from ExportOut only", () => {
  it("has one row per file with its component, file, size, volume and status", () => {
    const rows = fileRows(kitDry(), index, false);
    expect(rows.map((r) => [r.label, r.file, r.size, r.volume, r.status, r.bytes])).toEqual([
      ["Body tube", "body.stl", "98.0 × 98.0 × 240.0", "143,645.5", "ready", 66684],
      ["Fins", "fins.stl", "100.0 × 84.0 × 3.0", "17,520.0", "ready", 1484],
      ["Forward ring", "ring_fwd.stl", "94.0 × 94.0 × 6.0", "30,250.6", "ready", 103884],
    ]);
  });

  it("marks every row Written after the export, and a loose solid Loose before", () => {
    expect(fileRows(kitDry(), index, true).every((r) => r.status === "written")).toBe(true);
    const [merged] = fileRows(ringsMerged(), index, false);
    expect(merged).toMatchObject({ label: "Forward ring + Aft ring", file: "ring_fwd-merged.stl", status: "loose", parts: 2, componentId: "ring_fwd" });
  });

  it("names an instance and a component's separate parts", () => {
    const out = kitDry({
      files: [
        { path: "fins-2.stl", bytes: 1, sha256: "e".repeat(64), component_ids: ["fins"], solids: ["fins-2"] },
        { path: "body-part2.stl", bytes: 1, sha256: "f".repeat(64), component_ids: ["body"], solids: ["body-part2"] },
      ],
      solids: [
        { name: "fins-2", component_ids: ["fins"], instance: 2, size_mm: [1, 1, 1], min_mm: [0, 0, 0], max_mm: [1, 1, 1], volume_mm3: 1, parts: 1 },
        { name: "body-part2", component_ids: ["body"], size_mm: [1, 1, 1], min_mm: [0, 0, 0], max_mm: [1, 1, 1], volume_mm3: 1, parts: 1 },
      ],
    });
    expect(fileRows(out, index, false).map((r) => r.label)).toEqual(["Fins 2", "Body tube, part 2"]);
  });

  it("gives a DXF or SVG row the outline's two sizes, and every row its solid's name", () => {
    const out = kitDry({
      files: [
        { path: "fins.dxf", bytes: 1, sha256: "e".repeat(64), component_ids: ["fins"], solids: ["fins"] },
        { path: "ring_fwd.svg", bytes: 1, sha256: "f".repeat(64), component_ids: ["ring_fwd"], solids: ["ring_fwd"] },
      ],
      solids: [
        { name: "fins", component_ids: ["fins"], size_mm: [100, 84, 0], min_mm: [0, 0, 0], max_mm: [100, 84, 0], volume_mm3: 1, parts: 1 },
        { name: "ring_fwd", component_ids: ["ring_fwd"], size_mm: [94, 94, 0], min_mm: [0, 0, 0], max_mm: [94, 94, 0], volume_mm3: 1, parts: 1 },
      ],
    });
    expect(fileRows(out, index, false).map((r) => [r.size, r.solid])).toEqual([
      ["100.0 × 84.0", "fins"],
      ["94.0 × 94.0", "ring_fwd"],
    ]);
    expect(fileRows(kitDry(), index, false)[0]?.size).toBe("98.0 × 98.0 × 240.0");
  });

  it("gives a 3MF one row per solid it holds", () => {
    const out = kitDry({ files: [{ path: "body.3mf", bytes: 9, sha256: "a".repeat(64), component_ids: ["body", "fins"], solids: ["body", "fins"] }] });
    expect(fileRows(out, index, false).map((r) => [r.file, r.label])).toEqual([
      ["body.3mf", "Body tube"],
      ["body.3mf", "Fins"],
    ]);
  });

  it("marks a row Approximated by the id the engine names, never by a substring of it", () => {
    // The kit's square fins beside its airfoil fins as DXF: only the airfoil fins are approximated.
    const out = kitDry({
      files: [
        { path: "fins.dxf", bytes: 1, sha256: "e".repeat(64), component_ids: ["fins"], solids: ["fins"] },
        { path: "fins_airfoil.dxf", bytes: 1, sha256: "f".repeat(64), component_ids: ["fins_airfoil"], solids: ["fins_airfoil"] },
      ],
      solids: [
        { name: "fins", component_ids: ["fins"], size_mm: [100, 84, 0], min_mm: [0, 0, 0], max_mm: [100, 84, 0], volume_mm3: 1, parts: 1 },
        { name: "fins_airfoil", component_ids: ["fins_airfoil"], size_mm: [100, 80, 0], min_mm: [0, 0, 0], max_mm: [100, 80, 0], volume_mm3: 1, parts: 1 },
      ],
      approximated: ["fins_airfoil: airfoil section written as its flat planform"],
    });
    expect(fileRows(out, index, false).map((r) => [r.file, r.status])).toEqual([
      ["fins.dxf", "ready"],
      ["fins_airfoil.dxf", "approximated"],
    ]);
    // The other way round, and a prefix pair of ids: `body` is not `body_aft`.
    expect([...approximatedIds(["body_aft: x", "ring: y: z", "no id here", ": empty"])]).toEqual(["body_aft", "ring"]);
    const bodies = kitDry({ approximated: ["body_aft: something"] });
    expect(fileRows(bodies, index, false).every((r) => r.status === "ready")).toBe(true);
  });

  it("formats every size to one decimal, so a column never mixes precisions", () => {
    expect([fmtLength(6.001714), fmtLength(98), fmtLength(224.934554), fmtLength(-0.01), fmtLength(1e11)]).toEqual(["6.0", "98.0", "224.9", "0.0", "100000000000.0"]);
    expect(fmtSize([224.934554, 194.799, 240])).toBe("224.9 × 194.8 × 240.0");
  });

  it("says what was left out and why, in the sidecar's words", () => {
    const skipped = skippedParts(kitDry(), index);
    expect(skipped).toEqual([{ id: "chute", name: "Parachute", reason: "A parachute has no solid to export." }]);
    expect(skippedLine(skipped[0]!)).toBe("Skipped Parachute · A parachute has no solid to export.");
  });

  it("titles the page and its subtitle", () => {
    expect(pageTitle({ merge: false, written: null })).toBe("Export preview");
    expect(pageTitle({ merge: true, written: null })).toBe("Merged preview");
    expect(pageTitle({ merge: false, written: 10 })).toBe("10 files written");
    // Over a preview the heading names the part (mockup 05).
    expect(pageTitle({ merge: false, written: null, subject: "Nose cone" })).toBe("Nose cone");
    expect(pageTitle({ merge: true, written: null, subject: "Forward ring + Aft ring" })).toBe("Forward ring + Aft ring, merged");
    expect(pageTitle({ merge: false, written: 2, subject: "Nose cone" })).toBe("2 files written");
    expect(previewSubtitle(kitDry({ options: { ...kitDry().options!, placement: "design" } }), "step", 1)).toBe("Design position · 1 STEP file");
    expect(previewSubtitle(kitDry(), "stl", 3)).toBe("Print orientation · 3 STL files");
    expect(previewSubtitle(kitDry(), "dxf", 1)).toBe("Drawn 1:1 · 1 DXF file");
    expect(previewSubtitle(null, "stl", null)).toBe("");
    expect(pageSubtitle(subjectOf(index, ["body"], true), "stl", 10)).toBe("Body tube and children · 10 STL files");
    expect(pageSubtitle(subjectOf(index, ["ring_fwd", "ring_aft"], false), "stl", 1)).toBe("Forward ring + Aft ring · 1 STL file");
    expect(subjectOf(index, ["body", "fins", "chute"], false)).toBe("3 components");
  });

  it("formats millimetres to three places and volumes to one, grouped", () => {
    expect([fmtMm(6.001714), fmtMm(98), fmtMm(224.934554), fmtMm(-0.0001)]).toEqual(["6.002", "98", "224.935", "0"]);
    expect(fmtVolume(143645.452579)).toBe("143,645.5");
  });
});

describe("the format cards", () => {
  it("disable a format the selection or build cannot take, with the sidecar's reason, each said once", () => {
    const cards = formatCards(kitDry());
    expect(cards.map((c) => [c.format, c.writable])).toEqual([
      ["stl", true],
      ["3mf", true],
      ["step", false],
      ["dxf", false],
      ["svg", false],
    ]);
    expect(formatReasons(cards)).toEqual([
      { reason: "This build cannot write STEP", formats: ["step"] },
      { reason: "DXF and SVG require flat parts", formats: ["dxf", "svg"] },
    ]);
  });

  it("take STEP from writable_formats when the selection's list says nothing of it", () => {
    const step = formatCards(kitDry({ formats: [] })).find((c) => c.format === "step")!;
    expect(step).toMatchObject({ writable: false, reason: "This build cannot write STEP" });
    expect(formatCards(kitDry({ formats: [], writable_formats: ["stl", "3mf", "step"] })).find((c) => c.format === "step")?.writable).toBe(true);
  });

  it("offer STEP of a custom part in a build that cannot write it for the rocket's parts", () => {
    // What `export_file` with `part` answers in every build: the CAD worker writes the file.
    const flat = "a custom part exports as stl, 3mf or step";
    const formats = kitDry().formats!.map((f) => (f.format === "step" ? { format: "step" as const, writable: true } : f.writable ? f : { ...f, reason: flat }));
    const cards = formatCards(kitDry({ formats, writable_formats: ["stl", "3mf", "step"] }));
    expect(cards.filter((c) => c.writable).map((c) => c.format)).toEqual(["stl", "3mf", "step"]);
    expect(formatReasons(cards)).toEqual([{ reason: `A${flat.slice(1)}`, formats: ["dxf", "svg"] }]);
  });

  it("offer every format before the first answer", () => {
    expect(formatCards(null).every((c) => c.writable)).toBe(true);
  });

  it("name each format as R7.4 does, the same words the save dialog and quick export use", () => {
    const names = { stl: "3D print mesh", "3mf": "3D print project", step: "CAD solid", dxf: "Cutting outline (DXF)", svg: "Cutting outline (SVG)" };
    expect(Object.fromEntries(formatCards(null).map((c) => [c.format, c.description]))).toEqual(names);
    expect(QUICK_FORMAT_DESCRIPTION).toEqual(names);
    for (const [format, label] of Object.entries(names)) expect(EXPORT_FILE_TYPES[format as keyof typeof names].label).toBe(label);
  });
});

describe("the primary button (R7.4's three states)", () => {
  const one = () => kitDry({ files: [kitDry().files![0]!], solids: [kitDry().solids![0]!] });
  it.each<{ title: string; components: number; dry: () => DryState; expected: Record<string, unknown> }>([
    { title: "is disabled with no component chosen, saying to pick parts", components: 0, dry: () => IDLE_DRY, expected: { state: "disabled", disabled: true, reason: "Pick parts in the tree to export them." } },
    { title: "is disabled by an export error, which it gives as the reason", components: 1, dry: () => ({ status: "error", out: null, error: "Component `nope` does not exist.", key: "k" }), expected: { state: "disabled", disabled: true, reason: "Component `nope` does not exist." } },
    { title: "reads Export anyway… with warnings, which never disable it", components: 2, dry: () => ready(ringsMerged()), expected: { state: "export-anyway", label: "Export anyway…", disabled: false } },
    { title: "reads Choose folder… for several files", components: 1, dry: () => ready(), expected: { state: "choose-folder", label: "Choose folder…" } },
    { title: "reads Export… for one file", components: 1, dry: () => ready(one()), expected: { state: "export", label: "Export…", disabled: false } },
  ])("$title", ({ components, dry, expected }) => {
    expect(primaryAction({ components, current: "k", dry: dry(), format: "stl", exporting: false })).toMatchObject(expected);
  });

  it("acts only on the finished answer to the request and model it would write now (finding A2)", () => {
    // An answer to another request, or to this request on an older model, is not this one's.
    expect(primaryAction({ components: 1, current: "other", dry: ready(), format: "stl", exporting: false })).toMatchObject({ disabled: true, reason: "Working out what will be written…" });
    expect(primaryAction({ components: 1, current: null, dry: ready(), format: "stl", exporting: false }).disabled).toBe(true);
    expect(approvedOut(ready(), "k")).not.toBeNull();
    expect(approvedOut(ready(), "other")).toBeNull();
    expect(approvedOut({ ...ready(), status: "computing" }, "k")).toBeNull();
  });

  it("waits for the latest answer, and is off while an export runs or for a format that cannot be written", () => {
    expect(primaryAction({ components: 1, current: "k", dry: { ...ready(), status: "computing" }, format: "stl", exporting: false }).disabled).toBe(true);
    expect(primaryAction({ components: 1, current: "k", dry: ready(), format: "stl", exporting: true }).disabled).toBe(true);
    expect(primaryAction({ components: 1, current: "k", dry: ready(), format: "step", exporting: false })).toMatchObject({ disabled: true, reason: "This build cannot write STEP" });
  });
});

describe("the page's state and the result", () => {
  it("follows the dry run and the export", () => {
    const at = (o: Partial<Parameters<typeof pageState>[0]>) => pageState({ components: 1, dry: ready(), exporting: false, written: false, cancelled: false, ...o });
    expect(at({ components: 0 })).toBe("idle");
    expect(at({ dry: { ...ready(), status: "computing" } })).toBe("computing");
    expect(at({})).toBe("ready");
    expect(at({ dry: ready(ringsMerged()) })).toBe("warning");
    expect(at({ dry: { status: "error", out: null, error: "x", key: "k" } })).toBe("error");
    expect(at({ exporting: true })).toBe("exporting");
    expect(at({ written: true })).toBe("written");
    expect(at({ cancelled: true })).toBe("cancelled");
  });

  it("counts, places and describes what was written, from the export's own answer", () => {
    const out = kitDry({ dry_run: false, files: kitDry().files!.map((f) => ({ ...f, path: `/tmp/kit/${f.path}` })) });
    expect(resultCounts(out)).toEqual({ files: 3, skipped: 1, approximated: 0 });
    expect(destinationOf(out, ["/Users/me/exports/kit-stl/body.stl"])).toBe("/Users/me/exports/kit-stl");
    expect(destinationOf(out, undefined)).toBe("/tmp/kit");
    expect(settingsLines(out, "Body tube and children")).toEqual([
      "Body tube and children",
      "One instance per fin set",
      "Print orientation · Tolerance 0.01 mm",
      "Cut tab slots · 0 mm clearance per side",
      "Minimum wall 0.8 mm · Bed 256 × 256 × 256 mm",
    ]);
  });

  it("offers fin options only when a fin set is in the export", () => {
    expect(holdsFins(index, ["body", "fins"])).toBe(true);
    expect(holdsFins(index, ["ring_fwd", "ring_aft"])).toBe(false);
  });

  it("offers slot controls for a parent its tabbed fins would cut, chosen or not (finding A11)", () => {
    const p = { includeChildren: false, merge: false };
    expect(slotOptions(index, ["body"], p)).toBe("controls");
    expect(slotOptions(index, ["body", "fins"], p)).toBe("controls");
    // Fins alone cut nothing; rings have no tab entering them.
    expect(slotOptions(index, ["fins"], p)).toBeNull();
    expect(slotOptions(index, ["ring_fwd"], p)).toBeNull();
    // Merged with their parent, the fins need no slot; the body merged with a ring still has them.
    expect(slotOptions(index, ["body", "fins"], { includeChildren: false, merge: true })).toBe("merged");
    expect(slotOptions(index, ["body"], { includeChildren: true, merge: true })).toBe("merged");
    expect(slotOptions(index, ["body", "ring_fwd"], { includeChildren: false, merge: true })).toBe("controls");
    // A fin set without a tab cuts nothing.
    const untabbed = componentIndex(KIT_COMPONENTS.map((c) => (c.id === "fins" ? ({ ...c, shape: { ...c.shape, tab: null } } as typeof c) : c)));
    expect(slotOptions(untabbed, ["body"], p)).toBeNull();
  });
});

describe("file card words", () => {
  it("names a STEP solid's faces by surface type in the kernel's order", () => {
    expect(surfaceWords({ cylinder: 2, plane: 3, revolution: 2 })).toBe("3 planes, 2 cylinders, 2 revolved");
    expect(surfaceWords({ bspline: 2, plane: 1 })).toBe("1 plane, 2 B-splines");
    expect(surfaceWords({ torus: 1, plane: 0 })).toBe("1 torus");
    expect(surfaceWords({})).toBeNull();
    expect(surfaceWords(undefined)).toBeNull();
  });

  it("counts a flat file's closed contours by layer", () => {
    const entities = [
      { layer: "HOLES", kind: "CIRCLE", count: 4 },
      { layer: "OUTLINE", kind: "CIRCLE", count: 1 },
    ];
    expect(contourWords(entities)).toBe("1 outline, 4 holes");
    expect(contourWords([{ layer: "OUTLINE", kind: "LWPOLYLINE", count: 1 }])).toBe("1 outline, 0 holes");
    expect(contourWords([])).toBeNull();
    expect(layerCounts(entities)).toEqual([
      { layer: "OUTLINE", text: "1 circle" },
      { layer: "HOLES", text: "4 circles" },
    ]);
  });
});

describe("a host's refusal", () => {
  const refusal = (format: string, names: readonly string[] | undefined) => (format === "step" ? "No STEP here." : names !== undefined && names.length > 1 ? "One file at a time." : null);

  it("disables the formats it refuses, with its reason", () => {
    const cards = formatCards(kitDry({ formats: [], writable_formats: [] }), refusal);
    expect(cards.find((c) => c.format === "step")).toMatchObject({ writable: false, reason: "No STEP here." });
    expect(cards.find((c) => c.format === "stl")).toMatchObject({ writable: true, reason: null });
  });

  it("disables the primary button for an export of several files", () => {
    const dry = { status: "ready" as const, out: kitDry(), error: null, key: "k" };
    expect(primaryAction({ components: 1, current: "k", dry, format: "stl", exporting: false, refusal })).toMatchObject({ disabled: true, reason: "One file at a time.", label: "Choose folder…" });
    expect(primaryAction({ components: 1, current: "k", dry, format: "stl", exporting: false }).disabled).toBe(false);
  });
});
