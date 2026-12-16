/** Runtime checks for IF10 request params (the wire is untrusted JSON). */
import { APPROVAL_HASH, copyApproval, EXPORT_APPROVAL_FIELDS, EXPORT_FILE_TYPES, PROJECT_TEMPLATES, type ExportPreviewIn, type JsonObject, type PageId, type PatchOp, type ProjectCreateParams, type ProjectTemplate, type schema } from "@rw/contracts";
import type { ProjectCreateArgs } from "../project/create.ts";
import { RpcFail } from "./errors.ts";

export const PAGE_IDS: readonly PageId[] = ["assembly", "components", "configurations", "fabricate", "results", "liquid", "propulsion-sim"];

export function isObject(v: unknown): v is JsonObject {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

export function str(p: JsonObject, key: string): string {
  const v = p[key];
  if (typeof v !== "string" || v === "") throw new RpcFail("invalid_params", `${key}: expected a non-empty string`);
  return v;
}

export function optStr(p: JsonObject, key: string): string | undefined {
  return p[key] === undefined || p[key] === null ? undefined : str(p, key);
}

export function optBool(p: JsonObject, key: string): boolean | undefined {
  const v = p[key];
  if (v === undefined) return undefined;
  if (typeof v !== "boolean") throw new RpcFail("invalid_params", `${key}: expected a boolean`);
  return v;
}

/**
 * Refuses a field the method does not take. The builders
 * below copy only the fields they know into a fresh object for the sidecar,
 * so without this a misspelled option (`dryRun` for `dry_run`) would be
 * dropped before Rust's `deny_unknown_fields` saw it, and the request would
 * run without it: an export meant as a dry run would write. An absent
 * (`undefined`) field is not a field.
 */
export function onlyFields(p: JsonObject, fields: readonly string[], where = ""): void {
  const extra = Object.keys(p).find((k) => p[k] !== undefined && !fields.includes(k));
  if (extra !== undefined) throw new RpcFail("invalid_params", `${where}${extra}: unknown field`);
}

/** The field names of a params type, from an object that must name every one of them: a field added to the contract fails to compile until it is listed. */
const fieldsOf = <T>(all: Record<keyof T, true>): readonly string[] => Object.keys(all);

/** Every project method names its project. */
const PROJECT = ["projectId"] as const;

export function patchOps(p: JsonObject): PatchOp[] {
  const ops = p.ops;
  if (!Array.isArray(ops) || ops.length === 0 || !ops.every((o) => isObject(o) && typeof o.op === "string" && typeof o.path === "string")) {
    throw new RpcFail("invalid_params", "ops: expected a non-empty array of patch ops");
  }
  return ops as unknown as PatchOp[];
}

const NAME_MAX_BYTES = 255;

/** A project name, which is also its folder's: one path segment, trimmed. A leading dot would hide the folder. */
function projectName(p: JsonObject): string {
  const name = str(p, "name").trim();
  if (name === "") throw new RpcFail("invalid_params", "name: expected a non-empty string");
  // eslint-disable-next-line no-control-regex
  if (name.startsWith(".") || /[/\\\u0000-\u001f\u007f]/.test(name)) throw new RpcFail("invalid_params", "name: cannot start with a dot or contain a slash, a backslash or a control character");
  if (Buffer.byteLength(name) > NAME_MAX_BYTES) throw new RpcFail("invalid_params", `name: at most ${NAME_MAX_BYTES} bytes`);
  return name;
}

/** `project.create` params. */
export function projectCreateArgs(p: JsonObject): ProjectCreateArgs {
  onlyFields(p, fieldsOf<ProjectCreateParams>({ name: true, location: true, template: true, source: true, displayUnits: true }));
  const out: ProjectCreateArgs = { name: projectName(p) };
  const location = optStr(p, "location");
  if (location !== undefined) out.location = location;
  if (p.template !== undefined && p.template !== null) {
    if (typeof p.template !== "string" || !(PROJECT_TEMPLATES as readonly string[]).includes(p.template)) throw new RpcFail("invalid_params", `template: expected ${PROJECT_TEMPLATES.join("|")}`);
    out.template = p.template as ProjectTemplate;
  }
  if (p.source !== undefined && p.source !== null) {
    if (!isObject(p.source)) throw new RpcFail("invalid_params", "source: expected {ork}");
    onlyFields(p.source, ["ork"], "source.");
    out.ork = str(p.source, "ork");
  }
  if (p.displayUnits !== undefined && p.displayUnits !== null) {
    if (!isObject(p.displayUnits) || !Object.values(p.displayUnits).every((u) => typeof u === "string")) throw new RpcFail("invalid_params", "displayUnits: expected an object of strings");
    out.displayUnits = p.displayUnits as Record<string, string>;
  }
  return out;
}

const LIB_KINDS = ["component", "material", "preset", "motor"] as const;

interface LibraryQuery {
  query?: string;
  kind?: (typeof LIB_KINDS)[number];
  manufacturer?: string;
  component_type?: string;
  limit?: number;
  offset?: number;
}

const U32_MAX = 0xffff_ffff;

/** `library.search` params: optional query, kind, manufacturer, component_type, limit (1..500), and offset. */
export function libraryQuery(p: JsonObject): LibraryQuery {
  onlyFields(p, [...PROJECT, ...fieldsOf<schema.LibrarySearchIn>({ query: true, kind: true, manufacturer: true, component_type: true, limit: true, offset: true })]);
  const out: LibraryQuery = {};
  for (const key of ["query", "manufacturer", "component_type"] as const) {
    const value = p[key];
    if (value === undefined || value === null) continue;
    if (typeof value !== "string") throw new RpcFail("invalid_params", `${key}: expected a string`);
    if (value.trim() !== "") out[key] = value;
  }
  if (p.kind !== undefined && p.kind !== null) {
    if (typeof p.kind !== "string" || !(LIB_KINDS as readonly string[]).includes(p.kind)) throw new RpcFail("invalid_params", `kind: expected ${LIB_KINDS.join("|")}`);
    out.kind = p.kind as (typeof LIB_KINDS)[number];
  }
  if (p.limit !== undefined && p.limit !== null) {
    if (typeof p.limit !== "number" || !Number.isInteger(p.limit) || p.limit < 1 || p.limit > 500) throw new RpcFail("invalid_params", "limit: expected an integer 1..500");
    out.limit = p.limit;
  }
  if (p.offset !== undefined && p.offset !== null) {
    if (typeof p.offset !== "number" || !Number.isInteger(p.offset) || p.offset < 0 || p.offset > U32_MAX) throw new RpcFail("invalid_params", "offset: expected a non-negative integer");
    out.offset = p.offset;
  }
  return out;
}

/** `motor.thrustcurveSearch` params: optional strings and a limit (1..100). */
export function thrustcurveSearchQuery(p: JsonObject): { query?: string; manufacturer?: string; diameter?: string; impulse_class?: string; limit?: number } {
  onlyFields(p, [...PROJECT, "query", "manufacturer", "diameter", "impulse_class", "limit"]);
  const out: { query?: string; manufacturer?: string; diameter?: string; impulse_class?: string; limit?: number } = {};
  for (const k of ["query", "manufacturer", "diameter", "impulse_class"] as const) {
    const v = p[k];
    if (v === undefined || v === null) continue;
    if (typeof v !== "string") throw new RpcFail("invalid_params", `${k}: expected a string`);
    if (v.trim() !== "") out[k] = v.trim();
  }
  if (p.limit !== undefined && p.limit !== null) {
    if (typeof p.limit !== "number" || !Number.isInteger(p.limit) || p.limit < 1 || p.limit > 100) throw new RpcFail("invalid_params", "limit: expected an integer 1..100");
    out.limit = p.limit;
  }
  return out;
}

/** `motor.thrustcurveFetch` params: a motor id or designation, optional manufacturer, format eng|rse, dry_run. */
export function thrustcurveFetchQuery(p: JsonObject): { motor: string; manufacturer?: string; format?: "eng" | "rse"; dry_run?: boolean } {
  onlyFields(p, [...PROJECT, "motor", "manufacturer", "format", "dry_run"]);
  const out: { motor: string; manufacturer?: string; format?: "eng" | "rse"; dry_run?: boolean } = { motor: str(p, "motor") };
  const manufacturer = optStr(p, "manufacturer");
  if (manufacturer !== undefined) out.manufacturer = manufacturer;
  if (p.format !== undefined && p.format !== null) {
    if (p.format !== "eng" && p.format !== "rse") throw new RpcFail("invalid_params", "format: expected eng|rse");
    out.format = p.format;
  }
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  return out;
}

/** `component.remove` params for the sidecar's `component_remove`; `label` names the history step. */
export function componentRemoveArgs(p: JsonObject): schema.ComponentRemoveIn {
  onlyFields(p, [...PROJECT, "label", ...fieldsOf<schema.ComponentRemoveIn>({ id: true, also: true, recursive: true, dry_run: true })]);
  const out: schema.ComponentRemoveIn = { id: str(p, "id") };
  if (p.also !== undefined && p.also !== null) {
    if (!Array.isArray(p.also) || !p.also.every((v) => typeof v === "string")) throw new RpcFail("invalid_params", "also: expected an array of part ids");
    if (p.also.length > 0) out.also = p.also as string[];
  }
  if (optBool(p, "recursive") === true) out.recursive = true;
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  return out;
}

const IMPORT_KINDS: readonly schema.ImportKind[] = ["ork", "motor"];

/** `import.file` params. `path` may be anywhere: an import only reads it (D18). */
export function importFileArgs(p: JsonObject): schema.ImportFileIn {
  onlyFields(p, [...PROJECT, ...fieldsOf<schema.ImportFileIn>({ path: true, kind: true, dry_run: true })]);
  const kind = p.kind;
  if (typeof kind !== "string" || !(IMPORT_KINDS as readonly string[]).includes(kind)) throw new RpcFail("invalid_params", `kind: expected ${IMPORT_KINDS.join("|")}`);
  const out: schema.ImportFileIn = { path: str(p, "path"), kind: kind as schema.ImportKind };
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  return out;
}

/** Every format the contract names: the table is keyed by `ExportFormat`, so a new one cannot be left out. */
const EXPORT_FORMATS = Object.keys(EXPORT_FILE_TYPES) as schema.ExportFormat[];
const EXPORT_INSTANCES: readonly schema.ExportInstances[] = ["one", "all"];
const EXPORT_PLACEMENTS: readonly schema.ExportPlacement[] = ["print", "design"];

function optEnum<T extends string>(p: JsonObject, key: string, values: readonly T[]): T | undefined {
  const v = p[key];
  if (v === undefined || v === null) return undefined;
  if (typeof v !== "string" || !(values as readonly string[]).includes(v)) throw new RpcFail("invalid_params", `${key}: expected ${values.join("|")}`);
  return v as T;
}

/** A length as the model writes it: a unit string (`"0.2 mm"`) or a bare 0. The sidecar parses it and checks its range. */
function length(v: unknown, key: string): string | 0 {
  if (v === 0 || (typeof v === "string" && v.trim() !== "")) return v;
  throw new RpcFail("invalid_params", `${key}: expected a length such as "0.2 mm"`);
}

function optLength(p: JsonObject, key: string): string | 0 | undefined {
  const v = p[key];
  return v === undefined || v === null ? undefined : length(v, key);
}

const EXPORT_FILE_FIELDS = [
  ...PROJECT,
  ...fieldsOf<schema.ExportFileIn>({
    format: true,
    path: true,
    config: true,
    run: true,
    allow_outside: true,
    components: true,
    include_children: true,
    merge: true,
    instances: true,
    placement: true,
    tolerance: true,
    tab_slots: true,
    slot_clearance: true,
    min_wall: true,
    bed: true,
    dry_run: true,
    approved: true,
  }),
];

/**
 * `export.file` params; whether this socket may set `allow_outside` is the handler's call.
 * The part options pass through as given: the sidecar decides which apply and what they default to.
 * Only a dry run may leave `path` out, since it writes nothing.
 */
export function exportFileArgs(p: JsonObject): schema.ExportFileIn {
  onlyFields(p, EXPORT_FILE_FIELDS);
  const format = p.format;
  if (typeof format !== "string" || !(EXPORT_FORMATS as readonly string[]).includes(format)) throw new RpcFail("invalid_params", `format: expected ${EXPORT_FORMATS.join("|")}`);
  const dryRun = optBool(p, "dry_run") === true;
  const out: schema.ExportFileIn = { format: format as schema.ExportFormat };
  const path = dryRun ? optStr(p, "path") : str(p, "path");
  if (path !== undefined) out.path = path;
  const config = optStr(p, "config");
  if (config !== undefined) out.config = config;
  const run = optStr(p, "run");
  if (run !== undefined) out.run = run;
  if (optBool(p, "allow_outside") === true) out.allow_outside = true;
  const components = p.components;
  if (components !== undefined && components !== null) {
    if (!Array.isArray(components) || !components.every((id) => typeof id === "string" && id !== "")) throw new RpcFail("invalid_params", "components: expected an array of component ids");
    if (components.length > 0) out.components = components as string[];
  }
  if (optBool(p, "include_children") === true) out.include_children = true;
  if (optBool(p, "merge") === true) out.merge = true;
  const instances = optEnum(p, "instances", EXPORT_INSTANCES);
  if (instances !== undefined) out.instances = instances;
  const placement = optEnum(p, "placement", EXPORT_PLACEMENTS);
  if (placement !== undefined) out.placement = placement;
  for (const key of ["tolerance", "slot_clearance", "min_wall"] as const) {
    const v = optLength(p, key);
    if (v !== undefined) out[key] = v;
  }
  // `false` is the meaningful value here, so it is kept.
  const tabSlots = p.tab_slots === null ? undefined : optBool(p, "tab_slots");
  if (tabSlots !== undefined) out.tab_slots = tabSlots;
  const bed = p.bed;
  if (bed !== undefined && bed !== null) {
    if (!Array.isArray(bed) || bed.length !== 3) throw new RpcFail("invalid_params", "bed: expected three lengths, [x, y, z]");
    out.bed = [length(bed[0], "bed"), length(bed[1], "bed"), length(bed[2], "bed")];
  }
  const approved = p.approved;
  if (approved !== undefined && approved !== null) out.approved = exportApproval(approved);
  if (dryRun) out.dry_run = true;
  return out;
}

/**
 * `approved`: the dry run's `approval` sent back: its
 * `model_hash`, `files` and, from a sidecar that binds the options,
 * `options_digest`. Checked here as strictly as the other options, so a
 * malformed one is refused at the socket instead of reaching the sidecar.
 */
function exportApproval(v: unknown): schema.ExportApproval {
  if (typeof v !== "object" || v === null || Array.isArray(v)) throw new RpcFail("invalid_params", "approved: expected the dry run's approval, {model_hash, files, options_digest}");
  const o = v as Record<string, unknown>;
  onlyFields(o as JsonObject, EXPORT_APPROVAL_FIELDS, "approved.");
  if (typeof o.model_hash !== "string" || !APPROVAL_HASH.test(o.model_hash)) throw new RpcFail("invalid_params", "approved.model_hash: expected the model's hash");
  const files = o.files;
  if (!Array.isArray(files) || !files.every((f) => typeof f === "string" && f !== "")) throw new RpcFail("invalid_params", "approved.files: expected an array of file names");
  if (typeof o.options_digest !== "string" || !APPROVAL_HASH.test(o.options_digest)) throw new RpcFail("invalid_params", "approved.options_digest: expected the dry run's digest");
  return copyApproval(o as unknown as schema.ExportApproval);
}

/**
 * `export.preview` params: the same checks as a dry run of `export.file`, less what only a write uses.
 * `path`, `allow_outside`, `dry_run` and `approved` are dropped rather than refused, so the page can send its dry-run request as it is.
 */
export function exportPreviewArgs(p: JsonObject): ExportPreviewIn {
  const { path: _path, allow_outside: _outside, dry_run: _dry, approved: _approved, ...rest } = exportFileArgs({ ...p, dry_run: true });
  return rest;
}

const RENDER_VIEWS: readonly schema.View[] = ["profile", "fin", "stations", "anchors", "iso", "top", "side", "front", "rear", "exploded", "section"];
const RENDER_SCHEMES: readonly schema.RenderScheme[] = ["pbr", "check"];

function optDimension(p: JsonObject, key: "width" | "height"): number | undefined {
  const v = p[key];
  if (v === undefined || v === null) return undefined;
  if (typeof v !== "number" || !Number.isInteger(v) || v < 1) throw new RpcFail("invalid_params", `${key}: expected a positive integer`);
  return v;
}

/** `render` params for the sidecar's `render`. */
export function renderArgs(p: JsonObject): schema.RenderIn {
  onlyFields(p, [...PROJECT, ...fieldsOf<schema.RenderIn>({ view: true, config: true, explode: true, compare: true, width: true, height: true, scheme: true })]);
  const view = p.view;
  if (typeof view !== "string" || !(RENDER_VIEWS as readonly string[]).includes(view)) throw new RpcFail("invalid_params", `view: expected ${RENDER_VIEWS.join("|")}`);
  const out: schema.RenderIn = { view: view as schema.View };
  const config = optStr(p, "config");
  if (config !== undefined) out.config = config;
  const compare = optStr(p, "compare");
  if (compare !== undefined) out.compare = compare;
  if (p.explode !== undefined && p.explode !== null) {
    if (typeof p.explode !== "number" || p.explode < 0 || p.explode > 1) throw new RpcFail("invalid_params", "explode: expected a number 0..1");
    out.explode = p.explode;
  }
  const width = optDimension(p, "width");
  if (width !== undefined) out.width = width;
  const height = optDimension(p, "height");
  if (height !== undefined) out.height = height;
  if (p.scheme !== undefined && p.scheme !== null) {
    if (typeof p.scheme !== "string" || !(RENDER_SCHEMES as readonly string[]).includes(p.scheme)) throw new RpcFail("invalid_params", `scheme: expected ${RENDER_SCHEMES.join("|")}`);
    out.scheme = p.scheme as schema.RenderScheme;
  }
  return out;
}

/** `motor.search` params: blanks are ignored; quantities are unit strings (or `0`), as in `rw motor search`. */
export function motorSearchArgs(p: JsonObject): schema.MotorSearchIn {
  onlyFields(p, [...PROJECT, ...fieldsOf<schema.MotorSearchIn>({ query: true, class: true, diameter: true, min_impulse: true, max_impulse: true, limit: true })]);
  const out: schema.MotorSearchIn = {};
  for (const k of ["query", "class"] as const) {
    const v = p[k];
    if (v === undefined || v === null) continue;
    if (typeof v !== "string") throw new RpcFail("invalid_params", `${k}: expected a string`);
    if (v.trim() !== "") out[k] = v.trim();
  }
  for (const k of ["diameter", "min_impulse", "max_impulse"] as const) {
    const v = p[k];
    if (v === undefined || v === null) continue;
    if (v !== 0 && typeof v !== "string") throw new RpcFail("invalid_params", `${k}: expected a quantity string`);
    if (v === 0) out[k] = 0;
    else if (typeof v === "string" && v.trim() !== "") out[k] = v.trim();
  }
  if (p.limit !== undefined && p.limit !== null) {
    if (typeof p.limit !== "number" || !Number.isInteger(p.limit) || p.limit < 1 || p.limit > 500) throw new RpcFail("invalid_params", "limit: expected an integer 1..500");
    out.limit = p.limit;
  }
  return out;
}

/** `motor.show` params for the sidecar's `motor_show`. */
export function motorShowArgs(p: JsonObject): { id: string } {
  onlyFields(p, [...PROJECT, "id"]);
  return { id: str(p, "id") };
}

/** `cfd.import` params for the sidecar's `cfd_import`. */
export function cfdImportArgs(p: JsonObject): { path: string; study?: string; dry_run?: boolean } {
  onlyFields(p, [...PROJECT, "path", "study", "dry_run"]);
  const study = optStr(p, "study");
  if (p.dry_run !== undefined && typeof p.dry_run !== "boolean") throw new RpcFail("invalid_params", "dry_run: expected a boolean");
  return { path: str(p, "path"), ...(study === undefined ? {} : { study }), ...(p.dry_run === true ? { dry_run: true } : {}) };
}
