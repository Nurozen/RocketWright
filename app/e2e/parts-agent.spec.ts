/**
 * A person and an agent on one part in the browser, over a real session: the
 * seed of the `s-parts-agent` surface is played while the page is open, the
 * agent's steps through a sidecar of its own as its tools are. Everything the
 * page says of who did what is the session's word: whose each feature is, what
 * was expected and measured of a step, that the agent is at work, and the
 * copies from before its turns (K28). A dialog that the agent outdates is kept
 * (K29; the sketch's is in `parts-checklist.spec.ts`).
 */
import { expect, test, type Page } from "@playwright/test";
import { SidecarClient } from "../apps/server/src/sidecar/SidecarClient.ts";
import { stepArguments, stepMeta } from "./bar/seed-steps.ts";
import { loadSurfaces, type SeedStep } from "./bar/surfaces.ts";
import { readAgentWork } from "./capture/surfaces/parts.ts";
import { AGENT_FEATURES, CHANGED, LAST_STEPS } from "./capture/surfaces/s-parts-agent.ts";
import { openPart, real, seededProject, shaped, type NightLaunch } from "./parts-helpers.ts";

const SLOW = { timeout: 90_000 };
let night: NightLaunch;
let other: SidecarClient;
test.beforeAll(async () => {
  night = await seededProject("s-parts-agent");
  other = new SidecarClient();
  await other.start({ projectDir: night.aux.dir, stderr: "ignore" });
});
test.afterAll(async () => {
  await other?.stop();
  await night?.stop();
});

/** One step by somebody other than the page, once the page has it. Returns what the session answered. */
async function play(page: Page, step: SeedStep, meta: Record<string, unknown> = {}): Promise<Record<string, unknown>> {
  const r = await other.callTool(step.tool, stepArguments(step, !real), { ...stepMeta(step), ...meta });
  expect(r.structuredContent, JSON.stringify(r.content)).toMatchObject({ step: expect.stringMatching(/^step:/) });
  await expect(page.getByTestId("history.step").last()).toContainText(step.label, SLOW);
  return r.structuredContent as Record<string, unknown>;
}

/** What the view's notice of the agent has said from now on. */
async function noticed(page: Page): Promise<() => Promise<string[]>> {
  await page.evaluate(() => {
    const said: string[] = ((window as unknown as { __said: string[] }).__said = []);
    const notice = document.querySelector('[data-testid="parts.view.agent"]')!;
    new MutationObserver(() => said.push(notice.textContent ?? "")).observe(notice, { childList: true, subtree: true, characterData: true });
  });
  return () => page.evaluate(() => (window as unknown as { __said: string[] }).__said);
}

test("the agent's features and steps are marked as its own, and a draft it outdates is kept", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  const said = await noticed(page);
  for (const step of loadSurfaces()["s-parts-agent"].seed!.steps!) {
    await play(page, step);
    await shaped(page, "carrier");
  }
  expect(await said()).toContain("Agent is working on this part");
  await expect(page.getByTestId("parts.view.agent")).toHaveText("");

  await expect.poll(async () => (await page.evaluate(readAgentWork)).marked).toEqual(AGENT_FEATURES);
  const work = await page.evaluate(readAgentWork);
  expect(work.history.slice(-3)).toEqual(LAST_STEPS);
  expect(work.legend).toBe("Made by agent");
  // More steps than have room: the newest is in sight.
  await expect(page.getByTestId("history.step").last()).toBeInViewport({ ratio: 0.9 });
  // Nor is a part's name cut in the row of tabs.
  const cut = () => page.getByTestId("parts.tabs").evaluate((row) => [...row.children].some((t) => (t as HTMLElement).dataset["cut"] !== "true" && (t.getBoundingClientRect().left < row.getBoundingClientRect().left - 2 || t.getBoundingClientRect().right > row.getBoundingClientRect().right + 2)));
  const wide = page.viewportSize()!;
  await page.setViewportSize({ width: 1280, height: 800 });
  await expect(page.getByRole("button", { name: "Parts after" })).toBeVisible();
  await expect.poll(cut).toBe(false);
  await page.getByRole("button", { name: "Parts after" }).click();
  await expect.poll(cut).toBe(false);
  // The person's step is in sight with the two of the agent's that came after it.
  for (const title of ["Move the wire hole", "Cut the first flat", "Cut four flats"]) await expect(page.getByTestId("history.step").filter({ hasText: title })).toBeVisible();
  await page.setViewportSize(wide);
  expect(work.cards[0]).toMatchObject({ title: "Cut four flats", rows: { expected: real ? "1 body · about 42,400 mm³" : "1 body", measured: expect.stringMatching(/^1 body · [\d.,]+ mm³$/), problems: "None" } });

  // The agent went on from the person's change, which is marked.
  await expect.poll(() => page.evaluate(readAgentWork), SLOW).toMatchObject({ picked: `You changed ${CHANGED} from 15 to 23 mm. The agent picked up your change.`, yours: real ? `${CHANGED} 15 to 23 mm · changed by you` : "" });
  // On the model it is ringed, not painted over; in the list its row says whose it is.
  await expect(page.getByTestId("parts.yours.ring")).toHaveCount(real ? 1 : 0);
  await expect(page.getByRole("option", { name: new RegExp(`^${CHANGED} .* changed by you$`) }).locator('[data-icon="hand"]')).toBeVisible();
  // The card is whole where there is no conversation to have it, with the section of what was cut.
  await expect(page.getByTestId("parts.agent-step").first().getByTestId("parts.agent-section.drawing")).toHaveCount(real ? 1 : 0);

  // Something typed in a dialog, and the agent writes under it.
  const dialog = page.getByTestId("parts.dialog");
  await page.locator('[data-testid="parts.feature"]').filter({ has: page.getByText("Flats", { exact: true }) }).dblclick();
  await expect(dialog).toHaveAttribute("data-state", /ready|failed/, SLOW);
  const count = dialog.locator('[data-field="count"] input');
  await count.fill("6");
  await expect.poll(async () => (await other.callTool("part_edit", { part: "carrier", ops: [{ op: "rename_feature", feature: "Flats", name: "Four flats" }], dry_run: true }, stepMeta({ author: "agent", label: "" }))).structuredContent).toMatchObject({ draft_open: true });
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

test("a copy from before the agent's turn goes back in one step, and asks before it deletes a part", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  const tabs = page.getByTestId("parts.tab");
  const before = await tabs.count();
  await expect(page.getByTestId("history.snapshots")).toHaveCount(0);
  const turn = { "lecturn/context": { projectId: "p", threadId: "seeded", workspaceRoot: night.aux.dir, turnId: "turn-1" } };
  await play(page, { author: "agent", label: "New part Clip", tool: "part_edit", arguments: { part: "clip", ops: [{ op: "create_part", name: "Clip" }] } }, turn);
  await expect(tabs).toHaveCount(before + 1, SLOW);

  const question = page.getByTestId("snapshot-restore");
  await page.getByTestId("history.snapshots").click();
  await page.getByTestId("history.snapshot.restore").first().click();
  await expect(question).toContainText("Delete Clip?", SLOW);
  await page.getByTestId("snapshot-restore.confirm").click();
  await expect(tabs).toHaveCount(before, SLOW);
  // A step like any other, so Undo brings the part back.
  await page.getByTestId("header.undo").click();
  await expect(tabs).toHaveCount(before + 1, SLOW);
});
