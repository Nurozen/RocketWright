/**
 * B3 surface tooling (`bar/surfaces.ts`, `bar/visual.ts`, `buildSurfacePacket`):
 * the surface table, the "not built yet" report, the seeded Recents, the
 * surface critic packet, and the component-export surfaces' sidecar rule,
 * hidden save folder and capture manifest.
 */
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { parseRecents } from "../../apps/desktop/src/recents.ts";
import { PANE_OVERLAY_SELECTOR } from "../../apps/desktop/src/surfacePane.ts";
import { OVERLAY_SELECTOR } from "../../apps/web/src/embed/bridge.ts";
import { createHash } from "node:crypto";
import { buildSurfacePacket } from "../bar/packet.ts";
import { BAR_DATA_DIR, FABRICATE_CRITIC_PROMPT_PATH, isSurfaceId, PARTS_CRITIC_PROMPT_PATH, REPO_ROOT, SURFACE_CRITIC_PROMPT_PATH, SURFACES, type SurfaceId } from "../bar/paths.ts";
import { createPreferences } from "../../apps/desktop/src/preferences.ts";
import { STAND_IN_NOTE, stepMeta } from "../bar/seed-steps.ts";
import { chooseSidecar, loadSurfaces, NO_STEP_NOTE, sidecarKindOf, surfaceFailures, surfacePromptPath, type SurfaceSpec } from "../bar/surfaces.ts";
import { headCommit, notBuiltLine, parseArgs, SEEDED_RECENTS, seedSurfaceFixture, SURFACE_CAPTURE_DIR, SURFACE_CLOCK_MS, surfaceDesktopArgs, surfaceReport, surfaceScript, writeCaptureManifest, writeSurfaceSeed } from "../bar/visual.ts";

