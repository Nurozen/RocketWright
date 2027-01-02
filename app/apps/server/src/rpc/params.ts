/** Runtime checks for IF10 request params (the wire is untrusted JSON). */
import { APPROVAL_HASH, copyApproval, EXPORT_APPROVAL_FIELDS, EXPORT_FILE_TYPES, PROJECT_TEMPLATES, type ExportPreviewIn, type JsonObject, type PageId, type PatchOp, type ProjectTemplate, type RpcMethod, type RpcParams, type schema } from "@rw/contracts";
import type { ProjectCreateArgs } from "../project/create.ts";
import { RpcFail } from "./errors.ts";

export const PAGE_IDS: readonly PageId[] = ["assembly", "components", "configurations", "parts", "fabricate", "results", "liquid", "propulsion-sim"];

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
 * Refuses a field the request does not take. Handlers and the builders below
 * read only the fields they know, so without this a misspelled option
 * (`dryRun` for `dry_run`) would be dropped before anything saw it, and the
 * request would run without it: a dry run would apply its change. An absent
 * (`undefined`) field is not a field.
 */
export function onlyFields(p: JsonObject, fields: readonly string[], where = ""): void {
  const extra = Object.keys(p).find((k) => p[k] !== undefined && !fields.includes(k));
  if (extra !== undefined) throw new RpcFail("invalid_params", `${where}${extra}: unknown field`);
}

/** Every key of every member of a union (`keyof` of a union keeps only the shared ones). */
type KeysOf<T> = T extends unknown ? keyof T & string : never;

/** Names every field of a params type: a field added to the contract fails to compile until it is listed here, and one it does not have fails too. */
type FieldSet<T> = Record<KeysOf<T>, true>;

/** `export.file`'s fields. `export.preview` takes the same request and drops what only a write uses. */
const EXPORT_FILE_FIELDS: FieldSet<RpcParams<"export.file">> = {
  projectId: true,
  format: true,
  path: true,
  config: true,
  run: true,
  allow_outside: true,
  part: true,
  assembly: true,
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
};

