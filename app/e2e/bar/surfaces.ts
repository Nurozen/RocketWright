/**
 * B3 surfaces (`tests/bar/surfaces.json`): what each `s-*` capture reaches and
 * how the capture knows it got there. A surface has no token or region table
 * (those are per page); readiness and the overlay's presence stand in for
 * them, and critics compare the capture with its mockup and nearest page.
 */
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { measureSelectorRects, type PageLike } from "../regions.ts";
import { BAR_DATA_DIR, isSurfaceId, readJson, REPO_ROOT, SURFACE_CRITIC_PROMPT_PATH, SURFACES, SURFACES_PATH, THREAD_FIXTURES, type SurfaceId } from "./paths.ts";

/**
 * How the window starts. `zero-project`: no project open, a seeded profile
 * supplying Recents. `project`: the sample rocket, or the surface's `seed`,
 * open at boot, Recents still seeded (they cover other projects, since Recent
 * omits the ones open here).
 */
export type SurfaceBoot = "zero-project" | "project";

/** Where the agent pane is at capture time (`apps/desktop/src/surfacePane.ts`). Null: not decided until the surface is built. */
export type SurfacePane = "absent" | "visible" | "overlay";

/**
 * A project written on disk before launch, for a surface the sample cannot
 * reach: a copy of `fixtures/<fixture>` as `<name>`, with `ops` applied by
 * `rw call model_patch`. Captures run with no test hooks, so a state that needs
 * a changed model has to exist before the window opens.
 */
export interface SurfaceSeed {
  fixture: string;
  name: string;
  label: string;
  /** Empty: the fixture is opened as it is, with no `model_patch` (which would record a step). */
  ops: { op: string; path: string; value?: unknown }[];
  /** The fixture has custom parts: each is built before the window opens, for a fixture carries their numbers and not their shapes. */
  parts?: boolean;
  /** This part opens as it was up to one of its features; `steps` make the rest again (`SeedStep.restore`). */
  earlier?: { part: string; upTo: string };
  /** Tool calls made after `ops`, in this order, each recorded as a design step of its author. */
  steps?: SeedStep[];
}

/** Whose step a seeded call becomes: the person at the app, or the agent in a thread. */
export type SeedAuthor = "person" | "agent";
export const SEED_AUTHORS: readonly SeedAuthor[] = ["person", "agent"];

export interface SeedStep {
  author: SeedAuthor;
  label: string;
  tool: string;
  arguments: Record<string, unknown>;
  /** For a `part_edit` of the seed's `earlier` part: its ops are those that make these features and parameters as the fixture has them. */
  restore?: { features: string[]; params?: string[] };
}

/** Which bar a surface's mockup comes from (`usabilityBarDir`, `cadBarDir`). */
export type BarId = "usability" | "cad";

/**
 * The sidecar build a surface needs: `step` (built with the STEP backend) or
 * `plain` (without it, so STEP shows disabled with its reason). Absent: any.
 */
export type SidecarKind = "step" | "plain";

export interface SurfaceSpec {
  title: string;
  boot: SurfaceBoot;
  /** A `project` boot's project when it is not the sample. */
  seed?: SurfaceSeed;
  /** Files in the usability bar's `mockups/` and `existing/` (one mockup may serve two surfaces). */
  mockup: string;
  existing: string;
  /** A second capture of an existing page, when one does not show enough of the app's look. */
  existing2?: string;
  /** Whose `mockups/` the mockup is in; absent: the usability bar's. The `cad` bar describes each mockup, and the packet carries the description. */
  bar?: BarId;
  /** Images of the `cad` bar's `reference/onshape/` a critic of this surface sees, each with its description. */
  references?: string[];
  /** What the mockup draws that this surface is not held to. */
  mockup_differences?: string[];
  /** The canned thread in the agent pane: a bundle of `tests/fixtures/lecturn/`. The capture's server then serves the seed hook, and no other. */
  thread?: string;
  /** Tabs behind a setting that is off as shipped: the capture's profile turns it on. */
  settings?: { partsWorkspace?: boolean };
  /** What must be in the page, and the overlay's element when the surface has one. Null until the surface is built. */
  ready: string | null;
  overlay: string | null;
  pane: SurfacePane | null;
  checks: string[];
  /** The sidecar build the capture must run on; checked against `<bin> --version` before launch. */
  sidecar?: SidecarKind;
  /** The packet's critic prompt, a file in `tests/bar/`; absent: `surface-critic-prompt.md`. */
  prompt?: string;
}

