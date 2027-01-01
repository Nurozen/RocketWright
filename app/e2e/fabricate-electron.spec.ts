/**
 * Component export on the desktop (component-export R7.4, the acceptance
 * list's four app cases), in the real app on the printable kit with the
 * native dialogs answered by a stub:
 * - one part to STL from the Fabricate panel, through main's save dialog, and
 *   the file read back: its bytes are the dry run's, and its triangles span
 *   the dry run's size;
 * - all three fins from the tree's Quick export, into a folder, as three files;
 * - the 3D preview of `body` draws a solid whose bounding box is the dry run's;
 * - the design changes while the save dialog is open (finding A3): nothing
 *   is written, the panel says why over a fresh dry run, and the next export
 *   writes the new design through a fresh dialog;
 * - a 200 mm bed in Advanced warns that `body` is too big and leaves the
 *   button enabled (R6.4: warnings never block).
 *
 * The dry run the files are checked against is the CLI's own, taken before
 * the app starts, so the app is compared with the sidecar rather than with
 * itself. The cases share one launch and run in order; the first clicks every
 * page tab. `RW_E2E_WINDOW=1024x700` runs them all in the smallest window.
 */
import { _electron as electron, expect, test, type ElectronApplication, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { REPO_ROOT } from "./bar/paths.ts";
import { DialogQueues } from "./electron-dialogs.ts";
import { lecturnEnv, type LecturnEnv } from "./lecturn-env.ts";
import { SCRATCH, sidecarBinary } from "./live.ts";
import { killOrphans } from "./orphans.ts";

const DESKTOP = join(REPO_ROOT, "app/apps/desktop");
/** f32 vertices against the dry run's millimetres (`s-fab-*` use the same bound). */
const MM_EPS = 1e-3;

interface DrySolid {
  name: string;
  size_mm: number[];
  min_mm: number[];
  max_mm: number[];
}
interface DryRun {
  solids: DrySolid[];
  files: { path: string; bytes: number; sha256: string; component_ids: string[] }[];
}

/** The CLI's dry run of `args` in `project`: what the app must show and write. */
function dryRun(bin: string, project: string, args: string[]): DryRun {
  const out = execFileSync(bin, ["export", ...args, "--dry-run", "--json"], { cwd: project, encoding: "utf8" });
  return JSON.parse(out) as DryRun;
}

/** A binary STL's triangle count and the bounds of its vertices. */
function readStl(bytes: Buffer): { triangles: number; min: number[]; max: number[] } {
  const triangles = bytes.readUInt32LE(80);
  expect(bytes.length, "a binary STL is 84 bytes plus 50 per triangle").toBe(84 + 50 * triangles);
  const min = [Infinity, Infinity, Infinity];
  const max = [-Infinity, -Infinity, -Infinity];
  for (let t = 0; t < triangles; t++) {
    const at = 84 + 50 * t + 12;
    for (let v = 0; v < 9; v++) {
      const x = bytes.readFloatLE(at + 4 * v);
      const k = v % 3;
      min[k] = Math.min(min[k]!, x);
      max[k] = Math.max(max[k]!, x);
    }
  }
  return { triangles, min, max };
}

function expectBox(what: string, got: { min: number[]; max: number[] }, want: { min_mm: number[]; max_mm: number[] }): void {
  for (let k = 0; k < 3; k++) {
    expect(Math.abs(got.min[k]! - want.min_mm[k]!), `${what}: min along axis ${k}`).toBeLessThanOrEqual(MM_EPS);
    expect(Math.abs(got.max[k]! - want.max_mm[k]!), `${what}: max along axis ${k}`).toBeLessThanOrEqual(MM_EPS);
  }
}

/** Picks one part in the tree, as a click on its row does. */
async function pick(page: Page, id: string): Promise<void> {
  const row = page.locator(`[role="treeitem"][data-part="${id}"]`);
  await row.click();
  await expect(row).toHaveAttribute("aria-selected", "true");
}

/** Opens the Fabricate tab under Design, with the Export parts panel over the chat. */
async function openFabricate(page: Page): Promise<void> {
  await page.getByTestId("workspace.local-tab").filter({ hasText: "Fabricate" }).click();
  await expect(page.getByTestId("fabricate-page")).toBeVisible();
  await expect(page.getByTestId("fabricate.panel")).toBeVisible();
}

/** Sets a panel checkbox when it is not already as wanted. */
async function setCheck(page: Page, testId: string, on: boolean): Promise<void> {
  const box = page.getByTestId(testId);
  if ((await box.isChecked()) !== on) await box.click();
  await expect(box).toBeChecked({ checked: on });
}

/** Body alone, as STL, the dry run answered. */
async function bodyAsStl(page: Page): Promise<void> {
  await pick(page, "body");
  await openFabricate(page);
  await expect(page.getByTestId("fabricate.chip")).toHaveAttribute("data-id", "body");
  await setCheck(page, "fabricate.include-children", false);
  await setCheck(page, "fabricate.merge", false);
  await page.getByTestId("fabricate.format.stl").click();
  await expect(page.getByTestId("fabricate.format")).toHaveAttribute("data-value", "stl");
}

test.describe.serial("component export on the desktop", () => {
  let app: ElectronApplication | undefined;
  let page: Page;
  let lecturn: LecturnEnv | undefined;
  let base = "";
  let outside = "";
  let bin = "";
  let project = "";
  const dialogs = new DialogQueues();

  test.beforeAll(async () => {
    test.setTimeout(300_000);
    bin = sidecarBinary();
    base = mkdtempSync(join(SCRATCH, "rw-e2e-fabricate-"));
    outside = join(base, "outside");
    const documents = join(base, "docs");
    mkdirSync(outside);
    mkdirSync(documents);
    project = join(base, "printable-kit");
    cpSync(join(REPO_ROOT, "fixtures/printable-kit"), project, { recursive: true });

    const env: Record<string, string> = {};
    for (const [k, v] of Object.entries(process.env)) if (v !== undefined) env[k] = v;
    delete env["ELECTRON_RUN_AS_NODE"];
    delete env["RW_TEST_HOOKS"];
    Object.assign(env, { RW_SIDECAR_BIN: bin, RW_OFFLINE: "1", RW_DOCUMENTS_DIR: documents });
    lecturn = lecturnEnv(env, "rw-e2e-fabricate-lecturn-", { fresh: true });
    Object.assign(env, lecturn.env);

    const executablePath = createRequire(join(DESKTOP, "package.json"))("electron") as string;
    // RW_E2E_WINDOW=1024x700 runs the cases in the smallest window the app allows on a 1024 x 768 display (the CI runner's).
    const window = /^(\d+)x(\d+)$/.exec(process.env["RW_E2E_WINDOW"] ?? "");
    const size = window === null ? [] : ["--width", window[1]!, "--height", window[2]!];
    app = await electron.launch({ executablePath, args: [join(DESKTOP, "src/main.ts"), "--project", project, ...size, "-ApplePersistenceIgnoreState", "YES"], env, timeout: 120_000 });
    page = await app.firstWindow({ timeout: 120_000 });
    await dialogs.install(app);
    await expect(page.locator('[role="treeitem"][data-part="body"]')).toBeVisible({ timeout: 120_000 });
    if (window !== null) expect(await page.evaluate(() => [innerWidth, innerHeight])).toEqual([Number(window[1]), Number(window[2])]);
  });

  test.afterAll(async () => {
    await app?.close();
    killOrphans([base, lecturn?.dir ?? ""]);
    lecturn?.cleanup();
    if (base !== "") rmSync(base, { recursive: true, force: true });
  });

  test("every page tab takes a click in this window, with the chat pane and with the Export parts panel", async () => {
    const tabs = page.getByTestId("workspace.local-tab");
    for (const label of ["Components", "Parts", "Configurations", "Fabricate", "Components", "Fabricate", "Assembly"]) {
      const tab = tabs.filter({ hasText: label });
      await tab.click({ timeout: 10_000 });
      await expect(tab).toHaveAttribute("aria-selected", "true");
      if (label === "Fabricate") await expect(page.getByTestId("fabricate.panel")).toBeVisible();
    }
  });

  test("one part to STL from the Fabricate panel, read back from disk", async () => {
    test.setTimeout(240_000);
    const dry = dryRun(bin, project, ["stl", "nose.stl", "--component", "nose"]);
    const [file] = dry.files;
    const [solid] = dry.solids;
    expect(dry.files).toHaveLength(1);

    await pick(page, "nose");
    await openFabricate(page);
    await expect(page.getByTestId("fabricate.chip")).toHaveAttribute("data-id", "nose");
    await page.getByTestId("fabricate.format.stl").click();
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    const row = page.getByTestId("fabricate.files.row");
    await expect(row).toHaveCount(1);
    await expect(row).toHaveAttribute("data-file", file!.path);
    const exportButton = page.getByTestId("fabricate.export");
    await expect(exportButton).toHaveAttribute("data-state", "export");
    await expect(exportButton).toHaveText("Export…");

    const saved = join(outside, "nose-from-panel.stl");
    await dialogs.enqueue("showSaveDialog", { canceled: false, filePath: saved });
    await exportButton.click();
    await expect(page.locator('[data-testid="fabricate.result"][data-state="written"]')).toBeVisible({ timeout: 120_000 });
    await expect(page.getByTestId("fabricate.files")).toHaveAttribute("data-state", "written");
    await expect(row).toHaveAttribute("data-status", "written");
    // The folder line: as much of the path as fits, shortened from the front only, never clipped; the whole path is its tooltip.
    const folderLine = page.getByTestId("fabricate.result.folder");
    const whole = (await folderLine.getAttribute("title")) ?? "";
    expect(whole.endsWith("/outside")).toBe(true);
    const label = await folderLine.getByTestId("folder-path").evaluate((el) => ({ text: el.textContent ?? "", clipped: el.scrollWidth > el.clientWidth + 1 }));
    expect(label.clipped, `"${label.text}" shows whole`).toBe(false);
    const shown = label.text.replace(/^… \/ /, "").split(" / ");
    const names = whole.split("/").filter((n) => n !== "");
    expect(names.slice(-shown.length), "the label's names are the path's last ones").toEqual(shown);
    if (!label.text.startsWith("… / ")) expect(shown).toEqual(names);
    const [save] = await dialogs.waitForCalls("showSaveDialog", 1, 10_000);
    expect(JSON.stringify(save!.options)).toContain('"stl"');

    // The file on disk is the one the dry run described, byte for byte, and its triangles span the solid's size.
    const bytes = readFileSync(saved);
    expect(bytes.length).toBe(file!.bytes);
    expect(Number(await row.getAttribute("data-bytes"))).toBe(file!.bytes);
    expect(createHash("sha256").update(bytes).digest("hex")).toBe(file!.sha256);
    const stl = readStl(bytes);
    expect(stl.triangles).toBeGreaterThan(0);
    expectBox("nose.stl", stl, solid!);
    expect(readdirSync(outside)).toEqual(["nose-from-panel.stl"]);

    await page.getByTestId("fabricate.done").click();
    await expect(page.getByTestId("fabricate.panel")).toHaveCount(0);
  });

  test("all three fins from Quick export land as three files", async () => {
    test.setTimeout(240_000);
    const dry = dryRun(bin, project, ["stl", "fins-out/", "--component", "fins", "--instances", "all"]);
    const names = dry.files.map((f) => f.path.split("/").at(-1)!).sort();
    expect(names).toEqual(["fins-1.stl", "fins-2.stl", "fins-3.stl"]);

    await page.locator('[role="treeitem"][data-part="fins"]').click({ button: "right" });
    await expect(page.getByTestId("tree.context-menu.list")).toBeVisible();
    await page.getByTestId("tree.context-menu.quick-export").click();
    const flyout = page.getByTestId("quick-export");
    await expect(flyout).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    await page.getByTestId("quick-export.instances.all").click();
    await expect(page.getByTestId("quick-export.instances")).toHaveAttribute("data-value", "all");
    await expect(flyout).toHaveAttribute("data-files", "3", { timeout: 60_000 });
    await expect(flyout).toHaveAttribute("data-state", "ready");
    expect(await page.getByTestId("quick-export.file").evaluateAll((els) => els.map((e) => e.getAttribute("data-file")))).toEqual(names);
    const choose = page.getByTestId("quick-export.choose-folder");
    await expect(choose).toBeEnabled();

    const folder = join(outside, "fins");
    mkdirSync(folder);
    await dialogs.enqueue("showOpenDialog", { canceled: false, filePaths: [folder] });
    await choose.click();
    const notice = page.getByTestId("project-actions.notice");
    await expect(notice).toContainText("3 files", { timeout: 120_000 });
    await expect(notice).toContainText(folder);
    const [picked] = await dialogs.waitForCalls("showOpenDialog", 1, 10_000);
    expect(JSON.stringify(picked!.options)).toContain("openDirectory");
    expect(readdirSync(folder).sort()).toEqual(names);
    // The notice floats under the tab row, not on it: Fabricate takes a click while it shows.
    await page.getByTestId("workspace.local-tab").filter({ hasText: "Fabricate" }).click({ trial: true, timeout: 5_000 });
    await notice.getByRole("button", { name: "Dismiss" }).click();
    await expect(notice).toHaveCount(0);
    const bySha = new Map(dry.files.map((f) => [f.path.split("/").at(-1)!, f]));
    for (const name of names) {
      const bytes = readFileSync(join(folder, name));
      expect(statSync(join(folder, name)).size, name).toBe(bySha.get(name)!.bytes);
      expect(createHash("sha256").update(bytes).digest("hex"), name).toBe(bySha.get(name)!.sha256);
    }
  });

  test("a design change while the save dialog is open writes nothing, says so, and the next export writes the new design", async () => {
    test.setTimeout(240_000);
    const before = dryRun(bin, project, ["stl", "nose.stl", "--component", "nose"]);
    await pick(page, "nose");
    await openFabricate(page);
    await expect(page.getByTestId("fabricate.chip")).toHaveAttribute("data-id", "nose");
    await page.getByTestId("fabricate.format.stl").click();
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    const row = page.getByTestId("fabricate.files.row");
    await expect(row).toHaveAttribute("data-bytes", String(before.files[0]!.bytes));
    const exportButton = page.getByTestId("fabricate.export");
    await expect(exportButton).toBeEnabled();

    // The person is still choosing where to save when the design changes under them: a tool call through the sidecar that owns the project.
    await dialogs.sync();
    const asked = dialogs.calls("showSaveDialog").length;
    const saved = join(outside, "nose-changed.stl");
    await dialogs.enqueueHeld("showSaveDialog", "design-changes", { canceled: false, filePath: saved });
    await exportButton.click();
    await dialogs.waitForCalls("showSaveDialog", asked + 1, 30_000);
    execFileSync(bin, ["-C", project, "call", "--label", "Shorter nose", "model_patch", JSON.stringify({ ops: [{ op: "replace", path: "/c/nose/length", value: "170 mm" }] })], { encoding: "utf8" });
    await dialogs.release("design-changes");

    // Nothing written, and the panel says so in words over a dry run of the design as it is now.
    const conflict = page.getByTestId("fabricate.conflict");
    await expect(conflict).toBeVisible({ timeout: 120_000 });
    await expect(conflict).toContainText("design changed");
    await expect(conflict).toContainText("nothing was written");
    expect(existsSync(saved)).toBe(false);
    await expect(page.locator('[data-testid="fabricate.result"]')).toHaveCount(0);
    const after = dryRun(bin, project, ["stl", "nose.stl", "--component", "nose"]);
    expect(after.files[0]!.sha256).not.toBe(before.files[0]!.sha256);
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    await expect(row).toHaveAttribute("data-bytes", String(after.files[0]!.bytes));
    // Never written by itself: no second dialog until the person presses Export again.
    await dialogs.sync();
    expect(dialogs.calls("showSaveDialog")).toHaveLength(asked + 1);

    // Export again: a fresh dialog, and the file is the new design's.
    await dialogs.enqueue("showSaveDialog", { canceled: false, filePath: saved });
    await expect(exportButton).toBeEnabled();
    await exportButton.click();
    await expect(page.locator('[data-testid="fabricate.result"][data-state="written"]')).toBeVisible({ timeout: 120_000 });
    await dialogs.waitForCalls("showSaveDialog", asked + 2, 10_000);
    const bytes = readFileSync(saved);
    expect(createHash("sha256").update(bytes).digest("hex")).toBe(after.files[0]!.sha256);
    await page.getByTestId("fabricate.done").click();
    await expect(page.getByTestId("fabricate.panel")).toHaveCount(0);
  });

  test("the 3D preview of body spans the dry run's size", async () => {
    test.setTimeout(240_000);
    const dry = dryRun(bin, project, ["stl", "body.stl", "--component", "body"]);
    const solid = dry.solids.find((s) => s.name === "body");
    expect(solid).toBeDefined();

    await bodyAsStl(page);
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    await page.getByTestId("fabricate.view.preview").click();
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-view", "preview");
    const preview = page.getByTestId("fabricate.preview");
    await expect(preview).toHaveAttribute("data-state", "ready", { timeout: 120_000 });
    await expect(preview).toHaveAttribute("data-placement", "print");
    await expect(preview).toHaveAttribute("data-solids", "1");
    // Units stay millimetres here, and the control says why rather than reading as dimmed.
    const units = page.getByTestId("toolbar.units");
    await expect(units).toHaveAccessibleName("Units locked to mm: exported parts are measured in millimetres");
    await expect(units).toHaveAttribute("title", "Units locked to mm: exported parts are measured in millimetres");

    // The probe reads the drawn geometry's own bounds and the bounds of the dry run the page holds.
    const read = await page.evaluate(() => {
      const probe = (window as { __rwFabPreview?: { bounds(): Record<string, { min: number[]; max: number[] }>; dryBounds(): Record<string, { min: number[]; max: number[] }> } }).__rwFabPreview;
      return probe === undefined ? null : { drawn: probe.bounds(), dry: probe.dryBounds() };
    });
    expect(read, "the preview publishes its bounding-box probe").not.toBeNull();
    const drawn = read!.drawn["body"];
    expect(drawn, "the preview drew body").toBeDefined();
    expectBox("the drawn body", drawn!, solid!);
    expectBox("the page's dry run of body", read!.dry["body"]!, solid!);
    for (let k = 0; k < 3; k++) expect(Math.abs(drawn!.max[k]! - drawn!.min[k]! - solid!.size_mm[k]!), `size along axis ${k}`).toBeLessThanOrEqual(2 * MM_EPS);
  });

  test("a 200 mm bed warns that body is too big and leaves Export anyway… enabled", async () => {
    test.setTimeout(240_000);
    const dry = dryRun(bin, project, ["stl", "body.stl", "--component", "body"]);
    expect(Math.max(...dry.solids[0]!.size_mm)).toBeGreaterThan(200);

    await page.getByTestId("fabricate.view.files").click();
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    await expect(page.getByTestId("fabricate.warning")).toHaveCount(0);
    await page.getByTestId("fabricate.advanced").click();
    for (const axis of ["x", "y", "z"]) {
      const field = page.getByTestId(`fabricate.bed.${axis}`);
      await field.fill("200");
      await field.press("Enter");
      await expect(field).toHaveValue("200");
    }
    await expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "warning", { timeout: 60_000 });
    await expect(page.locator('[data-testid="fabricate.warning"][data-code="RW-W301"]')).toBeVisible();
    const exportButton = page.getByTestId("fabricate.export");
    await expect(exportButton).toHaveAttribute("data-state", "export-anyway");
    await expect(exportButton).toHaveText("Export anyway…");
    await expect(exportButton).toBeEnabled();
  });
});
