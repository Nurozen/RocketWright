/**
 * `s-parts-agent` (mockup 05): the light carrier after a person moved its wire
 * hole and an agent cut its flats: whose each feature and step is, and the
 * agent's card with what was expected and measured.
 */
import type { DriveContext } from "../hooks.ts";
import { openPart, readAgentWork, requireAgentWork, requireParts } from "./parts.ts";

/** What the surface's seed has the agent add. */
export const AGENT_FEATURES = ["Flat section", "First flat", "Flats"];
export const LAST_STEPS = [
  { title: "Move the wire hole", agent: false },
  { title: "Cut the first flat", agent: true },
  { title: "Cut four flats", agent: true },
];

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const state = await openPart(ctx, "carrier");
  requireParts(state, { open: "carrier", features: state.features.length, params: state.params.map((p) => p.name) });
  const work = await ctx.page.evaluate(readAgentWork, null);
  requireAgentWork(work, { marked: AGENT_FEATURES, steps: LAST_STEPS });
  return { state, work };
}