const specs = loadSurfaces();
const temps: string[] = [];
function temp(): string {
  const d = mkdtempSync(join(tmpdir(), "rw-surfaces-test-"));
  temps.push(d);
  return d;
}
afterEach(() => {
  for (const d of temps.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("surface table (tests/bar/surfaces.json)", () => {
  it("lists exactly the twenty-one surfaces, each with its mockup and checks", () => {
    expect(SURFACES).toHaveLength(21);
    expect(Object.keys(specs).sort()).toEqual([...SURFACES].sort());
    for (const id of SURFACES) {
      expect(specs[id].mockup, id).toMatch(/^(0[1-9]|10)-.+\.png$/);
      expect(specs[id].existing, id).toMatch(/\.png$/);
      expect(specs[id].checks.length, id).toBeGreaterThan(0);
    }
  });

  it("gives every built surface a ready selector and a pane case, so its capture is checked", () => {
    for (const id of SURFACES) {
      if (surfaceScript(id) === null) continue;
      expect(specs[id].ready, id).not.toBeNull();
      expect(specs[id].pane, id).not.toBeNull();
    }
  });

  it("adds the seven component-export surfaces on the printable kit as it is, with their own prompt", () => {
    const fab = SURFACES.filter((id) => id.startsWith("s-fab-") || id === "s-quick-export");
    expect(fab).toEqual(["s-fab-bed", "s-fab-step", "s-fab-outline", "s-fab-files", "s-fab-warning", "s-fab-result", "s-quick-export"]);
    const mockups = { "s-fab-bed": "04-print-bed.png", "s-fab-step": "05-step-design.png", "s-fab-outline": "06-ring-dxf.png", "s-fab-files": "07-batch-stl.png", "s-fab-warning": "08-loose-rings.png", "s-fab-result": "09-project-result.png", "s-quick-export": "10-tree-shortcut.png" } as Record<string, string>;
    for (const id of fab) {
      const s = specs[id];
      expect(s.mockup, id).toBe(mockups[id]);
      expect(s.existing, id).toBe("design-assembly.png");
      expect(s.boot, id).toBe("project");
      expect(s.seed, id).toEqual({ fixture: "printable-kit", name: "printable-kit", label: "Printable kit", ops: [] });
      expect(surfacePromptPath(s), id).toBe(FABRICATE_CRITIC_PROMPT_PATH);
      // Built or not, the readiness the drive and the capture wait on is fixed now, for the panel builder.
      expect(s.ready, id).not.toBeNull();
      expect(s.pane, id).toBe(id === "s-quick-export" ? "visible" : "overlay");
      expect(s.sidecar, id).toBe(id === "s-fab-outline" ? "plain" : "step");
    }
    // STEP disabled with its reason needs the plain build; everything else captures on the STEP build.
    expect(specs["s-fab-outline"].checks.join(" ")).toMatch(/STEP row is disabled/);
    // C6: a critic of the result reads the destination, the skipped part and its reason.
    expect(specs["s-fab-result"].checks.join(" ")).toMatch(/destination folder/);
    expect(specs["s-fab-result"].checks.join(" ")).toMatch(/skipped part \(Parachute, chute\) with its reason/);
    expect(specs["s-fab-result"].overlay).toBe('[data-testid="fabricate.result"][data-state="written"]');
    for (const id of fab) expect(specs[id].checks.join(" "), id).toMatch(/\.(stl|3mf|step|dxf)\b|STL files|size/);
  });

  it("gives the older surfaces the shared prompt and no sidecar rule", () => {
    for (const id of ["s-welcome", "s-check-issues", "s-liquid-editor"] as const) {
      expect(surfacePromptPath(specs[id])).toBe(SURFACE_CRITIC_PROMPT_PATH);
      expect(specs[id].sidecar).toBeUndefined();
    }
  });

  it("refuses a bad sidecar kind or a prompt that is not in tests/bar", () => {
    const dir = temp();
    const write = (patch: Partial<SurfaceSpec>) => {
      const p = join(dir, "surfaces.json");
      writeFileSync(p, JSON.stringify({ ...specs, "s-fab-bed": { ...specs["s-fab-bed"], ...patch } }));
      return p;
    };
    expect(() => loadSurfaces(write({ sidecar: "doubles" as never }))).toThrow(/sidecar must be step or plain/);
    expect(() => loadSurfaces(write({ prompt: "../secret.md" }))).toThrow(/not a file in tests\/bar/);
    expect(() => loadSurfaces(write({ prompt: "missing-prompt.md" }))).toThrow(/not a file in tests\/bar/);
  });

  it("keeps surface data out of the frozen checklists", () => {
    expect(existsSync(join(BAR_DATA_DIR, "checklists/s-welcome.json"))).toBe(false);
  });

  it("uses the page's own overlay selector, so a capture classifies overlays as the pane does", () => {
    expect(PANE_OVERLAY_SELECTOR).toBe(OVERLAY_SELECTOR);
  });
});

describe("surface arguments", () => {
  it("accepts every surface, built or not, and captures no page unless asked", () => {
    const a = parseArgs(["--surfaces", SURFACES.join(",")]);
    expect(a.surfaces).toEqual([...SURFACES]);
    expect(a.pages).toEqual([]);
    expect(parseArgs(["--surfaces", "s-welcome", "--pages", "02"]).pages.map((p) => p.page)).toEqual(["02"]);
    expect(parseArgs([]).pages.map((p) => p.page)).toEqual(["01"]);
    expect(parseArgs([]).surfaces).toEqual([]);
  });

  it("refuses an unknown surface", () => {
    expect(() => parseArgs(["--surfaces", "s-nope"])).toThrow(/unknown surface s-nope/);
    expect(isSurfaceId("s-nope")).toBe(false);
  });

  it("boots with no project or the sample, and always on the frozen clock", () => {
    const zero = surfaceDesktopArgs("s-welcome", "/o", "/d/s-welcome.ts", null);
    expect(zero).toContain("--zero-project");
    expect(zero).not.toContain("--project");
    expect(zero[zero.indexOf("--query") + 1]).toBe("surface=s-welcome");
    expect(zero[zero.indexOf("--freeze-clock") + 1]).toBe(String(SURFACE_CLOCK_MS));
    const sample = surfaceDesktopArgs("s-project-menu", "/o", "/d/s.ts", "/p/Sample rocket");
    expect(sample.slice(sample.indexOf("--project"), sample.indexOf("--project") + 2)).toEqual(["--project", "/p/Sample rocket"]);
    expect(sample).not.toContain("--zero-project");
  });

  it("passes the hidden save folder only when given one", () => {
    const args = surfaceDesktopArgs("s-fab-files", "/o", "/d/s.ts", "/p/printable-kit", "/s/Exports");
    expect(args[args.indexOf("--hidden-save-dir") + 1]).toBe("/s/Exports");
    expect(surfaceDesktopArgs("s-welcome", "/o", "/d/s.ts", null)).not.toContain("--hidden-save-dir");
  });

  it("opens a surface in a window of the size asked for", () => {
    const { size } = parseArgs(["--surfaces", "s-parts-agent", "--size", "1280x800"]);
    const args = surfaceDesktopArgs("s-parts-agent", "/o", "/d/s.ts", "/p/Night launch", null, size);
    expect(args.slice(args.indexOf("--width"), args.indexOf("--width") + 4)).toEqual(["--width", "1280", "--height", "800"]);
    expect(parseArgs(["--surfaces", "s-parts-agent"]).size).toBeNull();
    expect(() => parseArgs(["--surfaces", "s-parts-agent", "--size", "small"])).toThrow(/--size/);
    // A page's regions are measured at the size of its mockup.
    expect(() => parseArgs(["--pages", "01", "--size", "1280x800"])).toThrow(/for surfaces only/);
  });

  it("names a surface without a script as not built, never as captured", () => {
    expect(surfaceScript("s-welcome", SURFACE_CAPTURE_DIR)).not.toBeNull();
    const empty = temp();
    expect(surfaceScript("s-add-part", empty)).toBeNull();
    expect(notBuiltLine("s-add-part")).toBe("surface s-add-part: not built yet (no capture script app/e2e/capture/surfaces/s-add-part.ts); nothing captured");
  });
});

describe("seeded surface fixture", () => {
  const init = (made: string[]) => (dir: string, name: string, template: string) => {
    made.push(`${name}:${template}`);
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "rocketwright.toml"), "");
  };

  it("seeds three Recents, one of them missing, in a profile main can read", () => {
    const made: string[] = [];
    const f = seedSurfaceFixture("zero-project", SURFACE_CLOCK_MS, init(made));
    temps.push(f.scratch);
    expect(f.project).toBeNull();
    expect(readdirSync(f.saves)).toEqual([]);
    expect(f.saves.startsWith(f.documents)).toBe(true);
    expect(f.profile.startsWith(f.scratch)).toBe(true);
    const parsed = parseRecents(readFileSync(join(f.profile, "recents.json"), "utf8"));
    expect(parsed.recents.map((r) => r.name)).toEqual(SEEDED_RECENTS.map((r) => r.name));
    expect(parsed.lastActive).toBeNull();
    expect(parsed.recents.map((r) => existsSync(join(r.dir, "rocketwright.toml")))).toEqual([true, true, false]);
    expect(Date.parse(parsed.recents[0]!.lastOpened)).toBeLessThan(SURFACE_CLOCK_MS);
    expect(made).toEqual(["weekend-flyer:empty", "altitude-study:empty"]);
  });

  it("keeps the open sample out of Recents: it would be omitted from the menu's list", () => {
    const made: string[] = [];
    const f = seedSurfaceFixture("project", SURFACE_CLOCK_MS, init(made));
    temps.push(f.scratch);
    expect(f.project).toBe(join(f.documents, "RocketWright", "Sample rocket"));
    expect(made.at(-1)).toBe("Sample rocket:sample");
    const parsed = parseRecents(readFileSync(join(f.profile, "recents.json"), "utf8"));
    expect(parsed.recents.map((r) => r.dir)).not.toContain(f.project);
  });

  it("opens a surface's seeded project in place of the sample, never in Recents", () => {
    const made: string[] = [];
    const written: string[] = [];
    const f = seedSurfaceFixture("project", SURFACE_CLOCK_MS, init(made), { name: "Research vehicle", write: (dir) => written.push(dir) });
    temps.push(f.scratch);
    expect(f.project).toBe(join(f.documents, "RocketWright", "Research vehicle"));
    expect(written).toEqual([f.project]);
    expect(made).toEqual(["weekend-flyer:empty", "altitude-study:empty"]);
    expect(parseRecents(readFileSync(join(f.profile, "recents.json"), "utf8")).recents.map((r) => r.dir)).not.toContain(f.project);
  });

  it("copies the fixture without its seeding files and applies the ops through the CLI", () => {
    const fixtures = temp();
    const from = join(fixtures, "vehicle");
    mkdirSync(join(from, "parts"), { recursive: true });
    for (const name of ["rocket.rw.toml", "parts/fin_can.rw.toml", "seed.sh", "seed.expected.json"]) writeFileSync(join(from, name), "");
    const log = join(temp(), "args");
    const rw = join(temp(), "rw");
    writeFileSync(rw, `#!/bin/sh\nprintf '%s\\n' "$@" > '${log}'\n`);
    chmodSync(rw, 0o755);
    const dir = join(temp(), "Vehicle");
    const ops = [{ op: "replace", path: "/c/nose/shoulder/od", value: "53.5 mm" }];
    writeSurfaceSeed({ fixture: "vehicle", name: "Vehicle", label: "Broken", ops }, dir, rw, fixtures);
    expect(readdirSync(dir).sort()).toEqual(["parts", "rocket.rw.toml"]);
    expect(readFileSync(log, "utf8").trim().split("\n")).toEqual(["-C", dir, "call", "--label", "Broken", "model_patch", JSON.stringify({ ops })]);
  });

  it("opens a seed with no ops as the fixture, with no model_patch (no recorded step)", () => {
    const fixtures = temp();
    mkdirSync(join(fixtures, "kit"));
    writeFileSync(join(fixtures, "kit/rocket.rw.toml"), "");
    const log = join(temp(), "args");
    const rw = join(temp(), "rw");
    writeFileSync(rw, `#!/bin/sh\nprintf '%s\\n' "$@" > '${log}'\n`);
    chmodSync(rw, 0o755);
    const dir = join(temp(), "kit");
    writeSurfaceSeed({ fixture: "kit", name: "kit", label: "Kit", ops: [] }, dir, rw, fixtures);
    expect(readdirSync(dir)).toEqual(["rocket.rw.toml"]);
    expect(existsSync(log)).toBe(false);
  });
});

describe("surface scripts", () => {
  // Captures run the real app with RW_TEST_HOOKS off (`captureSurface`), where `Hooks.open` throws.
  // `Hooks.seedOnly` hands a script the thread importer alone.
  it("never open the test hooks", () => {
    const scripts = SURFACES.map((id) => surfaceScript(id, SURFACE_CAPTURE_DIR)).filter((s) => s !== null);
    expect(scripts.filter((s) => /\bHooks\.open\b/.test(readFileSync(s, "utf8")))).toEqual([]);
  });

  it("seed a thread only where the surface has one, so the server serves the hook they use", () => {
    for (const id of SURFACES) {
      const script = surfaceScript(id, SURFACE_CAPTURE_DIR);
      if (script === null) continue;
      expect(/\b(Hooks\.seedOnly|openTold)\(/.test(readFileSync(script, "utf8")), id).toBe(specs[id].thread !== undefined);
    }
  });

  it("seeds Check issues from the research vehicle, with one edit", () => {
    expect(specs["s-check-issues"].seed).toMatchObject({ fixture: "research-vehicle", ops: [{ path: "/c/nose/shoulder/od" }] });
  });
});

describe("custom-part surfaces", () => {
  const ids = ["s-parts-studio", "s-parts-sketch", "s-parts-fillet", "s-assembly-custom", "s-parts-agent", "s-assembly-night"] as const;

  it("stand on the lit night-launch rocket with its custom parts, and carry their own prompt, two existing pages and what the mockup is not held to", () => {
    expect(SURFACES.filter((id) => specs[id].bar === "cad")).toEqual([...ids]);
    ids.forEach((id, i) => {
      const s = specs[id];
      expect(s.mockup.slice(0, 2), id).toBe(`0${i + 1}`);
      expect([s.existing, s.existing2], id).toEqual(["design-assembly.png", "design-fins.png"]);
      expect(s.seed, id).toMatchObject({ fixture: "night-launch-lit", parts: true });
      expect(surfacePromptPath(s), id).toBe(PARTS_CRITIC_PROMPT_PATH);
      expect(s.mockup_differences?.length, id).toBeGreaterThan(0);
      expect(s.settings?.partsWorkspace === true, id).toBe(id.startsWith("s-parts-"));
    });
  });

  it("tells the story of the shared part with a person's step and then the agent's", () => {
    const steps = specs["s-parts-agent"].seed?.steps ?? [];
    expect(steps.map((s) => [s.author, s.label])).toEqual([
      ["person", "Take the light strips off"],
      ["person", "Tube without its flats"],
      ["person", "Move the wire hole"],
      ["agent", "Cut the first flat"],
      ["agent", "Cut four flats"],
    ]);
    expect(stepMeta(steps[2]!)).toEqual({ "rw/origin": "ui", "rw/thread": "ui", "rw/label": "Move the wire hole" });
    expect(stepMeta(steps[4]!)).toEqual({ "rw/origin": "mcp", "rw/thread": "seeded", "rw/label": "Cut four flats" });
  });

  it("refuses an unknown author, a reference that is a path, and a thread that is not a fixture", () => {
    const dir = temp();
    const load = (patch: Partial<SurfaceSpec>) => {
      const p = join(dir, "surfaces.json");
      writeFileSync(p, JSON.stringify({ ...specs, "s-parts-agent": { ...specs["s-parts-agent"], ...patch } }));
      return () => loadSurfaces(p);
    };
    const seed = specs["s-parts-agent"].seed!;
    expect(load({ seed: { ...seed, steps: [{ ...seed.steps![2]!, restore: { features: ["Flats"] } }] } })).toThrow(/only a part_edit of the seed's earlier part/);
    expect(load({ seed: { ...seed, steps: [{ ...seed.steps![0]!, author: "robot" as never }] } })).toThrow(/author is person or agent, not robot/);
    expect(load({ seed: { ...seed, fixture: "simple" } })).toThrow(/fixtures\/simple has no custom parts/);
    expect(load({ references: ["../README.md"] })).toThrow(/not a file name/);
    expect(load({ thread: "s-nope" })).toThrow(/thread s-nope is not a fixture/);
  });

  it("writes the settings a surface needs into the profile main reads", () => {
    const f = seedSurfaceFixture("zero-project", SURFACE_CLOCK_MS, (dir) => mkdirSync(dir, { recursive: true }), null, { partsWorkspace: true });
    temps.push(f.scratch);
    expect(createPreferences({ file: join(f.profile, "preferences.json"), readOnly: true }).get().partsWorkspace).toBe(true);
  });
});

describe("surface capture checks", () => {
  const spec: SurfaceSpec = { ...specs["s-new-project"] };
  const ok = { surface: "s-new-project" as SurfaceId, ready: true, overlay: { selector: '[role="dialog"]', present: true, rect: [1, 2, 3, 4] as [number, number, number, number] } };

  it("passes readiness plus overlay presence, with no region table", () => {
    expect(surfaceFailures("s-new-project", spec, { measure: ok, pane: "absent" })).toEqual([]);
  });

  it("fails without readiness, without the overlay, or with the wrong pane case", () => {
    expect(surfaceFailures("s-new-project", spec, { measure: { ...ok, ready: false }, pane: "absent" })).toEqual([expect.stringMatching(/not ready/)]);
    expect(surfaceFailures("s-new-project", spec, { measure: { ...ok, overlay: { ...ok.overlay, present: false, rect: null } }, pane: "absent" })).toEqual([expect.stringMatching(/overlay not shown/)]);
    expect(surfaceFailures("s-new-project", spec, { measure: ok, pane: "visible" })).toEqual([expect.stringMatching(/agent pane is visible, expected absent/)]);
    expect(surfaceFailures("s-new-project", spec, {})).toEqual([expect.stringMatching(/no measurements/), expect.stringMatching(/agent pane is undefined/)]);
  });

  it("does not hold a surface to a pane case it has not chosen", () => {
    expect(surfaceFailures("s-new-project", { ...spec, pane: null }, { measure: ok, pane: "overlay" })).toEqual([]);
  });

  it("fails a run that wrote no capture, however far it got", () => {
    const { pass, lines } = surfaceReport("s-new-project", spec, { page: { status: "ready" }, drive: null, measure: ok, surfacePane: "absent" });
    expect(pass).toBe(false);
    expect(lines).toContain("  surface s-new-project: no capture written");
    expect(surfaceReport("s-new-project", spec, { page: { status: "ready" }, measure: ok, surfacePane: "absent", capture: { path: "/c.png", width: 1, height: 1 } }, false).pass).toBe(false);
  });

  it("reports the measured state", () => {
    const { pass, lines } = surfaceReport("s-new-project", spec, { page: { status: "ready" }, drive: { state: { dialog: "New project" } }, measure: ok, surfacePane: "absent", capture: { path: "/c.png", width: 1536, height: 1024 } });
    expect(pass).toBe(true);
    expect(lines).toContain("surface s-new-project (New project): reached");
    expect(lines).toContain("  overlay [role=\"dialog\"]: shown");
  });
});

describe("sidecar rule", () => {
  const versions: Record<string, string> = { "/step": "rocketwright 0.1.0 (features: cea,step)", "/plain": "rocketwright 0.1.0", "/doubles": "rocketwright 0.1.0 (features: doubles)" };
  const version = (bin: string) => versions[bin] ?? "";

  it("reads the kind from the --version feature list", () => {
    expect(sidecarKindOf("rocketwright 0.1.0 (features: step)")).toBe("step");
    expect(sidecarKindOf("rocketwright 0.1.0 (features: cea,step)")).toBe("step");
    expect(sidecarKindOf("rocketwright 0.1.0 (features: doubles)")).toBe("plain");
    expect(sidecarKindOf("rocketwright 0.1.0")).toBe("plain");
    expect(sidecarKindOf("rocketwright 0.1.0 (features: stepper)")).toBe("plain");
  });

  it("runs each surface on the build it names, from its own variable or RW_SIDECAR_BIN", () => {
    expect(chooseSidecar("s-fab-step", specs["s-fab-step"], { RW_SIDECAR_BIN: "/step" }, version)).toEqual({ kind: "run", bin: "/step", sidecar: "step", noStep: false });
    expect(chooseSidecar("s-fab-step", specs["s-fab-step"], { RW_SIDECAR_BIN: "/plain", RW_SIDECAR_STEP_BIN: "/step" }, version)).toEqual({ kind: "run", bin: "/step", sidecar: "step", noStep: false });
    expect(chooseSidecar("s-fab-outline", specs["s-fab-outline"], { RW_SIDECAR_BIN: "/step", RW_SIDECAR_PLAIN_BIN: "/plain" }, version)).toEqual({ kind: "run", bin: "/plain", sidecar: "plain", noStep: false });
    // A surface with no rule takes RW_SIDECAR_BIN and records what it is.
    expect(chooseSidecar("s-welcome", specs["s-welcome"], { RW_SIDECAR_BIN: "/step" }, version)).toEqual({ kind: "run", bin: "/step", sidecar: "step", noStep: false });
  });

  it("refuses a capture on the wrong build", () => {
    const step = chooseSidecar("s-fab-files", specs["s-fab-files"], { RW_SIDECAR_BIN: "/plain" }, version);
    expect(step.kind).toBe("wrong");
    expect(step.kind === "wrong" && step.reason).toMatch(/needs a step sidecar, but \/plain is plain/);
    const plain = chooseSidecar("s-fab-outline", specs["s-fab-outline"], { RW_SIDECAR_BIN: "/step" }, version);
    expect(plain.kind === "wrong" && plain.reason).toMatch(/needs a plain sidecar/);
  });

  it("with RW_BAR_NO_STEP=1, puts every step surface but s-fab-step on the plain build and reports s-fab-step unmet", () => {
    const env = { RW_SIDECAR_BIN: "/plain", RW_BAR_NO_STEP: "1" };
    for (const id of ["s-fab-bed", "s-fab-files", "s-fab-warning", "s-fab-result", "s-quick-export"] as const) {
      expect(chooseSidecar(id, specs[id], env, version), id).toEqual({ kind: "run", bin: "/plain", sidecar: "plain", noStep: true });
    }
    expect(chooseSidecar("s-fab-outline", specs["s-fab-outline"], env, version)).toEqual({ kind: "run", bin: "/plain", sidecar: "plain", noStep: false });
    const unmet = chooseSidecar("s-fab-step", specs["s-fab-step"], env, version);
    expect(unmet).toEqual({ kind: "unmet", reason: "surface s-fab-step: unmet (RW_BAR_NO_STEP=1: no sidecar built with STEP); nothing captured" });
    expect(chooseSidecar("s-fab-bed", specs["s-fab-bed"], { RW_SIDECAR_BIN: "/step", RW_BAR_NO_STEP: "1" }, version).kind).toBe("wrong");
  });
});

describe("capture manifest (gate.py b3)", () => {
  it("names the commit, the surface, the sidecar kind and the capture's sha256", () => {
    const dir = temp();
    writeFileSync(join(dir, "capture.png"), "png bytes");
    const m = writeCaptureManifest(dir, { commit: "abc123", surface: "s-fab-files", sidecar: "step", no_step: false });
    const sha = createHash("sha256").update("png bytes").digest("hex");
    expect(m).toEqual({ commit: "abc123", surface: "s-fab-files", sidecar: "step", no_step: false, capture_sha256: sha });
    // The field names gate.py's MANIFEST_FIELDS reads first.
    expect(JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"))).toEqual(m);
  });

  it("reads the commit from the repository", () => {
    expect(headCommit(REPO_ROOT)).toMatch(/^[0-9a-f]{40}$/);
    expect(headCommit(temp())).toBe("unknown");
  });
});

describe("surface critic packet", () => {
  it("carries the capture, the mockup, the nearest page, the checks and the surface prompt", () => {
    const bar = temp();
    mkdirSync(join(bar, "mockups"));
    mkdirSync(join(bar, "existing"));
    writeFileSync(join(bar, "mockups/01-welcome.png"), "mock");
    writeFileSync(join(bar, "existing/design-assembly.png"), "exist");
    const dir = temp();
    writeFileSync(join(dir, "capture.png"), "cap");
    const out = join(dir, "packet");
    const manifest = buildSurfacePacket({ surface: "s-welcome", capture: join(dir, "capture.png"), out, bar });
    expect(Object.keys(manifest.files).sort()).toEqual(["capture.png", "checks.json", "critic-prompt.md", "existing.png", "mockup.png"]);
    expect(readFileSync(join(out, "mockup.png"), "utf8")).toBe("mock");
    expect(readFileSync(join(out, "existing.png"), "utf8")).toBe("exist");
    expect(readFileSync(join(out, "critic-prompt.md"), "utf8")).toBe(readFileSync(SURFACE_CRITIC_PROMPT_PATH, "utf8"));
    expect(JSON.parse(readFileSync(join(out, "checks.json"), "utf8"))).toEqual({ surface: "s-welcome", checks: specs["s-welcome"].checks });
    expect(manifest.references["mockup.png"]!.source).toBe("mockups/01-welcome.png");
    expect(JSON.parse(readFileSync(join(out, "manifest.json"), "utf8"))).toEqual(manifest);
  });

  it("gives a component-export surface its own prompt, and tells critics when the plain build stood in", () => {
    const bar = temp();
    mkdirSync(join(bar, "mockups"));
    mkdirSync(join(bar, "existing"));
    writeFileSync(join(bar, "mockups/07-batch-stl.png"), "mock");
    writeFileSync(join(bar, "existing/design-assembly.png"), "exist");
    const dir = temp();
    writeFileSync(join(dir, "capture.png"), "cap");
    const plain = buildSurfacePacket({ surface: "s-fab-files", capture: join(dir, "capture.png"), out: join(dir, "a"), bar, sidecar: "step" });
    expect(readFileSync(join(dir, "a/critic-prompt.md"), "utf8")).toBe(readFileSync(FABRICATE_CRITIC_PROMPT_PATH, "utf8"));
    expect(plain.sidecar).toBe("step");
    const noStep = buildSurfacePacket({ surface: "s-fab-files", capture: join(dir, "capture.png"), out: join(dir, "b"), bar, sidecar: "plain", notes: [NO_STEP_NOTE] });
    const prompt = readFileSync(join(dir, "b/critic-prompt.md"), "utf8");
    expect(prompt.startsWith(readFileSync(FABRICATE_CRITIC_PROMPT_PATH, "utf8").trimEnd())).toBe(true);
    expect(prompt).toMatch(/Known difference: no STEP in this build/);
    expect(noStep.sidecar).toBe("plain");
    expect(noStep.files["critic-prompt.md"]).toBe(createHash("sha256").update(prompt).digest("hex"));
  });

  it("asks fabricate critics for files and sizes and lists where the mockups depart from the build", () => {
    const prompt = readFileSync(FABRICATE_CRITIC_PROMPT_PATH, "utf8");
    expect(prompt).toMatch(/Read back the files/);
    expect(prompt).toMatch(/Ring nesting in the tree/);
    expect(prompt).toMatch(/Row order of mockup 07/);
    expect(prompt).toMatch(/body, lug, bulkhead, coupler, fins, airfoil fins, mount, forward ring, rail button, aft ring/);
    expect(prompt).toMatch(/\*\*Section\.\*\* Only mockup 05/);
    // The verdict carries gate.py b3's clause and readback names.
    for (const key of ["content_layout", "consistent", "no_broken", "readback", "destination", "skipped", "reason", "capture_sha256", "run_id"]) expect(prompt).toContain(`"${key}"`);
  });

  describe("of a custom-part surface", () => {
    const bars = () => {
      const [bar, cadBar] = [temp(), temp()];
      for (const d of [join(bar, "existing"), join(cadBar, "mockups"), join(cadBar, "reference/onshape")]) mkdirSync(d, { recursive: true });
      for (const n of ["design-assembly.png", "design-fins.png"]) writeFileSync(join(bar, "existing", n), n);
      writeFileSync(join(cadBar, "mockups/01-part-studio.png"), "mock");
      writeFileSync(join(cadBar, "mockups/index.md"), "Intro.\n\n## 01-part-studio.png\n\n**On screen.** The sled.\n\n## 02-sketch-mode.png\n\nAnother.\n");
      const refs = specs["s-parts-studio"].references!;
      for (const n of refs) writeFileSync(join(cadBar, "reference/onshape", n), n);
      writeFileSync(join(cadBar, "reference/onshape/README.md"), `# R\n\n## Images\n\n${refs.map((n) => `### ${n}\n\nWhat ${n} shows.\n\nPins: a thing.\n`).join("\n")}\n## Rules\n\nNot for critics.\n`);
      const dir = temp();
      writeFileSync(join(dir, "capture.png"), "cap");
      return { bar, cadBar, dir, refs };
    };

    it("holds every file its bar entry lists, with the bar's words on each", () => {
      const { bar, cadBar, dir, refs } = bars();
      const manifest = buildSurfacePacket({ surface: "s-parts-studio", capture: join(dir, "capture.png"), out: join(dir, "packet"), bar, cadBar });
      const spec = specs["s-parts-studio"];
      expect(refs.length).toBeGreaterThan(0);
      expect(Object.keys(manifest.files).sort()).toEqual(["capture.png", "checks.json", "critic-prompt.md", "existing-2.png", "existing.png", "mockup.png", ...refs.map((r) => `reference-${r}`), "references.md"].sort());
      const read = (f: string) => readFileSync(join(dir, "packet", f), "utf8");
      expect([read("mockup.png"), read("existing.png"), read("existing-2.png")]).toEqual(["mock", "design-assembly.png", "design-fins.png"]);
      expect(read("critic-prompt.md")).toBe(readFileSync(PARTS_CRITIC_PROMPT_PATH, "utf8"));
      const said = read("references.md");
      expect(said).toContain("**On screen.** The sled.");
      expect(said).not.toContain("Another.");
      expect(said).not.toContain("Not for critics.");
      for (const r of refs) expect(said).toContain(`## reference-${r}\n\nWhat ${r} shows.`);
      for (const d of spec.mockup_differences!) expect(said).toContain(d);
      expect(Object.keys(manifest.references).sort()).toEqual(["existing-2.png", "existing.png", "mockup.png", ...refs.map((r) => `reference-${r}`)].sort());
    });

    it("refuses a missing picture, and one the bar does not describe", () => {
      const { bar, cadBar, dir } = bars();
      const packet = (out: string) => () => buildSurfacePacket({ surface: "s-parts-studio", capture: join(dir, "capture.png"), out: join(dir, out), bar, cadBar });
      rmSync(join(bar, "existing/design-fins.png"));
      expect(packet("a")).toThrow(/missing input .*design-fins/);
      writeFileSync(join(bar, "existing/design-fins.png"), "");
      writeFileSync(join(cadBar, "mockups/index.md"), "## 02-sketch-mode.png\n\nAnother.\n");
      expect(packet("b")).toThrow(/no entry for 01-part-studio\.png/);
    });

    it("tells critics how to read the mockup, the reference pictures and a stand-in's parts", () => {
      const prompt = readFileSync(PARTS_CRITIC_PROMPT_PATH, "utf8");
      expect(prompt).toMatch(/Not held against the capture/);
      expect(prompt).toMatch(/a capture that copied them would be wrong/);
      for (const key of ["same_screen", "same_app", "no_broken"]) expect(prompt).toContain(`"${key}"`);
      expect(STAND_IN_NOTE).toMatch(/^## Known difference/);
    });
  });

  it("refuses a missing mockup rather than building a packet without it", () => {
    const bar = temp();
    const dir = temp();
    writeFileSync(join(dir, "capture.png"), "cap");
    expect(() => buildSurfacePacket({ surface: "s-welcome", capture: join(dir, "capture.png"), out: join(dir, "p"), bar })).toThrow(/missing input/);
  });

  it("tells critics the mockup's copy, numbers and pixel positions are direction only", () => {
    const prompt = readFileSync(SURFACE_CRITIC_PROMPT_PATH, "utf8");
    expect(prompt).toMatch(/Exact copy, sample numbers, sample project names and pixel positions/);
    expect(prompt).toMatch(/real data wins/);
  });
});
