/**
 * Builds the critic packet for one page (plan "Critic protocol"): critics get
 * only the packet, never repo source or the concept source folders.
 *
 * Packet files: exemplar.png, capture.png, tokens.json, regions.json,
 * checklist.json, critic-prompt.md, manifest.json (+ motion clip when given).
 * Pages 01 and 06 also carry mockup.png (the approved embedded-chat mockup)
 * and current.png (the page's no-regression capture), and the manifest's
 * `references` names each reference image's source and the region it governs
 * (D23, `PAGE_REFERENCES`).
 *
 * CLI: `node e2e/bar/packet.ts --page 01 --capture <png> --tokens <report.json>
 *   [--regions <report.json>] [--clip <webm|mp4>] [--milestone M1] [--fidelity] [--out <dir>]`
 */
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, extname, join, resolve } from "node:path";
import type { TokenReport } from "../visual-tokens.ts";
import { cadBarDir, CHECKLIST_DIR, CRITIC_PROMPT_PATH, embedAssetsDir, exemplarDir, isPageId, readJson, reviewsDir, stableStringify, usabilityBarDir, type PageId, type SurfaceId } from "./paths.ts";
import { MILESTONES, loadRegions, type Checklist, type Milestone } from "./spec.ts";
import { surfacePromptPath, surfaceSpec, type SidecarKind, type SurfaceSpec } from "./surfaces.ts";

/** Path fragments a packet input may never come from (clean-room rules, builder brief). */
export const DENIED_PATH_FRAGMENTS = [
  "/openrocket/",
  "/references/openMotor/",
  "/references/jsbsim/",
  "/references/openscad/src/",
  "/artifacts/concepts/",
  "/findings/oracle-probe.md",
  "/findings/oracle-only.md",
  "/tmp/orprobe/",
];

/** The packet's reference images: the concept art, the approved mockup, the no-regression capture. */
export type ReferenceFile = "exemplar.png" | "mockup.png" | "current.png";

/** Where a reference image comes from (`exemplars`: the concept art dir; `embed`: the rocketwright-lecturn bar dir) and what it governs. */
export interface ReferenceSpec {
  dir: "exemplars" | "embed";
  source: string;
  role: string;
}

/** The approved mockup of the embedded Lecturn pane (page 01; byte-identical to Lecturn's copy). */
export const EMBED_MOCKUP = "rocketwright-embedded-chat.png";

/**
 * D23: per-page reference images and roles. Pages without an entry get the
 * concept art alone (`regions.json` `pages[page].exemplar`, governing the
 * whole page). The mockup shows page 01; on 06 it governs the pane only.
 */
export const PAGE_REFERENCES: Partial<Record<PageId, Partial<Record<ReferenceFile, ReferenceSpec>>>> = {
  "01": {
    "mockup.png": {
      dir: "embed",
      source: EMBED_MOCKUP,
      role: "Governs the agent pane: its composition (user avatar, tool rows, run card, approval card, chip strip, two-row composer footer) and theme. Unmodified approved mockup.",
    },
    "current.png": {
      dir: "embed",
      source: "current-01-capture.png",
      role: "Governs everything outside the agent pane: no regression from this capture.",
    },
    "exemplar.png": {
      dir: "exemplars",
      source: "01-assembly.png",
      role: "Governs theme fit (palette, density, type) across the page.",
    },
  },
  "06": {
    "exemplar.png": {
      dir: "exemplars",
      source: "06-liquid-simulator.png",
      role: "Governs everything outside the agent pane, and theme fit.",
    },
    "current.png": {
      dir: "embed",
      source: "current-06-capture.png",
      role: "Governs no regression outside the agent pane.",
    },
    "mockup.png": {
      dir: "embed",
      source: EMBED_MOCKUP,
      role: "Governs only the agent pane's composition (the mockup shows the same pane on page 01; nothing outside the pane).",
    },
  },
};

