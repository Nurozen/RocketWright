/**
 * Requests are held to their method's fields. Each builder copies only the
 * fields it knows into a fresh object for the sidecar, so a misspelled
 * `dryRun` would vanish before Rust's `deny_unknown_fields` could see it, and
 * `export.file` would write. `checkFields` (which the server runs for every
 * method, see `rpc-fields.test.ts`) answers `invalid_params` instead.
 */
import { describe, expect, it } from "vitest";
import type { JsonObject, RpcMethod, schema } from "@rw/contracts";
import { RpcFail } from "../src/rpc/errors.ts";
import { cfdImportArgs, checkFields, componentFacesArgs, componentOutlinesArgs, componentRemoveArgs, exportFileArgs, exportPreviewArgs, importFileArgs, libraryQuery, motorSearchArgs, motorShowArgs, partDraftArgs, partEditArgs, partGetArgs, partHelpArgs, partImportBodyArgs, partMeasureArgs, partNamesArgs, partSketchArgs, projectCreateArgs, renderArgs, thrustcurveFetchQuery, thrustcurveSearchQuery } from "../src/rpc/params.ts";

const projectId = "p1";

/** Each builder with a request it takes as it is. */
const BUILDERS: readonly [RpcMethod, (p: JsonObject) => unknown, JsonObject][] = [
  ["export.file", exportFileArgs, { projectId, format: "stl", path: "exports/", components: ["fins"], dry_run: true }],
  ["export.preview", exportPreviewArgs, { projectId, format: "stl", components: ["fins"], path: "exports/", dry_run: true }],
  ["export.preview", exportPreviewArgs, { projectId, format: "3mf", part: "sled", placement: "print", bed: ["256 mm", "256 mm", "256 mm"], dry_run: true }],
  ["project.create", projectCreateArgs, { name: "Rocket", location: "/tmp", template: "sample" }],
  ["library.search", libraryQuery, { projectId, kind: "preset", limit: 10 }],
  ["motor.thrustcurveSearch", thrustcurveSearchQuery, { projectId, query: "C6" }],
  ["motor.thrustcurveFetch", thrustcurveFetchQuery, { projectId, motor: "C6", dry_run: true }],
  ["component.remove", componentRemoveArgs, { projectId, id: "fins", recursive: true, label: "Delete Fins" }],
  ["part.get", partGetArgs, { projectId, part: "sled", outline: true, meshes: true }],
  ["part.edit", partEditArgs, { projectId, part: "sled", ops: [{ op: "set_param", name: "length", value: "150 mm" }], label: "Longer sled" }],
  ["part.measure", partMeasureArgs, { projectId, part: "sled", a: { edge: [0, 0, 3] }, b: { face: "f2:end" } }],
  ["part.names", partNamesArgs, { projectId, part: "sled", kind: "face", limit: 1000 }],
  ["component.faces", componentFacesArgs, { projectId, component: "airframe" }],
  ["component.outlines", componentOutlinesArgs, { projectId, component: "airframe", part: "sled", feature: "f1", sketch: { on: { plane: "yz" } } }],
  ["part.importBody", partImportBodyArgs, { projectId, path: "~/battery.step", id: "battery", replace: true, dry_run: true }],
  ["part.sketch", partSketchArgs, { projectId, part: "sled", feature: "f1", sketch: { on: { plane: "xy" } }, drag: { of: "p1", to: [1, 2] } }],
  ["part.sketch", partSketchArgs, { projectId, part: "sled", sketch: { on: { plane: "xy" } }, after: "f1", before: "f2", tool: { do: "split", of: "l1", at: [[1, 2]] }, place: true }],
  ["part.sketch", partSketchArgs, { projectId, part: "sled", drawing: "0123456789abcdef01234567", drag: { of: "p1", from: [0, 0], to: [1, 2] } }],
  ["part.help", partHelpArgs, { projectId, topic: "fillet" }],
  ["part.draft", partDraftArgs, { projectId, parts: ["sled"] }],
  ["import.file", importFileArgs, { projectId, path: "a.eng", kind: "motor" }],
  ["render", renderArgs, { projectId, view: "iso" }],
  ["motor.search", motorSearchArgs, { projectId, query: "C6" }],
  ["motor.show", motorShowArgs, { projectId, id: "generic:C6" }],
  ["cfd.import", cfdImportArgs, { projectId, path: "cfd.csv", dry_run: true }],
];

