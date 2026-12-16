/**
 * `s-fab-outline` (mockup 06): the printable kit's forward ring as DXF on
 * the plain sidecar (STEP disabled with its reason), drawn as the 1:1
 * outline with its layers: one OUTLINE path and four HOLES paths.
 */
import { settle, type DriveContext } from "../hooks.ts";
import { answered, chooseFormat, openFabricate, pickInTree, projectReady, setCheck } from "./fabricate.ts";
import { outlineReady, showPreview } from "./fabPreview.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const { page } = ctx;
  await projectReady(ctx);
  await pickInTree(page, ["ring_fwd"]);
  await openFabricate(page);
  await setCheck(page, "fabricate.include-children", false);
  await setCheck(page, "fabricate.merge", false);
  // Let the first dry run name the formats this selection can be written in.
  await answered(page, ["ready", "warning"]);
  await chooseFormat(page, "dxf");
  const state = await answered(page, ["ready", "warning"]);
  if (state.chips.join() !== "ring_fwd") throw new Error(`capture: the chips are ${state.chips.join(", ")}, not ring_fwd`);
  if (state.rows.map((r) => r.file).join() !== "ring_fwd.dxf") throw new Error(`capture: the files are ${state.rows.map((r) => r.file).join(", ")}, not ring_fwd.dxf`);
  const step = await page.evaluate(() => {
    const card = document.querySelector<HTMLElement>('[data-testid="fabricate.format.step"]');
    return { state: card?.dataset["state"] ?? "", reason: card?.title || document.querySelector('[data-testid="fabricate.format.step.reason"]')?.textContent || "" };
  }, null);
  if (step.state !== "disabled") throw new Error(`capture: the STEP card is ${step.state}; this surface runs on the plain build`);
  await showPreview(page, "outline");
  const outline = await outlineReady(page);
  if (outline.paths["OUTLINE"] !== 1 || outline.paths["HOLES"] !== 4) throw new Error(`capture: the outline draws ${JSON.stringify(outline.paths)}, not 1 OUTLINE and 4 HOLES`);
  await settle(page, 400);
  return { state, step, outline };
}