/** The reference images of a page's packet, in a fixed order. */
export function pageReferences(page: PageId, exemplar: string): [ReferenceFile, ReferenceSpec][] {
  const refs = PAGE_REFERENCES[page] ?? { "exemplar.png": { dir: "exemplars", source: exemplar, role: "The concept art for this page: it is the bar." } };
  return (["exemplar.png", "mockup.png", "current.png"] as const).flatMap((f) => (refs[f] === undefined ? [] : [[f, refs[f]] as [ReferenceFile, ReferenceSpec]]));
}

export interface PacketInput {
  page: PageId;
  capture: string;
  tokensReport: string;
  /** Region report; derived from the token report's proportions when absent. */
  regionsReport?: string;
  clip?: string;
  milestone: Milestone;
  fidelity: boolean;
  out: string;
  /** Overrides the exemplar directory (tests). */
  exemplars?: string;
  /** Overrides the embed bar assets directory (mockup, current captures; tests). */
  embedAssets?: string;
}

export interface PacketManifest {
  page: PageId;
  title: string;
  milestoneInScope: Milestone;
  fidelity: boolean;
  files: Record<string, string>;
  /** D23: each reference image's source file and the region it governs. */
  references: Partial<Record<ReferenceFile, { source: string; role: string }>>;
}

export function assertAllowedPath(path: string): void {
  const abs = resolve(path).replaceAll("\\", "/");
  for (const frag of DENIED_PATH_FRAGMENTS) {
    if (abs.includes(frag)) throw new Error(`packet: ${path} is under a clean-room-restricted path (${frag})`);
  }
}