function refusal(fn: () => unknown): RpcFail {
  try {
    fn();
  } catch (e) {
    if (e instanceof RpcFail) return e;
    throw e;
  }
  throw new Error("expected the builder to refuse the request");
}

it("a picture is asked for with everything the caller said of it", () => {
  const said = { view: "side", camera: { height_mm: 40 }, section: { normal: [0, -1, 0] }, isolate: ["sled"], hide: ["lid"], clear: ["bay"], look: "night" };
  expect(renderArgs({ projectId, ...said, compare: null })).toEqual(said);
});

describe("RPC params refuse unknown fields", () => {
  for (const [method, build, ok] of BUILDERS) {
    it(`${method} takes its own fields and refuses any other`, () => {
      expect(() => checkFields(method, ok)).not.toThrow();
      expect(() => build(ok)).not.toThrow();
      for (const extra of ["dryRun", "DRY_RUN", "componets", "extra"]) {
        const e = refusal(() => checkFields(method, { ...ok, [extra]: true }));
        expect(e.code, `${method} ${extra}`).toBe("invalid_params");
        expect(e.message).toContain(extra);
      }
    });
  }

  it("part.edit passes the ops on as they are, and refuses a request without any", () => {
    const ops = [{ op: "create_part", name: "Bracket" }];
    expect(partEditArgs({ projectId, part: "bracket", ops, if_revision: null, dry_run: false })).toEqual({ part: "bracket", ops });
    expect(refusal(() => partEditArgs({ projectId, part: "bracket", ops: [] })).code).toBe("invalid_params");
    expect(refusal(() => partEditArgs({ projectId, part: "bracket", ops: [{ name: "x" }] })).code).toBe("invalid_params");
    expect(refusal(() => checkFields("part.edit", { projectId, part: "bracket", ops, confirm_delete: true })).message).toBe("confirm_delete: unknown field");
  });

  it("part.measure passes references on as they are, and refuses one that is not an object or a density that is none", () => {
    expect(partMeasureArgs({ projectId, part: "sled", a: { body: "f2" }, b: null, density_kg_m3: 1240 })).toEqual({ part: "sled", a: { body: "f2" }, density_kg_m3: 1240 });
    expect(refusal(() => partMeasureArgs({ projectId, part: "sled", a: "f2" })).code).toBe("invalid_params");
    expect(refusal(() => partMeasureArgs({ projectId, part: "sled", density_kg_m3: 0 })).code).toBe("invalid_params");
  });

  it("part.sketch passes the sketch, the tool and the drag on as they are, and refuses any as anything but an object", () => {
    expect(partSketchArgs({ projectId, part: "sled", feature: "f1", sketch: null, drag: null })).toEqual({ part: "sled", feature: "f1" });
    expect(refusal(() => partSketchArgs({ projectId, part: "sled" })).code).toBe("invalid_params");
    expect(refusal(() => partSketchArgs({ projectId, part: "sled", feature: "f1", sketch: [] })).code).toBe("invalid_params");
    expect(refusal(() => partSketchArgs({ projectId, part: "sled", feature: "f1", drag: "p1" })).code).toBe("invalid_params");
    expect(refusal(() => partSketchArgs({ projectId, part: "sled", feature: "f1", tool: "trim" })).code).toBe("invalid_params");
    expect(refusal(() => partSketchArgs({ projectId, part: "sled", feature: "f1", place: "yes" })).code).toBe("invalid_params");
  });

  it("part.sketch takes a sketch the part does not have, with its place in the list", () => {
    const said = { part: "sled", sketch: { on: { face: "f2:end" } }, after: "f2", tool: { do: "trim", of: "l1", at: [1, 2] }, place: true };
    expect(partSketchArgs({ projectId, ...said, feature: null, before: null, drag: null })).toEqual(said);
  });

  it("part.help asks for the schema the dialogs are made from, of a topic only", () => {
    expect(partHelpArgs({ projectId, topic: "fillet" })).toEqual({ topic: "fillet", schema: true });
    expect(partHelpArgs({ projectId, topics: ["fillet", "hole"] })).toEqual({ topics: ["fillet", "hole"], schema: true });
    expect(() => partHelpArgs({ projectId, topics: "fillet" })).toThrow("topics");
    expect(partHelpArgs({ projectId })).toEqual({});
  });

  it("export.file: a misspelled dryRun is refused, never dropped into a write", () => {
    const e = refusal(() => checkFields("export.file", { projectId, format: "stl", components: ["fins"], path: "exports/fins.stl", dryRun: true }));
    expect(e.message).toBe("dryRun: unknown field");
  });

  it("export.file passes a custom part's id on and refuses one that is not text", () => {
    const request = { projectId, format: "step", path: "exports/shroud.step", part: "shroud" };
    expect(exportFileArgs(request)).toEqual({ format: "step", path: "exports/shroud.step", part: "shroud" });
    expect(refusal(() => exportFileArgs({ ...request, part: 3 })).code).toBe("invalid_params");
  });

  it("export.file passes every field it takes on, and export.preview all but those of a write", () => {
    // `Required`: a field added to the contract does not compile until it is here.
    const all: Required<schema.ExportFileIn> = {
      format: "step",
      path: "exports/all.step",
      config: "default",
      run: "r1",
      allow_outside: true,
      part: "sled",
      assembly: true,
      components: ["payload_tube", "carrier"],
      include_children: true,
      merge: true,
      instances: "all",
      placement: "design",
      tolerance: "0.1 mm",
      tab_slots: false,
      slot_clearance: "0.2 mm",
      min_wall: "0.8 mm",
      bed: ["220 mm", "220 mm", "250 mm"],
      dry_run: true,
      approved: { model_hash: "0".repeat(64), files: ["all.step"], options_digest: "1".repeat(64) },
    };
    const request = { ...all, projectId } as unknown as JsonObject;
    expect(() => checkFields("export.file", request)).not.toThrow();
    expect(exportFileArgs(request)).toEqual(all);
    const { path: _path, allow_outside: _outside, dry_run: _dry, approved: _approved, ...shown } = all;
    expect(exportPreviewArgs(request)).toEqual(shown);
    expect(refusal(() => exportFileArgs({ ...request, assembly: "yes" })).code).toBe("invalid_params");
  });

  it("an absent (undefined) field is not a field", () => {
    const p = { name: "Rocket", location: undefined, template: undefined, other: undefined } as unknown as JsonObject;
    expect(() => checkFields("project.create", p)).not.toThrow();
    expect(projectCreateArgs(p)).toEqual({ name: "Rocket" });
  });

  it("nested objects are held to their fields too", () => {
    expect(refusal(() => projectCreateArgs({ name: "Rocket", source: { ork: "a.ork", extra: 1 } })).code).toBe("invalid_params");
    expect(refusal(() => exportFileArgs({ projectId, format: "stl", path: "x/", approved: { model_hash: "0".repeat(64), files: ["a.stl"], extra: 1 } })).code).toBe("invalid_params");
  });

  it("export.file keeps an approval's options digest and refuses a malformed one", () => {
    const approved = { model_hash: "0".repeat(64), files: ["fins.stl"], options_digest: "1".repeat(64) };
    expect(exportFileArgs({ projectId, format: "stl", path: "x/", approved }).approved).toEqual(approved);
    expect(refusal(() => exportFileArgs({ projectId, format: "stl", path: "x/", approved: { ...approved, options_digest: "abc" } })).message).toContain("options_digest");
    // The sidecar requires it: missing, it is refused here in words, not by the sidecar's parser.
    const { options_digest: _digest, ...bare } = approved;
    expect(refusal(() => exportFileArgs({ projectId, format: "stl", path: "x/", approved: bare })).message).toBe("approved.options_digest: expected the dry run's digest");
  });
});
