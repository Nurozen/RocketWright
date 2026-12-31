/**
 * `s-parts-fillet` (mockup 03): the dialog of the sled's last fillet with a
 * radius the 2 mm walls cannot take, so it says what is wrong and which radius
 * builds. Nothing of it is accepted.
 */
import type { DriveContext } from "../hooks.ts";
import { openPart, requireParts, requireTooLarge, tryFeature } from "./parts.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const state = await openPart(ctx, "sled");
  requireParts(state, { open: "sled", features: 16, params: ["sled_length", "wall_height", "wall_length"] });
  const dialog = await tryFeature(ctx, "Fillet edges", "radius", "1.5 mm");
  requireTooLarge(dialog, "radius", "1.5 mm");
  return { state, dialog };
}