export type SurfacesSpec = Record<SurfaceId, SurfaceSpec>;

const hasCustomParts = (project: string): boolean => existsSync(join(project, "parts")) && readdirSync(join(project, "parts")).some((f) => f.endsWith(".part.toml"));

export function loadSurfaces(path = SURFACES_PATH): SurfacesSpec {
  const spec = readJson<SurfacesSpec>(path);
  for (const id of SURFACES) if (spec[id] === undefined) throw new Error(`surfaces.json: missing ${id}`);
  for (const id of Object.keys(spec)) if (!isSurfaceId(id)) throw new Error(`surfaces.json: unknown surface ${id}`);
  for (const id of SURFACES) {
    const { sidecar, prompt } = spec[id];
    if (sidecar !== undefined && sidecar !== "step" && sidecar !== "plain") throw new Error(`surfaces.json: ${id}: sidecar must be step or plain, not ${String(sidecar)}`);
    const { bar, references, seed, thread } = spec[id];
    if (bar !== undefined && bar !== "usability" && bar !== "cad") throw new Error(`surfaces.json: ${id}: bar must be usability or cad, not ${String(bar)}`);
    if (references !== undefined && bar !== "cad") throw new Error(`surfaces.json: ${id}: only the cad bar has reference images`);
    for (const r of references ?? []) if (!/^\d\d-[a-z0-9-]+\.png$/.test(r)) throw new Error(`surfaces.json: ${id}: reference ${r} is not a file name`);
    if (seed?.parts === true && !hasCustomParts(join(REPO_ROOT, "fixtures", seed.fixture))) throw new Error(`surfaces.json: ${id}: fixtures/${seed.fixture} has no custom parts`);
    for (const s of seed?.steps ?? []) if (!SEED_AUTHORS.includes(s.author)) throw new Error(`surfaces.json: ${id}: a step's author is person or agent, not ${String(s.author)}`);
    if (seed?.steps?.some((s) => s.restore !== undefined && (s.tool !== "part_edit" || s.arguments["part"] !== seed.earlier?.part)) === true) throw new Error(`surfaces.json: ${id}: only a part_edit of the seed's earlier part restores features`);
    if (thread !== undefined && !(THREAD_FIXTURES as readonly string[]).includes(thread)) throw new Error(`surfaces.json: ${id}: thread ${thread} is not a fixture`);
    if (prompt !== undefined && (!/^[a-z0-9-]+\.md$/.test(prompt) || !existsSync(join(BAR_DATA_DIR, prompt)))) throw new Error(`surfaces.json: ${id}: prompt ${prompt} is not a file in tests/bar/`);
  }
  return spec;
}

/** The critic prompt a surface's packet carries. */
export function surfacePromptPath(spec: SurfaceSpec): string {
  return spec.prompt === undefined ? SURFACE_CRITIC_PROMPT_PATH : join(BAR_DATA_DIR, spec.prompt);
}

/**
 * The sidecar kind a `rocketwright --version` line names: `step` when its
 * feature list (`rocketwright 0.1.0 (features: cea,step)`) holds `step`, else
 * `plain`.
 */
export function sidecarKindOf(versionLine: string): SidecarKind {
  const m = /\(features: ([^)]*)\)/.exec(versionLine);
  const features = m === null ? [] : m[1]!.split(",").map((f) => f.trim());
  return features.includes("step") ? "step" : "plain";
}

/** The surface that has no stand-in without STEP (deviation 38): `RW_BAR_NO_STEP` reports it unmet. */
export const STEP_ONLY_SURFACE: SurfaceId = "s-fab-step";

/** Which binary a surface runs on, and what it is: a capture never runs on a sidecar it was not built for. */
export type SidecarChoice =
  | { kind: "run"; bin: string; sidecar: SidecarKind; noStep: boolean }
  | { kind: "unmet"; reason: string }
  | { kind: "wrong"; reason: string };

/**
 * Picks the sidecar for one surface. A surface that names a kind takes
 * `RW_SIDECAR_STEP_BIN` or `RW_SIDECAR_PLAIN_BIN` when set, else
 * `RW_SIDECAR_BIN`, so one run can capture both kinds. With `RW_BAR_NO_STEP=1`
 * (deviation 38) a `step` surface other than `s-fab-step` takes the plain
 * build (`noStep`: its packet tells critics), and `s-fab-step` is unmet.
 * `version(bin)` returns the binary's `--version` line.
 */
