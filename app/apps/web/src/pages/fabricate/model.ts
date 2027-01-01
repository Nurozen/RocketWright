/**
 * The Fabricate tab's model (R7.4): the Export parts panel's state to the
 * `export_file` request it stands for, and the Files view, summary and
 * result from the `ExportOut` that request returned.
 *
 * The app computes no size, volume, warning, default value or format
 * availability itself: every number shown is read from a dry run's (or, once
 * written, the export's) `ExportOut` (R6.1, deviation 14). What is left to
 * the app is wording: component names from the model, counts of rows, and
 * millimetres formatted for reading.
 */
import { copyApproval, EXPORT_FILE_TYPES, EXPORT_PART_OPTIONS, PART_EXPORT_FORMATS, type ExportFileRequest, type ExportPartOptions, type schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";

export type PartFormat = (typeof PART_EXPORT_FORMATS)[number]["format"];
export type ExportOut = DeepReadonly<schema.ExportOut>;
type EvalComponent = DeepReadonly<schema.EvalComponent>;

/**
 * What the person set in the panel. Null is "the sidecar's default": the
 * control shows the value `ExportOut.options` reports, and the request leaves
 * the option out. Lengths are millimetres as typed.
 */
export interface PanelOptions {
  format: PartFormat;
  includeChildren: boolean;
  merge: boolean;
  instances: schema.ExportInstances | null;
  placement: schema.ExportPlacement | null;
  tolerance: string | null;
  tabSlots: boolean | null;
  slotClearance: string | null;
  minWall: string | null;
  bed: readonly [string, string, string] | null;
}

export const DEFAULT_PANEL: PanelOptions = {
  format: "stl",
  includeChildren: false,
  merge: false,
  instances: null,
  placement: null,
  tolerance: null,
  tabSlots: null,
  slotClearance: null,
  minWall: null,
  bed: null,
};

/** A typed length in millimetres as the sidecar takes it (`"0.2 mm"`); null when empty, so the default applies. A unit typed with the number is passed on as typed. */
export function mmQuantity(text: string | null): string | null {
  const t = (text ?? "").trim();
  if (t === "") return null;
  return /^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(t) ? `${t} mm` : t;
}

/**
 * The part request of the panel: what `export_file` (dry run or real) and
 * `ExportFileRequest` take. Null with nothing chosen: Fabricate never sends
 * an empty selection (R7.4). `part` is a custom part, exported by itself: the
 * options of a component are not its, and a STEP file has neither facets nor
 * a place on the bed (R6.11). It has the values of its document, or those the
 * component `at` gives it.
 */
export function partRequest(components: readonly string[], panel: PanelOptions, part: string | null = null, at: string | null = null): (ExportPartOptions & { format: PartFormat }) | null {
  if (part !== null) {
    const fine = panel.format === "step" ? null : mmQuantity(panel.tolerance);
    const placement = isMesh(panel.format) ? panel.placement : null;
    const bed = placement === "print" ? bedOf(panel) : null;
    return { format: panel.format, part, ...(at === null ? {} : { components: [at] }), ...(placement === null ? {} : { placement }), ...(fine === null ? {} : { tolerance: fine }), ...(bed === null ? {} : { bed }) };
  }
  if (components.length === 0) return null;
  const out: ExportPartOptions & { format: PartFormat } = { format: panel.format, components: [...components] };
  if (panel.includeChildren) out.include_children = true;
  if (panel.merge) out.merge = true;
  // Merge takes every instance; the sidecar decides, the panel only says so.
  else if (panel.instances !== null) out.instances = panel.instances;
  if (panel.placement !== null) out.placement = panel.placement;
  const tolerance = mmQuantity(panel.tolerance);
  if (tolerance !== null) out.tolerance = tolerance;
  if (panel.tabSlots !== null) out.tab_slots = panel.tabSlots;
  const clearance = mmQuantity(panel.slotClearance);
  if (clearance !== null) out.slot_clearance = clearance;
  const minWall = mmQuantity(panel.minWall);
  if (minWall !== null) out.min_wall = minWall;
  const bed = bedOf(panel);
  if (bed !== null) out.bed = bed;
  return out;
}

/** A format a slicer reads: what can be laid on a printer's bed. */
export const isMesh = (format: PartFormat): boolean => format === "stl" || format === "3mf";

/** The bed as the sidecar takes it; null for its own. */
function bedOf(panel: PanelOptions): [string, string, string] | null {
  const sides = (panel.bed ?? []).map(mmQuantity);
  return sides.length === 3 && sides.every((b) => b !== null) ? (sides as [string, string, string]) : null;
}

/** The dry run of the panel's request (`export.file` params, less `projectId`). */
export function dryRunParams(request: ExportPartOptions & { format: PartFormat }): schema.ExportFileIn {
  return { ...request, dry_run: true };
}

/** A request's identity: equal keys ask the same question of the same model (`basis`: `exportBasis`). */
export function requestKey(request: object | null, basis: string | null): string | null {
  return request === null ? null : `${basis ?? ""}|${JSON.stringify(request)}`;
}

/** The bare file name of a path either separator ends. */
export function baseName(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i < 0 ? path : path.slice(i + 1);
}

/** The folder part of a path, or "" for a bare name. */
export function dirName(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return i < 0 ? "" : path.slice(0, i);
}

/**
 * What main needs to write it: the dry run's file names say file or folder
 * (R7.2), and the first names the save dialog. The dry run's `approval`
 * binds the write to it (finding A3): if the design or its files change
 * before the write, nothing is written and the result says `conflict`.
 */
export function exportFileRequest(projectId: string, request: ExportPartOptions & { format: PartFormat }, dry: ExportOut): ExportFileRequest {
  const fileNames = fileNamesOf(dry);
  const approval = dry.approval;
  return {
    projectId,
    ...request,
    fileNames,
    ...(fileNames[0] === undefined ? {} : { defaultName: fileNames[0] }),
    ...(approval == null ? {} : { approved: copyApproval(approval as schema.ExportApproval) }),
  };
}

/** The part options of a request, under the names `export_file` takes them; main's file names and default name are not among them. */
export function partOptionsOf(request: ExportFileRequest): ExportPartOptions {
  return Object.fromEntries(EXPORT_PART_OPTIONS.flatMap((k) => (request[k] === undefined ? [] : [[k, request[k]]]))) as ExportPartOptions;
}

/** What a write sends beside the path: the part options and the approval it is bound to (A3). */
export function writeArgsOf(request: ExportFileRequest): ExportPartOptions & { approved?: schema.ExportApproval } {
  return { ...partOptionsOf(request), ...(request.approved === undefined ? {} : { approved: request.approved }) };
}

/** What the panel says when a write was refused because the design changed after the dry run the person approved (A3). */
export const EXPORT_CONFLICT = "The design changed after you pressed Export, so nothing was written. The files below are worked out again from the design as it is now: check them, then export again.";

/** The same for quick export, whose flyout is gone by then: Fabricate opens on the part with the fresh answer. */
export const QUICK_EXPORT_CONFLICT = "The design changed after you pressed Export, so nothing was written. Fabricate shows what it would write now: check it, then export again.";

export function fileNamesOf(out: ExportOut): string[] {
  const files = out.files ?? [];
  return (files.length > 0 ? files.map((f) => f.path) : [out.path]).map(baseName);
}

// ---- formatting ------------------------------------------------------------

/** Millimetres to at most three decimals, trailing zeros dropped: `6.001714` reads `6.002`, `98` reads `98`. */
export function fmtMm(v: number): string {
  const r = Math.round(v * 1000) / 1000;
  return (Object.is(r, -0) ? 0 : r).toLocaleString("en-US", { maximumFractionDigits: 3, useGrouping: false });
}

/**
 * A size in millimetres as every size on screen reads it: one decimal, always
 * (`98.0`, `6.0`, `224.9`), so a column, a caption and a dimension line never
 * mix whole millimetres with thousandths. Settings the person types
 * (tolerance, clearance) keep `fmtMm`.
 */
export function fmtLength(v: number): string {
  const r = Math.round(v * 10) / 10;
  return (Object.is(r, -0) ? 0 : r).toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1, useGrouping: false });
}

