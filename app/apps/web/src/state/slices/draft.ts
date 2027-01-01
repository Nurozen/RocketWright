/**
 * `draft`: UI edits not yet committed. The WASM core previews them (a pure
 * function of the mirror plus the ops, I4) and the sidecar answers a dry run
 * with the CheckDelta. Only `commit()` writes, through `model.patch` (I1, I2).
 */
import type { CheckReport, EvaluatedModel, MutationOut, PatchOp, schema } from "@rw/contracts";
import { libraryMaterials } from "../libraryMaterials.ts";
import { createMutate, createRemoveComponent, mirrorHash, noteLanded } from "../mutate.ts";
import type { DeepReadonly, DraftPlacement, DraftSlice, DraftSolids, Landed, SliceCtx } from "../types.ts";
import { failureText } from "../writeWords.ts";

/**
 * A later `replace` supersedes an earlier `replace` or `add` on the same path
 * (array appends `/-` never coalesce).
 */
export function coalesce(ops: readonly PatchOp[]): PatchOp[] {
  const out: PatchOp[] = [];
  for (const op of ops) {
    if (op.op === "replace" && !op.path.endsWith("/-")) {
      // Only when nothing else touched the path since (a remove in between keeps both).
      const i = out.findLastIndex((o) => o.path === op.path || ("from" in o && o.from === op.path));
      const prev = i >= 0 ? out[i]! : null;
      if (prev !== null && (prev.op === "replace" || prev.op === "add") && prev.path === op.path) {
        // Keep the earlier op kind: add-then-replace is still an add.
        out[i] = { ...out[i]!, value: op.value } as PatchOp;
        continue;
      }
    }
    out.push(op);
  }
  return out;
}

/** Why the rocket cannot be worked out with the part placed as the draft has it: a size that is no size, or a thing that is not there. Null when it can, and for a draft of another kind. */
export function placementFault({ placement, previewCheck, delta }: DeepReadonly<Pick<DraftSlice, "placement" | "previewCheck" | "delta">>): string | null {
  if (placement === null) return null;
  const of = (d: DeepReadonly<schema.Diagnostic>) => d.severity === "error" && ["attach", "mount"].some((k) => d.path === `/c/${placement.id}/${k}` || d.path?.startsWith(`/c/${placement.id}/${k}/`) === true);
  return (previewCheck?.diagnostics.find(of) ?? delta?.new_diagnostics?.find(of))?.message ?? null;
}

export const EMPTY_DRAFT = {
  ops: [] as PatchOp[],
  label: null,
  placement: null,
  baseHash: null,
  stale: false,
  preview: null,
  previewCheck: null,
  previewDeferred: false,
  previewError: null,
  delta: null,
  solids: null,
  pending: false,
  error: null,
} satisfies Partial<DraftSlice>;