export function chooseSidecar(id: SurfaceId, spec: SurfaceSpec, env: NodeJS.ProcessEnv, version: (bin: string) => string): SidecarChoice {
  const fallback = env["RW_SIDECAR_BIN"] || "rocketwright";
  const noStep = env["RW_BAR_NO_STEP"] === "1";
  if (spec.sidecar === "step" && noStep) {
    if (id === STEP_ONLY_SURFACE) return { kind: "unmet", reason: `surface ${id}: unmet (RW_BAR_NO_STEP=1: no sidecar built with STEP); nothing captured` };
    const bin = env["RW_SIDECAR_PLAIN_BIN"] || fallback;
    const found = sidecarKindOf(version(bin));
    if (found !== "plain") return { kind: "wrong", reason: `surface ${id}: RW_BAR_NO_STEP=1 wants a plain sidecar, but ${bin} is built with STEP` };
    return { kind: "run", bin, sidecar: "plain", noStep: true };
  }
  const bin = (spec.sidecar === "step" ? env["RW_SIDECAR_STEP_BIN"] : spec.sidecar === "plain" ? env["RW_SIDECAR_PLAIN_BIN"] : undefined) || fallback;
  const found = sidecarKindOf(version(bin));
  if (spec.sidecar !== undefined && found !== spec.sidecar) {
    const hint = spec.sidecar === "step" ? "set RW_SIDECAR_STEP_BIN to a sidecar built with STEP, or RW_BAR_NO_STEP=1" : "set RW_SIDECAR_PLAIN_BIN to a sidecar built without STEP";
    return { kind: "wrong", reason: `surface ${id}: needs a ${spec.sidecar} sidecar, but ${bin} is ${found} (${hint})` };
  }
  return { kind: "run", bin, sidecar: found, noStep: false };
}

/** What critics are told when a `step` surface ran on the plain sidecar (deviation 38). */
export const NO_STEP_NOTE = [
  "## Known difference: no STEP in this build",
  "",
  "This capture ran on a sidecar built without the STEP backend (`RW_BAR_NO_STEP=1`). The STEP format row therefore shows disabled, with the reason the app gives, where the mockup shows it enabled. That is the one known difference; do not fail the surface for it. Everything else is judged as usual.",
].join("\n");

export function surfaceSpec(id: SurfaceId, spec: SurfacesSpec = loadSurfaces()): SurfaceSpec {
  return spec[id];
}

export interface SurfaceMeasure {
  surface: SurfaceId;
  ready: boolean;
  overlay: { selector: string; present: boolean; rect: [number, number, number, number] | null } | null;
}

/** Readiness plus overlay presence: the surface counterpart of a page's token report. */
export async function measureSurface(page: PageLike, id: SurfaceId): Promise<SurfaceMeasure> {
  const spec = surfaceSpec(id);
  if (spec.ready === null) throw new Error(`surface ${id}: no ready selector in tests/bar/surfaces.json`);
  const rects = await measureSelectorRects(page, { ready: spec.ready, ...(spec.overlay === null ? {} : { overlay: spec.overlay }) });
  return {
    surface: id,
    ready: rects["ready"] !== null,
    overlay: spec.overlay === null ? null : { selector: spec.overlay, present: rects["overlay"] !== null, rect: rects["overlay"] ?? null },
  };
}

/** One line of the capture's report per failure; empty when the capture reached its surface. */
export function surfaceFailures(id: SurfaceId, spec: SurfaceSpec, seen: { measure?: SurfaceMeasure | undefined; pane?: SurfacePane | undefined }): string[] {
  const failures: string[] = [];
  const { measure, pane } = seen;
  if (measure === undefined) failures.push(`surface ${id}: no measurements`);
  else if (measure.surface !== id) failures.push(`surface ${id}: the window reports ${String(measure.surface)}`);
  else {
    if (!measure.ready) failures.push(`surface ${id}: not ready (${String(spec.ready)} not in the page)`);
    if (measure.overlay !== null && !measure.overlay.present) failures.push(`surface ${id}: overlay not shown (${measure.overlay.selector})`);
  }
  if (spec.pane !== null && pane !== spec.pane) failures.push(`surface ${id}: agent pane is ${String(pane)}, expected ${spec.pane}`);
  return failures;
}
