/** `s-fab-files` (mockup 07): the printable kit's body tube and its children as STL, in the Files view, before writing. */
import { settle, waitFor, type DriveContext } from "../hooks.ts";
import { bodyAndChildren, thumbsSettled } from "./fabricate.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const state = await bodyAndChildren(ctx);
  await waitFor(ctx.page, "the Files view", () => document.querySelector('[data-testid="fabricate-page"]')?.getAttribute("data-view") === "files", null);
  const thumbs = await thumbsSettled(ctx.page);
  await settle(ctx.page);
  return { state, thumbs };
}