export function createDraftSlice(ctx: SliceCtx): DraftSlice {
  /** Bumps on every edit/discard so late dry-run answers are dropped. */
  let gen = 0;
  /** The comparison of the shapes that is running, if one is. */
  let comparing: Promise<void> = Promise.resolve();
  /** The commit in flight: `mutate` can settle a draft while Save is still answering, and ops must not apply twice. */
  let inFlight: { ops: readonly PatchOp[]; done: Promise<MutationOut> } | null = null;
  /** What `lendFaces` was last given. The core takes a row only for the shape it was measured on, so an old one does no harm. */
  let lent: readonly schema.LockedFace[] = [];
  /** Writes what was edited while `inFlight` was on its way, after it lands. */
  let queued: Promise<MutationOut> | null = null;

  /** Takes the written ops out of the draft; what was typed since stays open, based on the model it will now apply to. */
  const landed = (sent: readonly PatchOp[], out: MutationOut): void => {
    const now = ctx.get().draft;
    noteLanded(ctx, out);
    // The answer comes before the push: what was written stays in view until the mirror has it (`afterMirrorChange`), or the model would go back for a moment.
    const shown = ctx.landed === null ? {} : { preview: now.preview, previewCheck: now.previewCheck, previewDeferred: now.previewDeferred };
    if (now.ops === sent) ctx.patch("draft", { ...EMPTY_DRAFT, ops: [], ...shown });
    else if (now.ops.length > 0) ctx.patch("draft", { ops: now.ops.filter((op) => !sent.includes(op)), baseHash: out.model_hash });
    // The push came first, and what is left was last drawn with the written edits on top of themselves.
    if (ctx.get().draft.ops.length > 0 && mirrorHash(ctx) === out.model_hash) ctx.get().draft.redraw();
  };

  /** Shows `ops` at once, and asks the session what they do. */
  const tried = async (ops: PatchOp[], over: Partial<DraftSlice>): Promise<void> => {
    const { client, projectId } = ctx.conn();
    const my = ++gen;
    ctx.patch("draft", { ops, pending: true, error: null, solids: null, ...over, ...preview(ctx, ops, lent) });
    try {
      const out = await client.call("model.patch", { projectId, ops, dry_run: true });
      if (my === gen) ctx.patch("draft", { delta: out.delta, pending: false });
    } catch (e) {
      if (my === gen) ctx.patch("draft", { pending: false, error: e instanceof Error ? e.message : String(e) });
    }
  };

  const send = async (): Promise<MutationOut> => {
    const { client, projectId } = ctx.conn();
    const d = ctx.get().draft;
    if (d.ops.length === 0) throw new Error("nothing to commit");
    const my = ++gen;
    ctx.patch("draft", { pending: true, error: null });
    ctx.draftWriting = true;
    const write = async (): Promise<MutationOut> => {
      try {
        const params = d.label === null ? { projectId, ops: d.ops } : { projectId, ops: d.ops, label: d.label };
        const out = await client.call("model.patch", params);
        landed(d.ops, out);
        return out;
      } catch (e) {
        if (my === gen) ctx.patch("draft", { pending: false, error: failureText(e) });
        throw e;
      } finally {
        ctx.draftWriting = false;
      }
    };
    const done = write().finally(() => {
      inFlight = null;
    });
    inFlight = { ops: d.ops, done };
    return done;
  };

  return {
    ...EMPTY_DRAFT,
    ops: [],
    engine: { state: "idle" },

    async edit(ops: PatchOp[], label?: string, placement?: DraftPlacement): Promise<void> {
      if (ops.length === 0) return;
      const s = ctx.get();
      const hash = mirrorHash(ctx);
      // The last commit has landed but its push has not: this draft starts on the commit's model, and the push must not read as another writer.
      const base = ctx.landed !== null && (ctx.landed.from === hash || ctx.landed.through.includes(hash ?? "")) ? ctx.landed.to : hash;
      await tried(coalesce([...s.draft.ops, ...ops]), {
        label: label ?? s.draft.label,
        placement: placement ?? s.draft.placement,
        baseHash: s.draft.ops.length === 0 ? base : s.draft.baseHash,
      });
    },

    rebase(hash: string): void {
      const { ops } = ctx.get().draft;
      if (ops.length > 0) void tried(ops, { baseHash: hash, stale: false });
    },

    redraw(): void {
      const { ops } = ctx.get().draft;
      if (ops.length > 0) ctx.patch("draft", preview(ctx, ops, lent));
    },

    discard(): void {
      gen++;
      ctx.patch("draft", { ...EMPTY_DRAFT, ops: [] });
    },

    commit(): Promise<MutationOut> {
      const { placement, stale } = ctx.get().draft;
      if (inFlight === null && placement !== null) {
        if (stale) return Promise.reject(new Error("The rocket changed while this was being placed."));
        const fault = placementFault(ctx.get().draft);
        if (fault !== null) return Promise.reject(new Error(fault));
      }
      if (inFlight === null) return send();
      const sending = inFlight;
      // Nothing was edited since this write began: that write is the answer.
      if (ctx.get().draft.ops === sending.ops) return sending.done;
      // Edited since: the newer value needs a write of its own, after this one lands.
      if (queued === null) {
        const next = () => {
          queued = null;
          return ctx.get().draft.ops.length === 0 ? sending.done : send();
        };
        queued = sending.done.then(next, next);
      }
      return queued;
    },

    noteLanded(out: Landed, restored = false): void {
      noteLanded(ctx, out, restored);
    },

    stepDue(): number | null {
      const due = ctx.landedStep;
      const shown = ctx.get().project.snapshot?.history.steps ?? [];
      return due !== null && !shown.some((s) => s.seq >= due) ? due : null;
    },

    async settled(): Promise<string | null> {
      let last: string | null = null;
      // Each wait can start the queued write, so the loop re-reads both.
      for (let next = queued ?? inFlight?.done; next !== undefined; next = queued ?? inFlight?.done) {
        const out = await next.catch(() => null);
        if (out !== null) last = out.model_hash;
      }
      // Answered before anyone asked, push still on its way: that write is in history, and the mirror is about to say so.
      return ctx.landed?.to ?? last;
    },

    compareSolids(): Promise<void> {
      const my = gen;
      const current = () => my === gen && ctx.get().draft.ops.length > 0;
      if (!current()) return Promise.resolve();
      ctx.patch("draft", { solids: { state: "checking" } });
      comparing = comparing.then(async () => {
        if (!current()) return;
        let solids: DraftSolids;
        try {
          const { client, projectId } = ctx.conn();
          const out = await client.call("model.patch", { projectId, ops: ctx.get().draft.ops, dry_run: true, solids: true });
          solids = out.solids == null || out.diagnostics == null ? { state: "failed", message: "The session did not compare the shapes." } : { state: "done", report: out.solids, diagnostics: out.diagnostics };
        } catch (e) {
          solids = { state: "failed", message: e instanceof Error ? e.message : String(e) };
        }
        if (current()) ctx.patch("draft", { solids });
      });
      return comparing;
    },

    lendFaces(faces): void {
      lent = faces;
      const { ops, previewDeferred } = ctx.get().draft;
      if (previewDeferred && ops.length > 0) ctx.patch("draft", preview(ctx, ops as PatchOp[], lent));
    },

    dryRun(ops: readonly PatchOp[]): Promise<MutationOut> {
      const { client, projectId } = ctx.conn();
      return client.call("model.patch", { projectId, ops: [...ops], dry_run: true });
    },

    mutate: createMutate(ctx),
    removeComponent: createRemoveComponent(ctx),
  };
}