/** The top-level fields each RPC method takes, keyed by every method of the contract. */
const FIELD_SETS: { [M in RpcMethod]: FieldSet<RpcParams<M>> } = {
  "project.list": {},
  "project.open": { dir: true },
  "project.close": { projectId: true },
  "project.create": { name: true, location: true, template: true, source: true, displayUnits: true },
  "project.inspect": { dir: true },
  "project.defaults": {},
  "project.rename": { projectId: true, name: true },
  "project.restartSidecar": { projectId: true },
  "project.subscribe": { projectId: true },
  "project.unsubscribe": { subscriptionId: true },
  "model.patch": { projectId: true, ops: true, dry_run: true, solids: true, label: true },
  "model.get": { projectId: true, version: true, config: true },
  "check.run": { projectId: true, config: true, strict: true },
  "sim.run": { projectId: true, sim: true, force: true },
  "job.cancel": { projectId: true, jobId: true },
  "history.compare": { projectId: true, a: true, b: true },
  "history.tag": { projectId: true, name: true, version: true },
  "history.restore": { projectId: true, version: true, dry_run: true },
  "library.search": { projectId: true, query: true, kind: true, manufacturer: true, component_type: true, limit: true, offset: true },
  "thumb.get": { projectId: true, model_hash: true },
  "thumb.put": { projectId: true, model_hash: true, id: true, png_base64: true },
  "engine.design": { projectId: true, engine: true },
  "engine.simulate": { projectId: true, engine: true, duration: true },
  "cfd.import": { projectId: true, path: true, study: true, dry_run: true },
  "cfd.list": { projectId: true },
  "motor.thrustcurveSearch": { projectId: true, query: true, manufacturer: true, diameter: true, impulse_class: true, limit: true },
  "motor.thrustcurveFetch": { projectId: true, motor: true, manufacturer: true, format: true, dry_run: true },
  "component.remove": { projectId: true, id: true, also: true, recursive: true, dry_run: true, label: true },
  "part.list": { projectId: true },
  "part.get": { projectId: true, part: true, feature: true, outline: true, meshes: true },
  "part.edit": { projectId: true, part: true, ops: true, if_revision: true, expect: true, dry_run: true, allow_errors: true, label: true },
  "part.measure": { projectId: true, part: true, a: true, b: true, density_kg_m3: true },
  "part.names": { projectId: true, part: true, kind: true, feature: true, body: true, text: true, offset: true, limit: true },
  "component.faces": { projectId: true, component: true },
  "component.outlines": { projectId: true, component: true, part: true, feature: true, sketch: true, after: true, before: true },
  "part.importBody": { projectId: true, path: true, id: true, replace: true, dry_run: true },
  "part.sketch": { projectId: true, part: true, feature: true, sketch: true, drawing: true, tool: true, drag: true, after: true, before: true, place: true },
  "part.help": { projectId: true, topic: true, topics: true, schema: true },
  "part.draft": { projectId: true, parts: true },
  "snapshot.list": { projectId: true },
  "snapshot.restore": { projectId: true, id: true, dry_run: true },
  "import.file": { projectId: true, path: true, kind: true, dry_run: true },
  "export.file": EXPORT_FILE_FIELDS,
  // `path`, `allow_outside`, `dry_run` and `approved` are taken and dropped, so the page can send its dry-run request as it is.
  "export.preview": EXPORT_FILE_FIELDS,
  render: { projectId: true, view: true, config: true, explode: true, compare: true, width: true, height: true, scheme: true, camera: true, section: true, isolate: true, hide: true, clear: true, look: true },
  "motor.search": { projectId: true, query: true, class: true, diameter: true, min_impulse: true, max_impulse: true, limit: true },
  "motor.show": { projectId: true, id: true },
  "run.delete": { projectId: true, run: true, dry_run: true },
  "broker.hostRegister": { projectId: true, hostId: true, capabilities: true },
  "broker.respond": { requestId: true, ok: true, result: true, error: true },
  "embed.target": { projectId: true, threadId: true },
  "embed.refreshToken": { projectId: true },
  "embed.setThreadAppData": { projectId: true, threadId: true, appData: true, subtitle: true },
  "embed.createThread": { projectId: true, title: true, appData: true },
  "embed.setHostContext": { projectId: true, text: true },
  "host.register": { token: true },
  "host.respond": { requestId: true, accepted: true, declined: true, displayUnits: true },
  "test.call": { projectId: true, op: true, args: true },
};

/** Each method's top-level field names. The app server checks every request against these before its handler runs. */
export const RPC_FIELDS = Object.fromEntries(Object.entries(FIELD_SETS).map(([m, set]) => [m, Object.freeze(Object.keys(set))])) as { readonly [M in RpcMethod]: readonly string[] };

/** Refuses a request field its method does not take. Nested objects (`source`, `approved`) are checked by their builders. */
export function checkFields(method: RpcMethod, p: JsonObject): void {
  onlyFields(p, RPC_FIELDS[method]);
}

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
  const out: schema.ComponentRemoveIn = { id: str(p, "id") };
  if (p.also !== undefined && p.also !== null) {
    if (!Array.isArray(p.also) || !p.also.every((v) => typeof v === "string")) throw new RpcFail("invalid_params", "also: expected an array of part ids");
    if (p.also.length > 0) out.also = p.also as string[];
  }
  if (optBool(p, "recursive") === true) out.recursive = true;
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  return out;
}

/** `part.get` params. */
export function partGetArgs(p: JsonObject): schema.PartGetIn {
  const out: schema.PartGetIn = { part: str(p, "part") };
  const feature = optStr(p, "feature");
  if (feature !== undefined) out.feature = feature;
  if (optBool(p, "outline") === true) out.outline = true;
  if (optBool(p, "meshes") === true) out.meshes = true;
  return out;
}

