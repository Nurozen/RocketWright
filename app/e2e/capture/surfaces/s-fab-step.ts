/**
 * `s-fab-step` (mockup 05): the printable kit's nose cone as STEP in design
 * position, its origin (the nose tip) marked and captioned. The drive first
 * draws the nose in print placement, then changes Placement to Design
 * position and times that change to the redrawn preview: the measured
 * change-to-preview time for one kit part (R7.4).
 */
import { settle, type DriveContext } from "../hooks.ts";
import { answered, chooseFormat, openFabricate, pickInTree, projectReady, setCheck } from "./fabricate.ts";
import { choosePlacement, previewReady, showPreview } from "./fabPreview.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const { page } = ctx;
  await projectReady(ctx);
  await pickInTree(page, ["nose"]);
  await openFabricate(page);
  await setCheck(page, "fabricate.include-children", false);
  await setCheck(page, "fabricate.merge", false);
  await chooseFormat(page, "step");
  await choosePlacement(page, "print");
  await answered(page, ["ready", "warning"]);
  await showPreview(page, "preview");
  const first = await previewReady(page, "print");
  // The change being timed: Placement to Design position.
  await choosePlacement(page, "design");
  const state = await answered(page, ["ready", "warning"]);
  const preview = await previewReady(page, "design");
  if (state.chips.join() !== "nose") throw new Error(`capture: the chips are ${state.chips.join(", ")}, not nose`);
  if (state.format !== "step") throw new Error(`capture: the chosen format is ${state.format}, not step`);
  if (state.rows.map((r) => r.file).join() !== "nose.step") throw new Error(`capture: the files are ${state.rows.map((r) => r.file).join(", ")}, not nose.step`);
  if (!preview.caption.includes("origin at the nose tip")) throw new Error(`capture: the caption does not give the origin (${preview.caption})`);
  const origin = await page.evaluate(() => document.querySelector('[data-testid="fabricate.preview.origin"]') !== null, null);
  if (!origin) throw new Error("capture: the origin marker is not labelled");
  await settle(page, 500);
  return { state, first, preview, changeToPreviewMs: preview.changeMs };
}
