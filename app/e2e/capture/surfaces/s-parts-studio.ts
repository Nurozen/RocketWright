/**
 * `s-parts-studio` (mockup 01): the electronics sled open on Design's Parts
 * tab, seen from the isometric direction, with a chat about it in the pane.
 * The hovered face and the rollback bar join this drive with the steps that
 * build them.
 */
import { seedEmbedThreads } from "../embed.ts";
import { Hooks, requireEmbed, settle, type DriveContext } from "../hooks.ts";
import { openPart, requireParts } from "./parts.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  await requireEmbed(ctx.page);
  const unready = (await ctx.paneReady?.()) ?? null;
  if (unready !== null) throw new Error(`capture: ${unready}`);
  // The page first: its thread is bound to Parts, and opening the page later would show another chat.
  const state = await openPart(ctx, "sled");
  requireParts(state, { open: "sled", features: 16, params: ["sled_length", "wall_height"] });
  if (state.view!.looking !== "iso") throw new Error(`capture: the part is seen from ${state.view!.looking}, not iso`);
  const chat = await Hooks.seedOnly(ctx.rpcUrl, (hooks) => seedEmbedThreads(ctx, hooks, "s-parts-studio"));
  await settle(ctx.page, 500);
  return { state, chat };
}