function sha256(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

export function buildPacket(input: PacketInput): PacketManifest {
  const regions = loadRegions();
  const pr = regions.pages[input.page];
  const refs = pageReferences(input.page, pr.exemplar).map(([file, spec]) => ({
    file,
    spec,
    path: join(spec.dir === "exemplars" ? (input.exemplars ?? exemplarDir()) : (input.embedAssets ?? embedAssetsDir()), spec.source),
  }));
  const sources = [...refs.map((r) => r.path), input.capture, input.tokensReport, input.regionsReport, input.clip].filter(
    (p): p is string => p !== undefined,
  );
  for (const p of sources) {
    assertAllowedPath(p);
    if (!existsSync(p)) throw new Error(`packet: missing input ${p}`);
  }
  if (existsSync(input.out) && readdirSync(input.out).length > 0) {
    throw new Error(`packet: output directory ${input.out} is not empty`);
  }
  mkdirSync(input.out, { recursive: true });

  const tokens = readJson<TokenReport>(input.tokensReport);
  if (tokens.page !== input.page) throw new Error(`packet: token report is for page ${String(tokens.page)}, not ${input.page}`);
  const checklist = readJson<Checklist>(join(CHECKLIST_DIR, `${input.page}.json`));

  for (const r of refs) copyFileSync(r.path, join(input.out, r.file));
  copyFileSync(input.capture, join(input.out, "capture.png"));
  copyFileSync(input.tokensReport, join(input.out, "tokens.json"));
  if (input.regionsReport) copyFileSync(input.regionsReport, join(input.out, "regions.json"));
  else {
    writeFileSync(
      join(input.out, "regions.json"),
      stableStringify({ page: input.page, tolerance: tokens.tolerance.proportion, proportions: tokens.proportions }),
    );
  }
  writeFileSync(join(input.out, "checklist.json"), JSON.stringify(checklist, null, 2) + "\n");
  copyFileSync(CRITIC_PROMPT_PATH, join(input.out, "critic-prompt.md"));
  if (input.clip) copyFileSync(input.clip, join(input.out, `motion${extname(input.clip)}`));

  const files: Record<string, string> = {};
  for (const f of readdirSync(input.out).sort()) files[f] = sha256(join(input.out, f));
  const manifest: PacketManifest = {
    page: input.page,
    title: pr.title,
    milestoneInScope: input.milestone,
    fidelity: input.fidelity,
    files,
    references: Object.fromEntries(refs.map((r) => [r.file, { source: r.spec.source, role: r.spec.role }])),
  };
  writeFileSync(join(input.out, "manifest.json"), stableStringify(manifest));
  return manifest;
}

export interface SurfacePacketInput {
  surface: SurfaceId;
  capture: string;
  out: string;
  /** Overrides the usability bar directory (tests). */
  bar?: string;
  /** Overrides the custom-part bar directory (tests). */
  cadBar?: string;
  /** The sidecar build the capture ran on, recorded in the manifest. */
  sidecar?: SidecarKind;
  /** Sections appended to the critic prompt (deviation 38's known difference). */
  notes?: string[];
}

export interface PacketReference {
  source: string;
  role: string;
}

export interface SurfacePacketManifest {
  surface: SurfaceId;
  title: string;
  sidecar?: SidecarKind;
  files: Record<string, string>;
  /** By packet file: `mockup.png`, `existing.png`, and a custom-part surface's `existing-2.png` and `reference-*.png`. */
  references: Record<string, PacketReference>;
}

/**
 * The body of the `## <name>` or `### <name>` section of a Markdown file, up
 * to the next heading of that level or above. Throws without one: a critic is
 * never handed an image its bar says nothing about.
 */
export function describedImage(markdownPath: string, name: string): string {
  const lines = readFileSync(markdownPath, "utf8").split("\n");
  const level = (line: string): number => /^(#{1,6}) /.exec(line)?.[1]!.length ?? 0;
  const start = lines.findIndex((l) => level(l) > 0 && l.replace(/^#+ /, "").trim() === name);
  if (start < 0) throw new Error(`packet: ${markdownPath} has no entry for ${name}`);
  const depth = level(lines[start]!);
  const end = lines.findIndex((l, i) => i > start && level(l) > 0 && level(l) <= depth);
  const body = lines.slice(start + 1, end < 0 ? undefined : end).join("\n").trim();
  if (body === "") throw new Error(`packet: ${markdownPath} says nothing about ${name}`);
  return body;
}

interface SurfaceImage extends PacketReference {
  file: string;
  path: string;
}

/** Every image a surface's bar entry lists, and what the packet's `references.md` says about them. */
function surfaceReferences(spec: SurfaceSpec, bar: () => string, cadBar: () => string): { images: SurfaceImage[]; notes: string | null } {
  const cad = spec.bar === "cad";
  const mockups = join(cad ? cadBar() : bar(), "mockups");
  const existing = (file: string, name: string, role: string): SurfaceImage => ({ file, path: join(bar(), "existing", name), source: `existing/${name}`, role });
  const images: SurfaceImage[] = [
    { file: "mockup.png", path: join(mockups, spec.mockup), source: `mockups/${spec.mockup}`, role: "Approved mockup of this surface: direction and layout only. Copy, numbers and pixel positions are not requirements." },
    existing("existing.png", spec.existing, "The nearest existing page: the design language this surface must match."),
  ];
  if (spec.existing2 !== undefined) images.push(existing("existing-2.png", spec.existing2, "Another existing page, for the same design language."));
  if (!cad) return { images, notes: null };
  const onshape = join(cadBar(), "reference/onshape");
  const refs = (spec.references ?? []).map((name) => ({
    file: `reference-${name}`,
    path: join(onshape, name),
    source: `reference/onshape/${name}`,
    role: "Another product: how it arranges and behaves, never its colours, type, icons or wording.",
    said: describedImage(join(onshape, "README.md"), name),
  }));
  images.push(...refs.map(({ said: _said, ...image }) => image));
  const notes = [
    "# What the pictures show",
    `## mockup.png (${spec.mockup})`,
    describedImage(join(mockups, "index.md"), spec.mockup),
    "### Not held against the capture",
    (spec.mockup_differences ?? []).map((d) => `- ${d}`).join("\n"),
    ...refs.flatMap((r) => [`## ${r.file}`, r.said]),
  ];
  return { images, notes: `${notes.join("\n\n")}\n` };
}

/**
 * The critic packet for one B3 surface: capture, mockup, nearest existing
 * page, the checks critics tick before judging, the surface prompt, manifest.
 * A custom-part surface (`bar: "cad"`) adds a second existing page, its
 * reference images, and `references.md` with the bar's own words on each.
 * The surface has no tokens, regions or checklist (those are per page).
 */
export function buildSurfacePacket(input: SurfacePacketInput): SurfacePacketManifest {
  const spec = surfaceSpec(input.surface);
  const { images, notes: described } = surfaceReferences(spec, () => input.bar ?? usabilityBarDir(), () => input.cadBar ?? cadBarDir());
  for (const p of [...images.map((r) => r.path), input.capture]) {
    assertAllowedPath(p);
    if (!existsSync(p)) throw new Error(`packet: missing input ${p}`);
  }
  if (existsSync(input.out) && readdirSync(input.out).length > 0) throw new Error(`packet: output directory ${input.out} is not empty`);
  mkdirSync(input.out, { recursive: true });

  for (const r of images) copyFileSync(r.path, join(input.out, r.file));
  copyFileSync(input.capture, join(input.out, "capture.png"));
  if (described !== null) writeFileSync(join(input.out, "references.md"), described);
  const prompt = readFileSync(surfacePromptPath(spec), "utf8");
  const notes = input.notes ?? [];
  writeFileSync(join(input.out, "critic-prompt.md"), notes.length === 0 ? prompt : `${prompt.trimEnd()}\n\n${notes.map((n) => n.trim()).join("\n\n")}\n`);
  writeFileSync(join(input.out, "checks.json"), `${JSON.stringify({ surface: input.surface, checks: spec.checks }, null, 2)}\n`);

  const files: Record<string, string> = {};
  for (const f of readdirSync(input.out).sort()) files[f] = sha256(join(input.out, f));
  const manifest: SurfacePacketManifest = {
    surface: input.surface,
    title: spec.title,
    ...(input.sidecar === undefined ? {} : { sidecar: input.sidecar }),
    files,
    references: Object.fromEntries(images.map(({ file, source, role }) => [file, { source, role }])),
  };
  writeFileSync(join(input.out, "manifest.json"), stableStringify(manifest));
  return manifest;
}

function main(argv: string[]): number {
  const arg = (name: string): string | undefined => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : undefined;
  };
  const page = arg("--page");
  const capture = arg("--capture");
  const tokensReport = arg("--tokens");
  const milestone = (arg("--milestone") ?? "M1") as Milestone;
  if (!page || !isPageId(page) || !capture || !tokensReport || !MILESTONES.includes(milestone)) {
    console.error("usage: node e2e/bar/packet.ts --page 01..06 --capture <png> --tokens <report> [--regions <report>] [--clip <file>] [--milestone M1..M5] [--fidelity] [--out <dir>]");
    return 2;
  }
  const base = reviewsDir();
  const out = arg("--out") ?? (base ? join(base, "visual", `${page}.critics`, "packet") : undefined);
  if (!out) {
    console.error("packet: pass --out <dir> (no maintainer artifacts/ directory above the repo)");
    return 2;
  }
  const regionsReport = arg("--regions");
  const clip = arg("--clip");
  const manifest = buildPacket({
    page,
    capture,
    tokensReport,
    milestone,
    fidelity: argv.includes("--fidelity"),
    out,
    ...(regionsReport ? { regionsReport } : {}),
    ...(clip ? { clip } : {}),
  });
  console.log(`packet ${basename(out)}: ${Object.keys(manifest.files).join(", ")} -> ${out}`);
  return 0;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