/** `part.edit` params. The ops go on as they are: the sidecar refuses an op, or a field of one, that it does not know. */
export function partEditArgs(p: JsonObject): schema.PartEditIn {
  const ops = p.ops;
  if (!Array.isArray(ops) || ops.length === 0 || !ops.every((o) => isObject(o) && typeof o.op === "string")) throw new RpcFail("invalid_params", "ops: expected a non-empty array of part ops");
  const out: schema.PartEditIn = { part: str(p, "part"), ops: ops as unknown as schema.PartOp[] };
  const revision = optStr(p, "if_revision");
  if (revision !== undefined) out.if_revision = revision;
  if (p.expect !== undefined && p.expect !== null) {
    if (!isObject(p.expect)) throw new RpcFail("invalid_params", "expect: expected an object");
    out.expect = p.expect as schema.PartExpect;
  }
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  if (optBool(p, "allow_errors") === true) out.allow_errors = true;
  const label = optStr(p, "label");
  if (label !== undefined) out.label = label;
  return out;
}

const IMPORT_KINDS: readonly schema.ImportKind[] = ["ork", "motor"];

/** `import.file` params. `path` may be anywhere: an import only reads it (D18). */
export function importFileArgs(p: JsonObject): schema.ImportFileIn {
  const kind = p.kind;
  if (typeof kind !== "string" || !(IMPORT_KINDS as readonly string[]).includes(kind)) throw new RpcFail("invalid_params", `kind: expected ${IMPORT_KINDS.join("|")}`);
  const out: schema.ImportFileIn = { path: str(p, "path"), kind: kind as schema.ImportKind };
  if (optBool(p, "dry_run") === true) out.dry_run = true;
  return out;
}

