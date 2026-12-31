/**
 * `s-parts-sketch` (mockup 02): the sled's battery cradle open as a sketch. Its
 * strap slots have lost their two positions (the seed's step), so they can move
 * up and down, and the first of the two is being given again: the field is open
 * with its size typed. The pointer rests on the upper wall, which shows its
 * constraints. Nothing of it is accepted.
 */
import type { DriveContext } from "../hooks.ts";
import { openPart, openSketch, pointAtSheet, requireParts, requireSketch, typeDimension } from "./parts.ts";

/** From the line between the slots to the middle of the upper one, with the number left of it (mm on the sheet). */
export const SLOT: readonly (readonly [number, number])[] = [[100, 0], [113, 12], [100, 6]];

/** On the upper wall's inner side. */
const WALL = [140, 18] as const;

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const state = await openPart(ctx, "sled");
  requireParts(state, { open: "sled", features: 16, params: ["sled_length", "wall_height", "wall_length"] });
  await openSketch(ctx, "Battery cradle");
  await typeDimension(ctx, SLOT, "12 mm");
  const sketch = await pointAtSheet(ctx, WALL);
  requireSketch(sketch, { name: "Battery cradle", freedom: 2, field: "12 mm" });
  return { state, sketch };
}
