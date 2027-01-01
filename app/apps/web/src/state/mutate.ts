/**
 * `mutate`: one direct edit (add a part, delete a sim), committed at once.
 * Form edits use the draft slice instead. An open draft is settled first:
 * left open, this edit's own commit would read as another writer and mark the
 * draft stale (`slices/project.ts`). A placement is not, since only its tick
 * writes it: it stays open, on the rocket as this edit leaves it.
 */
import type { MutationOut, PatchOp } from "@rw/contracts";
import type { Landed, SliceCtx } from "./types.ts";
import { fileNotes, restoreNotes } from "./writeWords.ts";

export function mirrorHash(ctx: Pick<SliceCtx, "get">): string | null {
  const snap = ctx.get().project.snapshot;
  return snap?.evaluated?.model_hash ?? snap?.files.model_hash ?? null;
}

/**
 * A write answered; its push comes a moment later. Until then the mirror (and
 * its history) is the model before this write, so anything that needs the
 * state after it waits for `to`. What it says of files it replaced or left
 * alone goes to the window; of a restore, all it says.
 */
export function noteLanded(ctx: Pick<SliceCtx, "get" | "patch" | "landed" | "landedStep">, { model_hash: hash, step, warnings }: Landed, restored = false): void {
  const notes = restored ? restoreNotes(warnings) : fileNotes(warnings);
  if (notes.length > 0) ctx.patch("ui", (u) => ({ fileNotes: [...u.fileNotes, ...notes] }));
  const seq = step == null ? NaN : Number(/\d+$/.exec(step)?.[0]);
  if (seq > (ctx.landedStep ?? 0)) ctx.landedStep = seq;
  const from = mirrorHash(ctx);
  // Its push beat the answer: the mirror already shows this write, and no later push would clear the wait.
  if (from === hash) {
    ctx.landed = null;
    return;
  }
  // A write before this one has not been pushed yet: its push is on the way here too.
  const earlier = ctx.landed !== null && (ctx.landed.from === from || ctx.landed.through.includes(from ?? "")) ? [...ctx.landed.through, ctx.landed.to] : [];
  ctx.landed = { from, to: hash, through: earlier };
}

async function settleDraft(ctx: SliceCtx): Promise<void> {
  // A placement whose tick was pressed is on its way, and comes first.
  if (ctx.get().draft.placement !== null) await ctx.get().draft.settled();
  const draft = ctx.get().draft;
  if (draft.ops.length === 0 || draft.placement !== null) return;
  // Saving ops built on a model that has since changed is the user's call, not a side effect.
  if (draft.stale) throw new Error("The model changed under your unsaved edit. Save or discard that edit first.");
  await draft.commit();
}

/**
 * Makes the one direct write `call` with a placement left open. `over` says
 * that the write puts the placed part itself somewhere, or takes it away: then
 * the placement is out of date, as it is when somebody else writes.
 */
async function beside<T extends Landed>(ctx: SliceCtx, over: (id: string) => boolean, call: () => Promise<T>): Promise<T> {
  await settleDraft(ctx);
  const { placement, stale } = ctx.get().draft;
  const from = mirrorHash(ctx);
  const out = await call();
  noteLanded(ctx, out);
  const now = ctx.get().draft;
  // A mirror that moved on meanwhile, and not by a write of ours, has another writer's in it.
  const at = mirrorHash(ctx);
  const ours = at === from || at === out.model_hash || ctx.landed?.through.includes(at ?? "") === true;
  if (placement !== null && now.placement?.of === placement.of && !stale && ours && !over(placement.id)) now.rebase(out.model_hash);
  return out;
}

/** The op says where the component `id` is, or is about all of it. */
const places = (op: PatchOp, id: string): boolean => op.path === `/c/${id}` || ["attach", "mount"].some((k) => op.path === `/c/${id}/${k}` || op.path.startsWith(`/c/${id}/${k}/`));

export function createMutate(ctx: SliceCtx) {
  return async function mutate(ops: readonly PatchOp[], label?: string): Promise<MutationOut | null> {
    if (ops.length === 0) return null;
    const { client, projectId } = ctx.conn();
    return beside(
      ctx,
      (id) => ops.some((op) => places(op, id)),
      () => client.call("model.patch", label === undefined ? { projectId, ops: [...ops] } : { projectId, ops: [...ops], label }),
    );
  };
}

/**
 * Deletes a part, `also` any more parts, and everything attached to them.
 * `component.remove`, not a patch, because the sidecar also drops the motor
 * and deploy entries of every removed part, all in one history step.
 */
export function createRemoveComponent(ctx: SliceCtx) {
  return async function removeComponent(id: string, label: string, also: readonly string[] = []): Promise<MutationOut> {
    const { client, projectId } = ctx.conn();
    return beside(
      ctx,
      (placed) => placed === id || also.includes(placed),
      () => client.call("component.remove", { projectId, id, recursive: true, label, ...(also.length > 0 ? { also: [...also] } : {}) }),
    );
  };
}
