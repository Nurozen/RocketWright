/**
 * Dry-run answers for the Fabricate tests, shaped as the sidecar answers the
 * printable kit (`rw export stl --component body --children --dry-run
 * --json`), trimmed to three files, and the store and fake sidecar the
 * Fabricate and Quick export tests share. Test data only.
 */
import type { schema } from "@rw/contracts";
import type { RpcLike } from "../../state/rpc.ts";
import { createAppStore, type AppStore } from "../../state/store.ts";

/** A sha256 (or model hash) of one repeated character. */
export const sha = (c: string) => c.repeat(64);

/** An export approval: what a dry run on the model `hash` (one repeated character) bound `files` to. */
export const approvalOf = (files: string[], hash = "e") => ({ model_hash: sha(hash), files, options_digest: sha("d") });

/** The kit's tree as far as the panel reads it: the fins hang from the body with a tab that cuts it (R1.8). */
export const KIT_COMPONENTS = [
  { id: "body", name: "Body tube", containment: "axial", cut: false, shape: { type: "body_tube" } },
  { id: "fins", name: "Fins", parent: "body", containment: "surface", cut: false, shape: { type: "trapezoidal_fin_set", thickness: 0.003, tab: { height: 0.01, length: 0.04, offset: 0.01 } } },
  { id: "ring_fwd", name: "Forward ring", parent: "body", containment: "inner", cut: false, shape: { type: "centering_ring" } },
  { id: "ring_aft", name: "Aft ring", parent: "body", containment: "inner", cut: false, shape: { type: "centering_ring" } },
  { id: "chute", name: "Parachute", parent: "body", containment: "inner", cut: false, shape: { type: "parachute" } },
] as unknown as schema.EvalComponent[];

const FORMATS: schema.ExportFormatAvailability[] = [
  { format: "stl", writable: true },
  { format: "3mf", writable: true },
  { format: "step", writable: false, reason: "This build cannot write STEP" },
  { format: "dxf", writable: false, reason: "DXF and SVG require flat parts" },
  { format: "svg", writable: false, reason: "DXF and SVG require flat parts" },
];

export const OPTIONS: schema.ExportOptionsUsed = { placement: "print", tolerance_mm: 0.01, tab_slots: true, slot_clearance_mm: 0, instances: "one", merge: false, include_children: true, min_wall_mm: 0.8, bed_mm: [256, 256, 256] };

/** What this build can write, as `writable_formats` lists it. */
export const WRITABLE: schema.ExportFormat[] = ["ork", "rasp", "glb", "stl", "csv", "3mf"];

/** Body and children as STL: three files, the parachute skipped. */
export function kitDry(over: Partial<schema.ExportOut> = {}): schema.ExportOut {
  return {
    path: "body.stl",
    bytes: 66684,
    sha256: sha("a"),
    dry_run: true,
    skipped: ["chute"],
    files: [
      { path: "body.stl", bytes: 66684, sha256: sha("a"), component_ids: ["body"], solids: ["body"] },
      { path: "fins.stl", bytes: 1484, sha256: sha("b"), component_ids: ["fins"], solids: ["fins"] },
      { path: "ring_fwd.stl", bytes: 103884, sha256: sha("c"), component_ids: ["ring_fwd"], solids: ["ring_fwd"] },
    ],
    solids: [
      { name: "body", component_ids: ["body"], size_mm: [98, 98, 240], min_mm: [-49, -49, 0], max_mm: [49, 49, 240], volume_mm3: 143645.452579, parts: 1, triangles: 1332, cuts: 0, tab_slots: 3 },
      { name: "fins", component_ids: ["fins"], size_mm: [100, 84, 3], min_mm: [-50, -42, 0], max_mm: [50, 42, 3], volume_mm3: 17520, parts: 1, triangles: 28, cuts: 0, tab_slots: 0 },
      { name: "ring_fwd", component_ids: ["ring_fwd"], size_mm: [94, 94, 6.001714], min_mm: [-47, -47, 0], max_mm: [47, 47, 6.001714], volume_mm3: 30250.634911, parts: 1, triangles: 2076, cuts: 3, tab_slots: 0 },
    ],
    skipped_reasons: [{ id: "chute", reason: "A parachute has no solid to export." }],
    options: OPTIONS,
    formats: FORMATS,
    writable_formats: WRITABLE,
    ...over,
  };
}

/** The two rings merged: one file, two loose parts, the loose-parts warning. */
export function ringsMerged(): schema.ExportOut {
  return {
    path: "ring_fwd-merged.stl",
    bytes: 166284,
    sha256: sha("d"),
    dry_run: true,
    files: [{ path: "ring_fwd-merged.stl", bytes: 166284, sha256: sha("d"), component_ids: ["ring_fwd", "ring_aft"], solids: ["ring_fwd-merged"] }],
    solids: [{ name: "ring_fwd-merged", component_ids: ["ring_fwd", "ring_aft"], size_mm: [94, 94, 94], min_mm: [-47, -47, 0], max_mm: [47, 47, 94], volume_mm3: 65075.196938, parts: 2, triangles: 3324, cuts: 3, tab_slots: 0 }],
    // The engine's own wording (`rw_solid::diag::export_warnings`); the app rewords it.
    diagnostics: [{ code: "RW-W302", severity: "warning", path: "/c/ring_fwd", message: "`ring_fwd-merged` is 2 separate pieces because `ring_fwd` and `ring_aft` do not touch", hint: "export them without merge, one part each, or move them so they overlap" }],
    options: { ...OPTIONS, merge: true, include_children: false },
    formats: FORMATS,
    writable_formats: WRITABLE,
  };
}

/** A store with project `p` open on `components` (the kit's, unless given), model `h1`. */
export function storeWith(components: schema.EvalComponent[] = KIT_COMPONENTS): AppStore {
  const store = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-test" }) as never });
  store.setState((s) => ({ ...s, project: { ...s.project, projectId: "p", connection: "open", snapshot: { evaluated: { model_hash: "h1", components } } as never } }));
  return store;
}

/** One `export.file` call the test answers. */
export interface ExportCall {
  params: Record<string, unknown>;
  resolve: (out: schema.ExportOut) => void;
  reject: (e: unknown) => void;
}

/**
 * A client whose `export.file` answers only when the test says so (`calls`);
 * `export.preview` answers at once with `preview` and is recorded
 * (`previews`); any other method answers `other`.
 */
export function fakeExportClient({ preview, other }: { preview: () => unknown; other: unknown }) {
  const calls: ExportCall[] = [];
  const previews: Record<string, unknown>[] = [];
  const client = {
    hello: { coreVersion: "0.0.0-test" },
    on: () => () => undefined,
    onClose: () => () => undefined,
    close: () => undefined,
    call: (method: string, params: Record<string, unknown>) => {
      if (method === "export.preview") {
        previews.push(params);
        return Promise.resolve(preview());
      }
      if (method !== "export.file") return Promise.resolve(other);
      return new Promise((resolve, reject) => calls.push({ params, resolve, reject }));
    },
  } as unknown as RpcLike;
  return { client, calls, previews };
}
