/**
 * A person and an agent on one part in the browser, over a real session: the
 * seed of the `s-parts-agent` surface is played while the page is open, the
 * agent's steps through a sidecar of its own as its tools are. K28 is asserted
 * whole, with what was expected of a step, in `coedit.page.test.tsx`; here is
 * what the page finds out by itself, and a draft that the agent outdates.
 */
import { expect, test, type Page } from "@playwright/test";
import { SidecarClient } from "../apps/server/src/sidecar/SidecarClient.ts";
import { stepArguments, stepMeta } from "./bar/seed-steps.ts";
import { loadSurfaces, type SeedStep } from "./bar/surfaces.ts";
import { readAgentWork } from "./capture/surfaces/parts.ts";
import { AGENT_FEATURES, LAST_STEPS } from "./capture/surfaces/s-parts-agent.ts";
import { openPart, real, seededProject, shaped, type NightLaunch } from "./parts-helpers.ts";

const SLOW = { timeout: 90_000 };
let night: NightLaunch;
let other: SidecarClient;
test.beforeAll(async () => {
  night = await seededProject("s-parts-agent");
  other = new SidecarClient();
  await other.start({ projectDir: night.aux.dir, bin: process.env["RW_SIDECAR_BIN"]!, stderr: "ignore" });
});
test.afterAll(async () => {
  await other?.stop();
  await night?.stop();
});

/** One step by somebody other than the page, once the page has it. */
async function play(page: Page, step: SeedStep): Promise<void> {
  const r = await other.callTool(step.tool, stepArguments(step, !real), stepMeta(step));
  expect(r.structuredContent, JSON.stringify(r.content)).toMatchObject({ step: expect.stringMatching(/^step:/) });
  await expect(page.getByTestId("history.step").last()).toContainText(step.label, SLOW);
  await shaped(page, "carrier");
}

test("the agent's features and steps are marked as its own, and a draft it outdates is kept", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  for (const step of loadSurfaces()["s-parts-agent"].seed!.steps!) await play(page, step);

  await expect.poll(async () => (await page.evaluate(readAgentWork)).marked).toEqual(AGENT_FEATURES);
  const work = await page.evaluate(readAgentWork);
  expect(work.history.slice(-3)).toEqual(LAST_STEPS);
  expect(work.legend).toBe("Made by agent");
  // More steps than have room: the newest is in sight.
  await expect(page.getByTestId("history.step").last()).toBeInViewport({ ratio: 0.9 });
  expect(work.cards[0]).toMatchObject({ title: "Cut four flats", rows: { measured: expect.stringMatching(/^\d+ bod(y|ies) · [\d.,]+ mm³$/) } });

  // Something typed in a dialog, and the agent writes under it.
  const dialog = page.getByTestId("parts.dialog");
  await page.locator('[data-testid="parts.feature"]').filter({ has: page.getByText("Flats", { exact: true }) }).dblclick();
  await expect(dialog).toHaveAttribute("data-state", /ready|failed/, SLOW);
  const count = dialog.locator('[data-field="count"] input');
  await count.fill("6");
  await play(page, { author: "agent", label: "Rename the first flat", tool: "part_edit", arguments: { part: "carrier", ops: [{ op: "rename_feature", feature: "First flat", name: "Upper flat" }] } });
  await expect(dialog).toHaveAttribute("data-state", "stale");
  await expect(page.getByTestId("parts.dialog.stale")).toContainText("The agent changed this part while this was open");
  await expect(count).toHaveValue("6");

  await page.getByTestId("parts.dialog.reapply").click();
  await expect(dialog).toHaveAttribute("data-state", /ready|failed/, SLOW);
  await expect(count).toHaveValue("6");
  // Undo takes back the agent's step, and the draft is kept once more.
  await page.getByTestId("header.undo").click();
  await expect(dialog).toHaveAttribute("data-state", "stale", SLOW);
  await page.getByTestId("parts.dialog.discard").click();
  await expect(dialog).toHaveCount(0);
});
