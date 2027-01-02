/**
 * `s-parts-fillet` (mockup 03): the dialog of the sled's last fillet with a
 * radius the 2 mm walls cannot take, so it says what is wrong and which radius
 * builds, with that one in the view. Nothing of it is accepted.
 */
import type { DriveContext } from "../hooks.ts";
import { openPart, requireParts, requireTooLarge, showing, tryFeature } from "./parts.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const state = await openPart(ctx, "sled");
  requireParts(state, { open: "sled", features: 16, params: ["sled_length", "wall_height", "wall_length"] });
  await tryFeature(ctx, "Fillet edges", "radius", "1.5 mm");
  // The radius that does build is drawn once it has been tried too.
  const dialog = await showing(ctx, "would");
  requireTooLarge(dialog, "radius", "1.5 mm");
  return { state, dialog };
}