/**
 * The preview core's check cannot be trusted for this rocket: it has no motor
 * files, so a `lib:` motor reads as "was not resolved", and a bare designation a
 * `lib/motors` file answers does too, though the sidecar resolved it. Only the
 * sidecar's dry run can check these (plan: `lib:` drafts defer to it).
 */
function motorNeedsSidecar(evaluated: EvaluatedModel, check: CheckReport, committed: DeepReadonly<CheckReport> | null | undefined): boolean {
  const config = evaluated.config == null ? undefined : evaluated.configs[evaluated.config];
  if (config?.motors.some((m) => m.motor?.startsWith("lib:") === true) === true) return true;
  if (committed == null) return false;
  const known = new Set(committed.diagnostics.filter((d) => d.code === "RW-W101").map((d) => d.path ?? ""));
  return check.diagnostics.some((d) => d.code === "RW-W101" && !known.has(d.path ?? ""));
}

/**
 * The draft has a part the core has no solid of, or cannot place, that the
 * rocket as it is has: one made with a value the draft changes, or one that
 * goes on a face that is neither in the part lock nor lent (`lendFaces`). The
 * core's numbers are then of a rocket without it. The dry run has it built and
 * measured.
 */
function partWaits(evaluated: EvaluatedModel, committed: DeepReadonly<EvaluatedModel> | null | undefined): boolean {
  const waits = (m: DeepReadonly<EvaluatedModel>) => m.components.flatMap((c) => (c.shape.type !== "part" ? [] : [...(c.shape.status === "pending" ? [`${c.id} solid`] : []), ...(c.shape.mount?.status === "pending" ? [`${c.id} mount`] : [])]));
  const known = new Set(committed == null ? [] : waits(committed));
  return waits(evaluated).some((id) => !known.has(id));
}

/** Runs the WASM preview when a version-matched core with `applyAndEval` is loaded. */
function preview(ctx: SliceCtx, ops: PatchOp[], faces: readonly schema.LockedFace[]): Pick<DraftSlice, "preview" | "previewCheck" | "previewDeferred" | "previewError"> {
  const s = ctx.get();
  const core = ctx.core;
  const files = s.project.snapshot?.files.files;
  if (s.draft.engine.state !== "ready" || core === null || core.applyAndEval === undefined || files === undefined) {
    return { preview: null, previewCheck: null, previewDeferred: false, previewError: null };
  }
  try {
    // The core does not get the files of `lib/`, and would call a material from there undefined and the part massless.
    const req = { files: files as Record<string, string>, ops, faces, library: libraryMaterials(files, s.project.snapshot?.evaluated) };
    if (core.applyAndCheck !== undefined) {
      const d = core.applyAndCheck(req);
      const deferred = motorNeedsSidecar(d.evaluated, d.check, s.project.snapshot?.check) || partWaits(d.evaluated, s.project.snapshot?.evaluated);
      return { preview: d.evaluated, previewCheck: deferred ? null : d.check, previewDeferred: deferred, previewError: null };
    }
    return { preview: core.applyAndEval(req), previewCheck: null, previewDeferred: false, previewError: null };
  } catch (e) {
    return { preview: null, previewCheck: null, previewDeferred: false, previewError: e instanceof Error ? e.message : String(e) };
  }
}