export function fmtSize(size: readonly number[]): string {
  return size.map(fmtLength).join(" × ");
}

/** The print bed as the person sets it: a setting, so it reads as entered (`256 × 256 × 256`), not as a measured size. */
export function fmtBed(bedMm: readonly number[]): string {
  return bedMm.map(fmtMm).join(" × ");
}

/** A file the export draws flat (DXF, SVG): its size is the outline's two, the zero depth left out. */
export const isFlatFile = (path: string): boolean => /\.(dxf|svg)$/i.test(path);

/** Cubic millimetres to one decimal, grouped: `143,645.5`. */
export function fmtVolume(v: number): string {
  return v.toLocaleString("en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

export function formatLabel(format: string): string {
  return PART_EXPORT_FORMATS.find((f) => f.format === format)?.label ?? format.toUpperCase();
}

// ---- names -----------------------------------------------------------------

export type ComponentIndex = ReadonlyMap<string, EvalComponent>;

export function componentIndex(components: readonly EvalComponent[] | null | undefined): ComponentIndex {
  return new Map((components ?? []).map((c) => [c.id, c]));
}

export const nameOf = (index: ComponentIndex, id: string): string => index.get(id)?.name ?? id;

/** What the export holds, in words: `Body tube and children`, `Forward ring + Aft ring`, `3 components`. */
export function subjectOf(index: ComponentIndex, components: readonly string[], includeChildren: boolean): string {
  const names = components.map((id) => nameOf(index, id));
  const base = names.length === 0 ? "No components" : names.length <= 2 ? names.join(" + ") : `${names.length} components`;
  return includeChildren ? `${base} and children` : base;
}

/** A fin set is among the parts the export holds: the panel then offers instances and tab slots. */
export function holdsFins(index: ComponentIndex, ids: readonly string[]): boolean {
  return ids.some((id) => index.get(id)?.shape.type.endsWith("fin_set") === true);
}

/** A fin set whose tab the engine cuts a slot for: a tab with a height and a length, on fins with a thickness (`rw-solid` `slot::tab_of`). */
function tabbed(c: EvalComponent): boolean {
  if (c.cut || !c.shape.type.endsWith("fin_set") || !("tab" in c.shape)) return false;
  const t = c.shape.tab;
  return t != null && t.height > 0 && t.length > 0 && c.shape.thickness > 0;
}

/** What `include_children` adds to `ids`: parts mounted on or inside them, never through the axial chain or a cut (`rw-solid` `plan::children_of`). */
function withChildren(index: ComponentIndex, ids: readonly string[]): Set<string> {
  const out = new Set(ids);
  for (const c of index.values()) {
    let at: EvalComponent | undefined = c;
    for (let n = 0; at !== undefined && n <= index.size; n++) {
      if (at.cut || at.containment === "axial" || at.parent == null) break;
      if (ids.includes(at.parent)) {
        out.add(c.id);
        break;
      }
      at = index.get(at.parent);
    }
  }
  return out;
}

/**
 * Whether Cut tab slots and Slot clearance mean anything for this request
 * (R1.8): "controls" when a part the export holds is the parent of a tabbed
 * fin set that would cut it, chosen or not; "merged" when every such fin set
 * is merged into the part (no slot is cut); null when no tab enters any part.
 */
export function slotOptions(index: ComponentIndex, components: readonly string[], panel: Pick<PanelOptions, "includeChildren" | "merge">): "controls" | "merged" | null {
  const held = panel.includeChildren ? withChildren(index, components) : new Set(components);
  let merged = false;
  for (const c of index.values()) {
    if (c.parent == null || !held.has(c.parent) || !tabbed(c)) continue;
    // A merge member's tab is inside the merged solid (`fuse::merge`).
    if (panel.merge && held.has(c.id)) merged = true;
    else return "controls";
  }
  return merged ? "merged" : null;
}

/** The panel without slot settings that the request cannot use: a hidden control keeps no value (R1.8). */
export function withoutHiddenSlots(index: ComponentIndex, components: readonly string[], panel: PanelOptions): PanelOptions {
  if (panel.tabSlots === null && panel.slotClearance === null) return panel;
  if (index.size === 0 || slotOptions(index, components, panel) === "controls") return panel;
  return { ...panel, tabSlots: null, slotClearance: null };
}

/** Every component id an export answer names, the chosen ones first. */
export function idsIn(components: readonly string[], out: ExportOut | null): string[] {
  const ids = new Set(components);
  for (const f of out?.files ?? []) for (const id of f.component_ids ?? []) ids.add(id);
  for (const s of out?.solids ?? []) for (const id of s.component_ids) ids.add(id);
  return [...ids];
}

// ---- the Files view --------------------------------------------------------

/** The answer is about a custom part: no component is in it. */
export function ofPart(out: ExportOut | null): boolean {
  const solids = out?.solids ?? [];
  return solids.length > 0 && solids.every((s) => s.component_ids.length === 0);
}

/** The custom parts' names by id. */
export type PartNames = ReadonlyMap<string, string>;
const NO_PARTS: PartNames = new Map();

export type RowStatus = "ready" | "written" | "loose" | "approximated" | "error";

export const STATUS_LABEL: Record<RowStatus, string> = { ready: "Ready", written: "Written", loose: "Loose", approximated: "Approximated", error: "Error" };

export interface FileRow {
  key: string;
  /** The component its thumbnail and `data-component` name (the first one in a merge); empty for a custom part. */
  componentId: string;
  /** The custom part it holds, by id. */
  part: string | null;
  label: string;
  file: string;
  bytes: number;
  size: string | null;
  volume: string | null;
  status: RowStatus;
  /** Connected parts, when the solid is known. */
  parts: number | null;
  /** The solid's name (`ExportOut.solids[].name`), which its preview thumbnail is keyed by. */
  solid: string | null;
}

/** The name a solid's row gives it: the component's, with the instance or part it is (`Fins 2`, `Nose cone, part 1`), or every merged component's. */
type OutSolid = NonNullable<ExportOut["solids"]>[number];
type OutFile = NonNullable<ExportOut["files"]>[number];

/** The custom part a row is of, and which of its files, when it has one for each body. */
function partOf(solid: OutSolid | undefined, parts: PartNames): { id: string; body: string | null } | null {
  if (solid === undefined || solid.component_ids.length > 0) return null;
  const nth = parts.has(solid.name) ? null : /^(.+)-part(\d+)$/.exec(solid.name);
  return nth === null ? { id: solid.name, body: null } : { id: nth[1]!, body: nth[2]! };
}

/** What a solid of a custom part is called, `Bracket` or `Bracket, body 2`; null for a component's. */
export function partSolidName(solid: OutSolid | undefined, parts: PartNames): string | null {
  const custom = partOf(solid, parts);
  return custom === null ? null : `${parts.get(custom.id) ?? custom.id}${custom.body === null ? "" : `, body ${custom.body}`}`;
}

function rowLabel(index: ComponentIndex, parts: PartNames, solid: OutSolid | undefined, file: OutFile): string {
  const custom = partSolidName(solid, parts);
  if (custom !== null) return custom;
  const ids = solid?.component_ids ?? file.component_ids ?? [];
  if (ids.length > 1) return ids.map((id) => nameOf(index, id)).join(" + ");
  const name = nameOf(index, ids[0] ?? baseName(file.path));
  if (solid?.instance != null) return `${name} ${solid.instance}`;
  const part = solid === undefined ? null : /-part(\d+)$/.exec(solid.name);
  return part === null ? name : `${name}, part ${part[1]}`;
}

/**
 * The ids `ExportOut.approximated` names. Each line starts with the id it is
 * about (`fins_airfoil: airfoil section written as its flat planform`), so
 * a line is matched by that id, never by a substring: `fins` is not
 * `fins_airfoil`.
 */
export function approximatedIds(lines: readonly string[] | null | undefined): Set<string> {
  const ids = new Set<string>();
  for (const line of lines ?? []) {
    const i = line.indexOf(":");
    if (i > 0) ids.add(line.slice(0, i).trim());
  }
  return ids;
}

/** One row per file, or per solid of a file that holds several (a 3MF). */
export function fileRows(out: ExportOut, index: ComponentIndex, written: boolean, custom: PartNames = NO_PARTS): FileRow[] {
  const solids = new Map((out.solids ?? []).map((s) => [s.name, s]));
  const approximated = approximatedIds(out.approximated);
  const listed: readonly OutFile[] = out.files ?? [];
  const files: readonly OutFile[] = listed.length > 0 ? listed : [{ path: out.path, bytes: out.bytes, sha256: out.sha256 }];
  return files.flatMap((f, fi) => {
    const names: readonly (string | null)[] = (f.solids ?? []).length > 0 ? (f.solids ?? []) : [null];
    return names.map((n, si) => {
      const solid = n === null ? undefined : solids.get(n);
      const componentId = solid?.component_ids[0] ?? f.component_ids?.[0] ?? "";
      const parts = solid?.parts ?? null;
      const ids = solid?.component_ids ?? f.component_ids ?? [];
      const part = partOf(solid, custom)?.id ?? null;
      // A custom part has as many bodies as it was drawn with; only components are to hang together.
      const status: RowStatus = written ? "written" : part === null && parts !== null && parts > 1 ? "loose" : ids.some((id) => approximated.has(id)) ? "approximated" : "ready";
      return {
        key: `${fi}:${si}`,
        componentId,
        part,
        label: rowLabel(index, custom, solid, f),
        file: baseName(f.path),
        bytes: f.bytes,
        size: solid === undefined ? null : fmtSize(isFlatFile(f.path) ? solid.size_mm.slice(0, 2) : solid.size_mm),
        volume: solid === undefined ? null : fmtVolume(solid.volume_mm3),
        status,
        parts,
        solid: solid?.name ?? null,
      };
    });
  });
}

export interface SkippedPart {
  id: string;
  name: string;
  reason: string | null;
}

/** A reason without the command the engine adds for its CLI and agents: `(`rw export step <path> --part sled`)`. */
export const forPeople = (reason: string): string => reason.replace(/ \(`rw export [^`]*`\)/g, "");

export function skippedParts(out: ExportOut | null, index: ComponentIndex): SkippedPart[] {
  if (out === null) return [];
  const listed = out.skipped_reasons ?? [];
  const reasons = new Map(listed.map((r) => [r.id, forPeople(r.reason)]));
  const ids = [...new Set([...(out.skipped ?? []), ...listed.map((r) => r.id)])];
  return ids.map((id) => ({ id, name: nameOf(index, id), reason: reasons.get(id) ?? null }));
}

/** The line under the table: `Skipped Parachute · A parachute has no solid to export.` */
export function skippedLine(s: SkippedPart): string {
  return s.reason === null ? `Skipped ${s.name}` : `Skipped ${s.name} · ${s.reason}`;
}

/** The export's warnings (R6.2: never a reason to refuse). */
export function warningsOf(out: ExportOut | null): NonNullable<ExportOut["diagnostics"]> {
  return (out?.diagnostics ?? []).filter((d) => d.severity !== "info");
}

/**
 * Whether the parts fit the print bed, as the engine judged it (R6.2): the
 * engine checks the bed only in print placement and never for an outline
 * (DXF, SVG). It says so with `RW-W301` when a solid is larger than the bed,
 * and with `RW-W306` when the solids of one file, laid in a row, are longer
 * than it. So "fits" is the absence of both where the engine looked, its
 * warnings when it found some, and nothing (null) where it did not look. The
 * app never compares sizes itself.
 */
export type BedFit = { fits: true; bedMm: readonly number[]; solids: number; loose: LooseSolid[] } | { fits: false; bedMm: readonly number[]; warnings: NonNullable<ExportOut["diagnostics"]> };

/**
 * A solid the engine reports as several separate pieces (`parts`). In print
 * placement the solid as a whole stands on the bed, so a piece that is not
 * under the rest would print in mid-air: its size fitting the bed is then
 * not the whole answer.
 */
export interface LooseSolid {
  name: string;
  parts: number;
}

/** A solid larger than the bed. */
export const BED_WARNING = "RW-W301";
/** The solids of one file, side by side, longer than the bed. */
const BED_ROW_WARNING = "RW-W306";
const BED_WARNINGS: readonly string[] = [BED_WARNING, BED_ROW_WARNING];

export function bedFit(out: ExportOut | null): BedFit | null {
  const o = out?.options;
  if (out === null || o === null || o === undefined || o.placement !== "print") return null;
  const names = fileNamesOf(out);
  if (names.length > 0 && names.every(isFlatFile)) return null;
  const over = warningsOf(out).filter((d) => BED_WARNINGS.includes(d.code));
  if (over.length > 0) return { fits: false, bedMm: o.bed_mm, warnings: over };
  const loose = (out.solids ?? []).flatMap((s) => (s.parts != null && s.parts > 1 ? [{ name: s.name, parts: s.parts }] : []));
  return { fits: true, bedMm: o.bed_mm, solids: (out.solids ?? []).length, loose };
}

/**
 * What is known of loose pieces on the bed: how many there are, and, when
 * the preview's meshes were read (`hanging`, see `pieces.ts`), how many of
 * them do not rest on it. Null when nothing is loose.
 */
export function looseWords(fit: Extract<BedFit, { fits: true }>, hanging: number | null): { text: string; hangs: boolean | null } | null {
  const pieces = fit.loose.reduce((n, s) => n + s.parts, 0);
  if (fit.loose.length === 0) return null;
  if (hanging === null) return { text: `${pieces} separate pieces`, hangs: null };
  if (hanging === 0) return { text: `${pieces} separate pieces, all on the bed`, hangs: false };
  return { text: `${hanging} of ${pieces} pieces ${hanging === 1 ? "hangs" : "hang"} above the bed`, hangs: true };
}

/**
 * One phrase of a bed verdict and its tone: `good` for what fits, `warning`
 * for what does not or may not (pieces that hang, or may). A verdict is
 * shown as its phrases joined by ` · `, each in its own tone, so a size that
 * fits never reads as part of a warning beside it.
 */
export interface FitPart {
  text: string;
  tone: "good" | "warning";
}

/** The phrases of a verdict as one line of text. */
export function fitPartsText(parts: readonly FitPart[]): string {
  return parts.map((p) => p.text).join(" · ");
}

/**
 * The bed verdict when the size fits, as phrases (`fitsText` in words): the
 * size's verdict in the good tone, and the loose pieces, when some hang or
 * may, in the warning tone.
 */
export function fitsParts(fit: Extract<BedFit, { fits: true }>, hanging: number | null = null): FitPart[] {
  const bed = `the ${fmtBed(fit.bedMm)} mm bed`;
  const loose = looseWords(fit, hanging);
  if (loose !== null && loose.hangs !== false) return [{ text: `Size fits ${bed}`, tone: "good" }, { text: loose.text, tone: "warning" }];
  const lead: FitPart = { text: `${fit.solids > 1 ? "Every part fits" : "Fits"} ${bed}`, tone: "good" };
  return loose === null ? [lead] : [lead, { text: loose.text, tone: "good" }];
}

/**
 * The bed verdict in words when the size fits: `Fits the 256 × 256 × 256 mm
 * bed`, `Every part fits the … bed`; with loose pieces, `Size fits the …
 * bed` and what is known of the pieces, never a bare "Fits".
 */
export function fitsText(fit: Extract<BedFit, { fits: true }>, hanging: number | null = null): string {
  return fitPartsText(fitsParts(fit, hanging));
}

/** The row length in the engine's `RW-W306` (`… lie in one row 670 mm long along X …`), as it wrote it. */
const ROW_MM = /\bin one row (\d+(?:\.\d+)?) mm long\b/;

/**
 * The Files view's bed line in words, from the engine's verdict: `Fits …`
 * (`fitsText`); `1 of 3 parts is larger than the … bed` when a solid is;
 * and when only the row is too long, that each part fits but the row does not.
 */
export function bedLineText(fit: BedFit, solids: number): string {
  return fitPartsText(bedLineParts(fit, solids));
}

/** The Files view's bed line as phrases (`bedLineText` in words); a bed the parts do not fit is one warning. */
export function bedLineParts(fit: BedFit, solids: number): FitPart[] {
  if (fit.fits) return fitsParts(fit);
  return [{ text: overText(fit, solids), tone: "warning" }];
}

function overText(fit: Extract<BedFit, { fits: false }>, solids: number): string {
  const bed = `the ${fmtBed(fit.bedMm)} mm bed`;
  const over = fit.warnings.filter((d) => d.code === BED_WARNING).length;
  if (over > 0) return solids > 1 ? `${over} of ${solids} parts ${over === 1 ? "is" : "are"} larger than ${bed}` : `Larger than ${bed}`;
  const rows = fit.warnings.flatMap((d) => {
    const m = ROW_MM.exec(d.message);
    return m === null ? [] : [m[1]!];
  });
  const row = rows.length === 1 ? ` make a row ${rows[0]!} mm long` : " make rows longer than it";
  return `Each part fits ${bed}, but side by side they${row}`;
}

/**
 * The page's heading: what was written; over a 3D preview or an outline, the
 * part it shows (`Nose cone`, `Forward ring + Aft ring, merged`, mockup 05);
 * over the Files table, `Export preview` or `Merged preview`.
 */
export function pageTitle(o: { merge: boolean; written: number | null; subject?: string | null | undefined }): string {
  if (o.written !== null) return `${plural(o.written, "file")} written`;
  if (o.subject != null && o.subject !== "") return o.merge ? `${o.subject}, merged` : o.subject;
  return o.merge ? "Merged preview" : "Export preview";
}

/** Where a custom part is in its file: where it was drawn, or set down on the bed with the side down that is down in the drawing. */
export const AS_DRAWN = "As drawn";
export const ON_THE_BED = "On the print bed";

const partPlace = (out: ExportOut): string => (out.options?.placement === "print" ? ON_THE_BED : AS_DRAWN);

/** How a custom part's file was made, in words: a STEP file has no facets to be off by. */
export function partSettings(out: ExportOut): string {
  const mm = out.options?.tolerance_mm ?? 0;
  return `${partPlace(out)} · ${mm > 0 ? `Tolerance ${fmtMm(mm)} mm` : "Exact surfaces"}`;
}

/** The line under a preview's heading, which names the part already: how it is placed and what it writes (`Design position · 1 STEP file`). */
export function previewSubtitle(out: ExportOut | null, format: string, files: number | null): string {
  const flat = format === "dxf" || format === "svg";
  const placement = out?.options?.placement;
  const how = flat ? "Drawn 1:1" : out !== null && ofPart(out) ? partPlace(out) : placement === "design" ? "Design position" : placement === "print" ? "Print orientation" : null;
  const count = files === null ? null : `${files} ${formatLabel(format)} ${files === 1 ? "file" : "files"}`;
  return [how, count].filter((x): x is string => x !== null).join(" · ");
}

/** The line under the heading: `Body tube and children · 10 STL files`. */
export function pageSubtitle(subject: string, format: string, files: number | null): string {
  return files === null ? subject : `${subject} · ${files} ${formatLabel(format)} ${files === 1 ? "file" : "files"}`;
}

// ---- the panel -------------------------------------------------------------

export interface FormatCard {
  format: PartFormat;
  label: string;
  description: string;
  writable: boolean;
  /** Why not, when not writable; the sidecar's words. */
  reason: string | null;
}

/** R7.4's name for each part format: the label every dialog and menu uses. */
export function formatDescription(format: PartFormat): string {
  return EXPORT_FILE_TYPES[format].label;
}

/**
 * Why the window's host will not write an export it is asked for, or null
 * when it will. A browser takes one file at a time and no STEP
 * (`host/browserHost.ts` `browserExportRefusal`); the desktop takes all. Asked
 * with no file names, it answers for the format alone.
 */
export type ExportRefusal = (format: PartFormat, fileNames: readonly string[] | undefined) => string | null;

/**
 * Every part format, writable or not and why, from the dry run (`formats`,
 * and `writable_formats` for what this build can write at all), then the
 * host's own refusal. Before the first answer the sidecar's part is unknown,
 * and every card the host takes is offered.
 */
export function formatCards(out: ExportOut | null, refusal: ExportRefusal | null = null): FormatCard[] {
  return PART_EXPORT_FORMATS.map(({ format, label }) => {
    const availability = out?.formats?.find((f) => f.format === format);
    const can = out?.writable_formats ?? [];
    const buildCan = can.length === 0 || can.includes(format);
    const sidecarCan = (availability?.writable ?? true) && buildCan;
    const hostRefuses = sidecarCan ? (refusal?.(format, undefined) ?? null) : null;
    const writable = sidecarCan && hostRefuses === null;
    const reason = writable ? null : (hostRefuses ?? (availability?.reason == null ? null : capital(availability.reason)) ?? (buildCan ? null : `This build cannot write ${label}`));
    return { format, label, description: formatDescription(format), writable, reason };
  });
}

const capital = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** The disabled formats' reasons, each said once (`DXF and SVG require flat parts`). */
export function formatReasons(cards: readonly FormatCard[]): { reason: string; formats: PartFormat[] }[] {
  const by = new Map<string, PartFormat[]>();
  for (const c of cards) if (!c.writable && c.reason !== null) by.set(c.reason, [...(by.get(c.reason) ?? []), c.format]);
  return [...by].map(([reason, formats]) => ({ reason, formats }));
}

/** The kernel's surface types (`faces_by_surface` keys), in its order, as words: one, and more than one. */
const SURFACE_WORDS: readonly (readonly [string, string, string])[] = [
  ["plane", "plane", "planes"],
  ["cylinder", "cylinder", "cylinders"],
  ["cone", "cone", "cones"],
  ["sphere", "sphere", "spheres"],
  ["torus", "torus", "tori"],
  ["bspline", "B-spline", "B-splines"],
  ["bezier", "Bézier", "Béziers"],
  ["revolution", "revolved", "revolved"],
  ["extrusion", "extruded", "extruded"],
  ["offset", "offset", "offset"],
  ["other", "other", "other"],
];

/** A STEP solid's faces by surface type, in words: `3 planes, 2 cylinders, 2 revolved`. Null when there are none. */
export function surfaceWords(bySurface: Readonly<Record<string, number | undefined>> | null | undefined): string | null {
  const entries = Object.entries(bySurface ?? {}).flatMap(([k, n]) => (n !== undefined && n > 0 ? [[k, n] as const] : []));
  if (entries.length === 0) return null;
  const rank = (k: string) => {
    const i = SURFACE_WORDS.findIndex(([key]) => key === k);
    return i < 0 ? SURFACE_WORDS.length : i;
  };
  return entries
    .sort((a, b) => rank(a[0]) - rank(b[0]) || a[0].localeCompare(b[0]))
    .map(([k, n]) => {
      const w = SURFACE_WORDS.find(([key]) => key === k);
      return `${n} ${w === undefined ? k : n === 1 ? w[1] : w[2]}`;
    })
    .join(", ");
}

type OutEntity = NonNullable<OutFile["entities"]>[number];

/** A DXF or SVG file's closed contours in words: `1 outline, 4 holes` (each entity is one closed contour, on OUTLINE or HOLES). Null for a file with no census. */
export function contourWords(entities: readonly OutEntity[] | null | undefined): string | null {
  const list = entities ?? [];
  if (list.length === 0) return null;
  const on = (layer: string) => list.filter((e) => e.layer === layer).reduce((n, e) => n + e.count, 0);
  const outlines = on("OUTLINE");
  const holes = on("HOLES");
  return `${plural(outlines, "outline")}, ${plural(holes, "hole")}`;
}

/** A file's census by layer: `OUTLINE` → `1 circle`, `HOLES` → `4 circles` (a closed polyline reads `polyline`). OUTLINE first, then HOLES, then the rest. */
export function layerCounts(entities: readonly OutEntity[] | null | undefined): { layer: string; text: string }[] {
  const counts = new Map<string, Map<string, number>>();
  for (const e of entities ?? []) {
    const kinds = counts.get(e.layer) ?? new Map<string, number>();
    kinds.set(e.kind, (kinds.get(e.kind) ?? 0) + e.count);
    counts.set(e.layer, kinds);
  }
  const order = (l: string) => (l === "OUTLINE" ? 0 : l === "HOLES" ? 1 : 2);
  return [...counts.entries()]
    .sort((a, b) => order(a[0]) - order(b[0]) || a[0].localeCompare(b[0]))
    .map(([layer, kinds]) => ({
      layer,
      text: [...kinds.entries()].map(([kind, n]) => plural(n, kindWord(kind))).join(", "),
    }));
}

function kindWord(kind: string): string {
  const k = kind.toLowerCase();
  return k === "lwpolyline" ? "polyline" : k;
}

export type DryStatus = "idle" | "computing" | "ready" | "error";

export interface DryState {
  status: DryStatus;
  /** The latest answer: the current request's once `ready`, the previous one's while `computing`. */
  out: ExportOut | null;
  error: string | null;
  /** `requestKey` of the request `out` (or `error`) answers. */
  key: string | null;
}

export const IDLE_DRY: DryState = { status: "idle", out: null, error: null, key: null };

export type PrimaryState = "disabled" | "export" | "export-anyway" | "choose-folder";

export interface PrimaryAction {
  state: PrimaryState;
  label: string;
  disabled: boolean;
  /** Why it is disabled, when it is. */
  reason: string | null;
}

export const PICK_PARTS = "Pick parts in the tree to export them.";

/** How much is chosen: components, or one custom part. */
export const chosenCount = (f: { components: readonly string[]; part: string | null }): number => (f.part === null ? f.components.length : 1);

/**
 * The panel's primary button (R7.4): Export… for one file, Choose folder…
 * for several, Export anyway… when there are warnings, which never disable
 * it (R6.4). No component, an error, a format this selection cannot take,
 * an answer still on its way or to another request or model (`current`,
 * finding A2), or an export running disable it.
 */
export function primaryAction(o: { components: number; dry: DryState; current: string | null; format: PartFormat; exporting: boolean; refusal?: ExportRefusal | null | undefined }): PrimaryAction {
  const { dry } = o;
  const files = dry.out === null ? 0 : fileNamesOf(dry.out).length;
  const label = dry.out !== null && warningsOf(dry.out).length > 0 ? "Export anyway…" : files > 1 ? "Choose folder…" : "Export…";
  const off = (reason: string): PrimaryAction => ({ state: "disabled", label, disabled: true, reason });
  if (o.components === 0) return off(PICK_PARTS);
  if (dry.status === "error") return off(dry.error ?? "The export cannot be written.");
  const out = approvedOut(dry, o.current);
  if (out === null) return off("Working out what will be written…");
  const card = formatCards(out, o.refusal ?? null).find((c) => c.format === o.format);
  if (card !== undefined && !card.writable) return off(card.reason ?? `${card.label} cannot be written for this selection.`);
  const refused = o.refusal?.(o.format, fileNamesOf(out)) ?? null;
  if (refused !== null) return off(refused);
  if (o.exporting) return off("Exporting…");
  const state: PrimaryState = label === "Export anyway…" ? "export-anyway" : files > 1 ? "choose-folder" : "export";
  return { state, label, disabled: false, reason: null };
}

/**
 * The dry run the person is looking at, when it is finished and answers
 * `current` (`requestKey` of the request and model the button would write
 * now); else null. Only this answer's file names may go to the save dialog
 * and the replace prompt (finding A2), and it is what a write is bound to.
 */
export function approvedOut(dry: DryState, current: string | null): ExportOut | null {
  return dry.status === "ready" && current !== null && dry.key === current ? dry.out : null;
}

/** The page's `data-state` (bar tooling reads it). */
export type PageState = "idle" | "computing" | "ready" | "warning" | "error" | "exporting" | "written" | "cancelled";

export function pageState(o: { components: number; dry: DryState; exporting: boolean; written: boolean; cancelled: boolean }): PageState {
  if (o.written) return "written";
  if (o.exporting) return "exporting";
  if (o.components === 0) return "idle";
  if (o.dry.status === "error") return "error";
  if (o.dry.status !== "ready") return "computing";
  if (o.cancelled) return "cancelled";
  return warningsOf(o.dry.out).length > 0 ? "warning" : "ready";
}

// ---- the result ------------------------------------------------------------

/** Where the export went: the folder of what main wrote, else of the paths the sidecar reports. */
export function destinationOf(out: ExportOut, written: readonly string[] | undefined): string {
  const first = written?.[0] ?? out.files?.[0]?.path ?? out.path;
  return dirName(first);
}

/** How many names a folder's path has (`folderLabel`'s most). */
export function folderDepth(folder: string): number {
  return folder.split(/[/\\]/).filter((p) => p !== "").length;
}

/**
 * A folder for reading: its names, ` / `-separated; with `keep`, only the
 * last `keep` names after an ellipsis, the path shortened from the front
 * where the whole does not fit.
 */
export function folderLabel(folder: string, keep = Number.POSITIVE_INFINITY): string {
  const parts = folder.split(/[/\\]/).filter((p) => p !== "");
  const n = Math.max(1, keep);
  const tail = parts.slice(-n).join(" / ");
  return parts.length > n ? `… / ${tail}` : tail === "" ? folder : tail;
}

/** The settings an export used, in words, from `ExportOut.options` (defaults filled in by the sidecar). */
export function settingsLines(out: ExportOut, subject: string): string[] {
  const o = out.options;
  if (o === null || o === undefined) return [subject];
  if (ofPart(out)) return [subject, partSettings(out), ...(o.placement === "print" ? [`Bed ${fmtBed(o.bed_mm)} mm`] : [])];
  const lines = [subject];
  lines.push(o.merge ? "Merged into one solid" : o.instances === "all" ? "Every fin instance" : "One instance per fin set");
  // An outline is drawn flat at 1:1 whatever the placement (the engine does not place it).
  const flat = fileNamesOf(out).every(isFlatFile);
  lines.push(`${flat ? "Drawn 1:1 · Millimetres" : o.placement === "print" ? "Print orientation" : "Design position"} · Tolerance ${fmtMm(o.tolerance_mm)} mm`);
  lines.push(o.tab_slots ? `Cut tab slots · ${fmtMm(o.slot_clearance_mm)} mm clearance per side` : "No tab slots");
  lines.push(`Minimum wall ${fmtMm(o.min_wall_mm)} mm · Bed ${fmtBed(o.bed_mm)} mm`);
  return lines;
}

export interface ResultCounts {
  files: number;
  skipped: number;
  approximated: number;
}

export function resultCounts(out: ExportOut): ResultCounts {
  return { files: fileNamesOf(out).length, skipped: new Set([...(out.skipped ?? []), ...(out.skipped_reasons ?? []).map((r) => r.id)]).size, approximated: (out.approximated ?? []).length };
}

/** A tolerance or other length the sidecar used, for a field showing its default. */
export const mmText = (v: number | undefined): string => (v === undefined ? "" : fmtMm(v));
