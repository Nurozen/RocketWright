/**
 * Custom parts in Fabricate, on the desktop with the e2e build, which cannot
 * write STEP for the rocket's own components: a custom part that no component
 * places is listed and offered as STEP by its CAD worker, a component beside
 * it is not, and the Parts page's Export… opens Fabricate on the open part,
 * which is then written through main's save dialog.
 */
import { _electron as electron, expect, test, type ElectronApplication, type Page } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { makeProject } from "../../scripts/fixtures/night-launch-parts.ts";
import { REPO_ROOT } from "./bar/paths.ts";
import { DialogQueues } from "./electron-dialogs.ts";
import { lecturnEnv, type LecturnEnv } from "./lecturn-env.ts";
import { SCRATCH, sidecarBinary } from "./live.ts";
import { killOrphans } from "./orphans.ts";
import { workerHere } from "./parts-helpers.ts";

const DESKTOP = join(REPO_ROOT, "app/apps/desktop");

test.describe.serial("custom parts in Fabricate on the desktop", () => {
  let app: ElectronApplication | undefined;
  let page: Page;
  let lecturn: LecturnEnv | undefined;
  let base = "";
  let project = "";
  let env: Record<string, string> = {};
  const dialogs = new DialogQueues();

  const format = (f: string) => page.getByTestId(`fabricate.format.${f}`);
  const ready = () => expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", { timeout: 90_000 });

  test.beforeAll(async () => {
    test.setTimeout(300_000);
    base = mkdtempSync(join(SCRATCH, "rw-e2e-fabparts-"));
    project = join(base, "Night launch");
    makeProject(project);
    mkdirSync(join(base, "docs"));
    for (const [k, v] of Object.entries(process.env)) if (v !== undefined) env[k] = v;
    delete env["ELECTRON_RUN_AS_NODE"];
    delete env["RW_TEST_HOOKS"];
    Object.assign(env, { RW_SIDECAR_BIN: sidecarBinary(), RW_CAD_WORKER: workerHere(), RW_OFFLINE: "1", RW_DOCUMENTS_DIR: join(base, "docs"), RW_USER_DATA_DIR: join(base, "user") });
    lecturn = lecturnEnv(env, "rw-e2e-fabparts-lecturn-", { fresh: true });
    env = { ...env, ...lecturn.env };
    const executablePath = createRequire(join(DESKTOP, "package.json"))("electron") as string;
    app = await electron.launch({ executablePath, args: [join(DESKTOP, "src/main.ts"), "--project", project, "-ApplePersistenceIgnoreState", "YES"], env, timeout: 120_000 });
    page = await app.firstWindow({ timeout: 120_000 });
    await dialogs.install(app);
    await expect(page.locator('[role="treeitem"][data-part="nose"]')).toBeVisible({ timeout: 120_000 });
  });

  test.afterAll(async () => {
    await app?.close();
    killOrphans([base, lecturn?.dir ?? ""]);
    lecturn?.cleanup();
    if (base !== "") rmSync(base, { recursive: true, force: true });
  });

  test("a part nothing places is listed, and is offered as STEP where a component is not", async () => {
    test.setTimeout(240_000);
    await page.locator('[role="treeitem"][data-part="nose"]').click();
    await page.getByTestId("workspace.local-tab").filter({ hasText: "Fabricate" }).click();
    await ready();
    await expect(format("step")).toHaveAttribute("data-state", "disabled");
    await expect(format("step")).toHaveAttribute("title", "This build cannot write STEP");

    await page.getByTestId("fabricate.components.add").click();
    await page.getByTestId("fabricate.components.add.part").filter({ hasText: "Electronics sled" }).click();
    await expect(page.getByTestId("fabricate.chip.part")).toHaveAttribute("data-id", "sled");
    await expect(page.getByTestId("fabricate.chip")).toHaveCount(0);
    await ready();
    for (const f of ["stl", "3mf", "step"]) await expect(format(f)).toHaveAttribute("data-state", "enabled");
    for (const f of ["dxf", "svg"]) {
      await expect(format(f)).toHaveAttribute("data-state", "disabled");
      // The session says why: the sled has walls and rounds, so it is no flat plate.
      await expect(format(f)).toHaveAttribute("title", /^DXF and SVG need a flat part: /);
    }
    const row = page.getByTestId("fabricate.files.row");
    await expect(row).toHaveCount(1);
    await expect(row).toHaveAttribute("data-file", "sled.stl");
    await expect(row).toContainText("Electronics sled");
    // The picture of the solid is the session's own preview of the part.
    await expect(page.getByTestId("fabricate.files")).not.toHaveAttribute("data-preview-triangles", "0");
    await expect(page.getByTestId("fabricate.files")).toHaveAttribute("data-preview-triangles", /^\d+$/, { timeout: 30_000 });

    // On a bed: the session lays it down and says whether it fits the size given, which the panel has no more for a STEP file.
    await page.getByTestId("fabricate.placement").selectOption("print");
    await expect(page.getByTestId("fabricate.bed-fit")).toHaveAttribute("data-fits", "true", { timeout: 30_000 });
    await page.getByTestId("fabricate.bed.x").fill("1");
    await page.getByTestId("fabricate.bed.x").press("Enter");
    await expect(page.getByTestId("fabricate.bed-fit")).toHaveAttribute("data-fits", "false", { timeout: 30_000 });
    await expect(page.getByTestId("fabricate.warning.lead")).toHaveText("Electronics sled is larger than the print bed.");
    await format("step").click();
    await ready();
    await expect(page.getByTestId("fabricate.bed.x")).toHaveCount(0);
    await expect(row).toHaveAttribute("data-file", "sled.step");
    await format("stl").click();
    await page.getByTestId("fabricate.placement").selectOption("design");
    await ready();
  });

  test("the Parts page exports the open part to STEP", async () => {
    test.setTimeout(240_000);
    await page.getByTestId("fabricate.cancel").click();
    await page.getByRole("button", { name: "Settings" }).first().click();
    await page.getByText("Show the Parts tab").click();
    await page.keyboard.press("Escape");
    await page.getByRole("tab", { name: "Parts", exact: true }).click();
    await page.locator('[data-testid="parts.tab"][data-part="carrier"]').click();
    await page.getByTestId("parts.menu").click();
    await page.getByTestId("parts.menu.export").click();
    await expect(page.getByTestId("fabricate.chip.part")).toHaveAttribute("data-id", "carrier");
    await ready();
    await format("step").click();
    await expect(page.getByTestId("fabricate.files.row")).toHaveAttribute("data-file", "carrier.step", { timeout: 90_000 });
    await ready();
    const dry = spawnSync(env["RW_SIDECAR_BIN"]!, ["-C", project, "export", "step", "--part", "carrier", "--dry-run", "--json"], { env, encoding: "utf8" });
    const bytes = (JSON.parse(dry.stdout) as { bytes: number }).bytes;
    await expect(page.getByTestId("fabricate.files.row")).toHaveAttribute("data-bytes", String(bytes));

    const saved = join(base, "carrier.step");
    await dialogs.enqueue("showSaveDialog", { canceled: false, filePath: saved });
    await page.getByTestId("fabricate.export").click();
    await expect(page.locator('[data-testid="fabricate.result"][data-state="written"]')).toBeVisible({ timeout: 120_000 });
    await expect(page.getByTestId("fabricate.result.settings")).toContainText("Exact surfaces");
    const file = readFileSync(saved, "utf8");
    expect(file.length).toBe(bytes);
    expect(file.startsWith("ISO-10303-21;")).toBe(true);
    // Done goes back to the part.
    await page.getByTestId("fabricate.done").click();
    await expect(page.getByTestId("parts")).toHaveAttribute("data-open", "carrier");
  });
});
