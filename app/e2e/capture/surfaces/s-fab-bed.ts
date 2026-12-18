/**
 * `s-fab-bed` (mockup 04): the printable kit's body tube and fins merged
 * into one 3MF, in the 3D preview on the dry run's printer bed. The capture
 * fails unless the one file is body-merged.3mf, the preview stands on the
 * bed in print placement, and the drawn solid sits where the dry run says.
 */
import { settle, type DriveContext } from "../hooks.ts";
import { answered, requireChips, setUpPanel } from "./fabricate.ts";
import { previewReady, showPreview } from "./fabPreview.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const { page } = ctx;
  await setUpPanel(ctx, ["body", "fins"], { children: false, merge: true, format: "3mf" });
  const state = await answered(page, ["ready"]);
  requireChips(state, ["body", "fins"]);
  if (state.rows.map((r) => r.file).join() !== "body-merged.3mf") throw new Error(`capture: the files are ${state.rows.map((r) => r.file).join(", ")}, not body-merged.3mf`);
  await showPreview(page, "preview");
  const preview = await previewReady(page, "print");
  if (preview.bed !== "on" || !preview.caption.startsWith("Print bed")) throw new Error(`capture: the bed is ${preview.bed} (${preview.caption})`);
  if (preview.solids !== 1) throw new Error(`capture: ${preview.solids} solids drawn, not one merged solid`);
  await settle(page, 500);
  return { state, preview };
}
