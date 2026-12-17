/**
 * `s-fab-warning` (mockup 08): the kit's two centring rings merged into one
 * STL. They do not touch, so the dry run warns (loose parts) and the 3D
 * preview shows the two rings apart in print orientation, the forward ring
 * above the aft one, with the file row marked Loose and the warning banner
 * under it. Export anyway… stays enabled.
 */
import { settle, type DriveContext } from "../hooks.ts";
import { answered, chooseFormat, openFabricate, pickInTree, projectReady, setCheck } from "./fabricate.ts";
import { previewReady, showPreview } from "./fabPreview.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const { page } = ctx;
  await projectReady(ctx);
  await pickInTree(page, ["ring_fwd", "ring_aft"]);
  await openFabricate(page);
  await setCheck(page, "fabricate.include-children", false);
  await setCheck(page, "fabricate.merge", true);
  await chooseFormat(page, "stl");
  const state = await answered(page, ["warning"]);
  if (state.chips.join() !== "ring_fwd,ring_aft") throw new Error(`capture: the chips are ${state.chips.join(", ")}, not ring_fwd and ring_aft`);
  if (state.rows.length !== 1 || state.rows[0]!.status !== "loose") throw new Error(`capture: the rows are ${state.rows.map((r) => `${r.file} ${r.status}`).join(", ")}, not one Loose file`);
  if (state.primary?.state !== "export-anyway" || state.primary.disabled) throw new Error(`capture: the primary button is ${JSON.stringify(state.primary)}, not Export anyway…`);
  await showPreview(page, "preview");
  const preview = await previewReady(page, "print");
  const warnings = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('[data-testid="fabricate.warning"]')].map((w) => ({ code: w.dataset["code"] ?? "", text: w.textContent?.trim() ?? "" })), null);
  if (warnings.length === 0) throw new Error("capture: no warning banner under the rows");
  await settle(page, 500);
  return { state, preview, warnings };
}
