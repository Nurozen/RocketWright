/**
 * `s-parts-agent` (mockup 05): the light carrier after a person moved its wire
 * hole and an agent cut its flats: whose each feature and step is, and the
 * agent's card with what was expected and measured, and that it went on from
 * the person's change, which is marked on the model.
 */
import { requireEmbed, type DriveContext } from "../hooks.ts";
import { openPart, openTold, readAgentWork, requireAgentWork, requireParts } from "./parts.ts";

/** What the surface's seed has the agent add. */
export const AGENT_FEATURES = ["Flat section", "First flat", "Flats"];
/** What the person changed before the agent went on. */
export const CHANGED = "Wire hole position";
export const LAST_STEPS = [
  { title: "Move the wire hole", agent: false },
  { title: "Cut the first flat", agent: true },
  { title: "Cut four flats", agent: true },
];

export default async function drive(ctx: DriveContext): Promise<unknown> {
  await requireEmbed(ctx.page);
  const unready = (await ctx.paneReady?.()) ?? null;
  if (unready !== null) throw new Error(`capture: ${unready}`);
  const state = await openPart(ctx, "carrier");
  requireParts(state, { open: "carrier", features: state.features.length, params: state.params.map((p) => p.name) });
  // The conversation has a card for each of its steps; the page repeats none of them.
  const { chat, cards, cut, pictures, standIn } = await openTold(ctx, "s-parts-agent");
  const work = { ...(await ctx.page.evaluate(readAgentWork, null)), cards: cards.toReversed() };
  requireAgentWork(work, { marked: AGENT_FEATURES, steps: LAST_STEPS, changed: CHANGED }, standIn);
  // Which cards had a picture of what they cut: a session that sends none leaves the card without.
  return { state, chat, cut, pictures, work };
}