/** `part.importBody` params. `path` may be anywhere, as an import's. */
export function partImportBodyArgs(p: JsonObject): schema.PartImportBodyIn {
  const out: schema.PartImportBodyIn = { path: str(p, "path") };
  const id = optStr(p, "id");
  if (id !== undefined) out.id = id;
  for (const key of ["replace", "dry_run"] as const) if (optBool(p, key) === true) out[key] = true;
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


/**
 * `export.file` params; whether this socket may set `allow_outside` is the handler's call.
 * The part options pass through as given: the sidecar decides which apply and what they default to.
 * Only a dry run may leave `path` out, since it writes nothing.
 */
export function exportFileArgs(p: JsonObject): schema.ExportFileIn {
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
  const part = optStr(p, "part");
  if (part !== undefined) out.part = part;
  if (optBool(p, "assembly") === true) out.assembly = true;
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
  // The sidecar says what is wrong with these, in the words an agent gets.
  const rest = Object.fromEntries((["camera", "section", "isolate", "hide", "clear", "look"] as const).filter((k) => p[k] !== undefined && p[k] !== null).map((k) => [k, p[k]]));
  return { ...out, ...rest };
}

/** `motor.search` params: blanks are ignored; quantities are unit strings (or `0`), as in `rw motor search`. */
export function motorSearchArgs(p: JsonObject): schema.MotorSearchIn {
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
  return { id: str(p, "id") };
}

/** `cfd.import` params for the sidecar's `cfd_import`. */
export function cfdImportArgs(p: JsonObject): { path: string; study?: string; dry_run?: boolean } {
  const study = optStr(p, "study");
  if (p.dry_run !== undefined && typeof p.dry_run !== "boolean") throw new RpcFail("invalid_params", "dry_run: expected a boolean");
  return { path: str(p, "path"), ...(study === undefined ? {} : { study }), ...(p.dry_run === true ? { dry_run: true } : {}) };
}

/** `part.measure` params. `a` and `b` go on as they are: the sidecar says what is wrong with a reference. */
export function partMeasureArgs(p: JsonObject): schema.PartMeasureIn {
  const out: schema.PartMeasureIn = { part: str(p, "part") };
  for (const key of ["a", "b"] as const) {
    const ref = p[key];
    if (ref === undefined || ref === null) continue;
    if (!isObject(ref)) throw new RpcFail("invalid_params", `${key}: expected a reference such as {"face": "<name>"}`);
    out[key] = ref;
  }
  const density = p.density_kg_m3;
  if (density !== undefined && density !== null) {
    if (typeof density !== "number" || !(density > 0)) throw new RpcFail("invalid_params", "density_kg_m3: expected a number above 0");
    out.density_kg_m3 = density;
  }
  return out;
}

/** `component.faces` params. */
export function componentFacesArgs(p: JsonObject): schema.ComponentFacesIn {
  return { component: str(p, "component") };
}

/** `component.outlines` params. */
export function componentOutlinesArgs(p: JsonObject): schema.ComponentOutlinesIn {
  const out: schema.ComponentOutlinesIn = { component: str(p, "component"), part: str(p, "part") };
  for (const key of ["feature", "after", "before"] as const) {
    const value = optStr(p, key);
    if (value !== undefined) out[key] = value;
  }
  if (p.sketch !== undefined && p.sketch !== null) {
    if (!isObject(p.sketch)) throw new RpcFail("invalid_params", "sketch: expected an object");
    out.sketch = p.sketch;
  }
  return out;
}

const PART_NAME_KINDS: readonly schema.PartNameKind[] = ["face", "edge", "vertex", "body", "profile", "frame"];

/** `part.names` params. */
export function partNamesArgs(p: JsonObject): schema.PartNamesIn {
  const out: schema.PartNamesIn = { part: str(p, "part") };
  const kind = optStr(p, "kind");
  if (kind !== undefined) {
    if (!(PART_NAME_KINDS as readonly string[]).includes(kind)) throw new RpcFail("invalid_params", `kind: expected ${PART_NAME_KINDS.join("|")}`);
    out.kind = kind as schema.PartNameKind;
  }
  for (const key of ["feature", "body", "text"] as const) {
    const value = optStr(p, key);
    if (value !== undefined) out[key] = value;
  }
  for (const key of ["offset", "limit"] as const) {
    const value = p[key];
    if (value === undefined || value === null) continue;
    if (typeof value !== "number" || !Number.isInteger(value) || value < 0) throw new RpcFail("invalid_params", `${key}: expected a whole number`);
    out[key] = value;
  }
  return out;
}

/** `part.sketch` params. `sketch`, `tool` and `drag` go on as they are: the sidecar refuses a field of any that it does not know. */
export function partSketchArgs(p: JsonObject): schema.PartSketchIn {
  const out: schema.PartSketchIn = { part: str(p, "part") };
  const { sketch, tool, drag } = p;
  for (const key of ["feature", "drawing", "after", "before"] as const) {
    const value = optStr(p, key);
    if (value !== undefined) out[key] = value;
  }
  if (sketch !== undefined && sketch !== null) {
    if (!isObject(sketch)) throw new RpcFail("invalid_params", "sketch: expected the sketch's fields");
    out.sketch = sketch;
  }
  if (out.feature === undefined && out.sketch === undefined && out.drawing === undefined) throw new RpcFail("invalid_params", "feature: a sketch of the part, all of a new one in `sketch`, or in a drag the `drawing` of an earlier answer");
  if (tool !== undefined && tool !== null) {
    if (!isObject(tool)) throw new RpcFail("invalid_params", 'tool: expected {"do": "<tool>", ...}');
    out.tool = tool;
  }
  if (drag !== undefined && drag !== null) {
    if (!isObject(drag)) throw new RpcFail("invalid_params", 'drag: expected {"of": "<id>", "to": [x, y]}');
    out.drag = drag as unknown as schema.PartSketchDrag;
  }
  if (optBool(p, "place") === true) out.place = true;
  return out;
}

/** `part.help` params: a topic or several, or none for the list of them. The page makes its dialogs from the schema, which an agent is not given unasked. */
export function partHelpArgs(p: JsonObject): schema.PartHelpIn {
  const topic = optStr(p, "topic");
  const topics = p.topics ?? undefined;
  if (topics !== undefined && (!Array.isArray(topics) || !topics.every((x) => typeof x === "string"))) throw new RpcFail("invalid_params", "topics: expected an array of topics");
  if (topic === undefined && topics === undefined) return {};
  return { ...(topic === undefined ? {} : { topic }), ...(topics === undefined ? {} : { topics: topics as string[] }), schema: true };
}

/** `part.draft` params: the ids of parts, or none. */
export function partDraftArgs(p: JsonObject): { parts: string[] } {
  const parts = p.parts;
  if (!Array.isArray(parts) || !parts.every((x) => typeof x === "string" && x !== "")) throw new RpcFail("invalid_params", "parts: expected an array of part ids");
  return { parts: parts as string[] };
}
