/**
 * Undo/redo over the design history (02.shell.undo-redo). There is no
 * separate undo stack: the position is derived from the history steps
 * alone, and moving it is an ordinary `history_restore` (a new step whose
 * tree equals an earlier one, D3).
 *
 * Walking the steps oldest first builds an editor-style line of states:
 * an ordinary step drops every state after the current one and appends
 * itself; a restore step (tool `history_restore`, default title
 * `Restore step:N` / `Restore rev:NN`) to a state on the line only moves the
 * position there. So undo = restore the state before the position, redo =
 * restore the state after it, and a new edit after an undo clears redo.
 *
 * A fill (kind `fill`) is nobody's edit: it writes down what a custom part
 * that was changed by hand came out as. It belongs to the state it was made
 * in, so undo steps over it and it does not clear redo. Going back to a state
 * from before a fill keeps the part's numbers: the engine puts them back.
 * Pure.
 */
import type { HistoryStep, Revision } from "@rw/contracts";
import { settleWrites, writesPending } from "../state/dirtyFields.ts";
import type { DeepReadonly } from "../state/index.ts";
import type { AppStore } from "../state/store.ts";

type Step = Pick<DeepReadonly<HistoryStep>, "seq" | "title"> & { tool?: string | null | undefined; kind?: string | null | undefined };
type Rev = Pick<DeepReadonly<Revision>, "number" | "step">;

export interface UndoState {
  /** The step whose state the workspace shows (a restore step maps to the step it restored, a fill to the one before it). */
  shown: number | null;
  /** Restore target for undo / redo (step seqs), or null when there is nothing to move to. */
  undo: number | null;
  redo: number | null;
}

/** The version a restore step restored (`Restore step:3` → 3), else null. */
export function restoreTarget(step: Step, revisions: readonly Rev[] = []): number | null {
  if (step.tool !== "history_restore") return null;
  const m = /^Restore (step|rev):(\d+)$/.exec(step.title.trim());
  if (m === null) return null;
  const n = Number(m[2]);
  if (m[1] === "step") return n;
  return revisions.find((r) => r.number === n)?.step ?? null;
}

/** Human title of a step (`Restore step:3` → `Restored Step 03`); other titles unchanged. */
export function stepTitle(step: Step): string {
  const m = /^Restore (step|rev):(\d+)$/.exec(step.title.trim());
  if (step.tool !== "history_restore" || m === null) return step.title;
  return `Restored ${m[1] === "step" ? "Step" : "Rev"} ${m[2]!.padStart(2, "0")}`;
}

const isFill = (step: Step): boolean => step.kind === "fill";

/**
 * The state a step stands for: itself, or for a restore step the (canonical)
 * step it restored (`Restore step:4` after step 6 stands for step 4), or for a
 * fill the state it was made in.
 */
export function canonicalStep(steps: readonly Step[], revisions: readonly Rev[], seq: number): number {
  const canon = new Map<number, number>();
  let shown: number | undefined;
  for (const st of [...steps].sort((a, b) => a.seq - b.seq)) {
    const t = restoreTarget(st, revisions);
    shown = isFill(st) && shown !== undefined ? shown : t !== null ? (canon.get(t) ?? t) : st.seq;
    canon.set(st.seq, shown);
    if (st.seq === seq) break;
  }
  return canon.get(seq) ?? seq;
}

export function undoState(steps: readonly Step[], revisions: readonly Rev[] = []): UndoState {
  const sorted = [...steps].sort((a, b) => a.seq - b.seq);
  const canon = new Map<number, number>();
  let line: number[] = [];
  let at = -1;
  for (const st of sorted) {
    if (isFill(st) && at >= 0) {
      canon.set(st.seq, line[at]!);
      continue;
    }
    const t = restoreTarget(st, revisions);
    const c = t !== null ? canon.get(t) : undefined;
    if (c !== undefined) {
      canon.set(st.seq, c);
      const j = line.lastIndexOf(c);
      if (j >= 0) {
        at = j;
        continue;
      }
      // A restore of a state no longer on the line (an abandoned branch): a new state.
      line = [...line.slice(0, at + 1), c];
      at = line.length - 1;
      continue;
    }
    canon.set(st.seq, st.seq);
    line = [...line.slice(0, at + 1), st.seq];
    at = line.length - 1;
  }
  if (at < 0) return { shown: null, undo: null, redo: null };
  return { shown: line[at]!, undo: at > 0 ? line[at - 1]! : null, redo: at < line.length - 1 ? line[at + 1]! : null };
}

export type HistoryMove = "undo" | "redo" | "revert";

/** How long a move waits for the mirror to show the write it just waited for. */
const MIRROR_WAIT_MS = 1_500;
/** The same for a step a write said it recorded: it is certain to come, and a rocket with custom parts on a busy machine takes its time. */
const STEP_WAIT_MS = 10_000;

function mirrorHash(store: Pick<AppStore, "getState">): string | null {
  const snap = store.getState().project.snapshot;
  return snap?.evaluated?.model_hash ?? snap?.files.model_hash ?? null;
}

const lastStep = (store: Pick<AppStore, "getState">): number => (store.getState().project.snapshot?.history?.steps ?? []).reduce((n, s) => Math.max(n, s.seq), 0);

/** Resolves to whether `ready` said so within the wait: the push of a landed write comes a moment after its answer. */
function untilMirror(store: AppStore, ready: () => boolean, ms = MIRROR_WAIT_MS): Promise<boolean> {
  if (ready()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const finish = (caughtUp: boolean) => {
      clearTimeout(timer);
      off();
      resolve(caughtUp);
    };
    const timer = setTimeout(() => finish(false), ms);
    const off = store.subscribe(() => {
      if (ready()) finish(true);
    });
  });
}

const BEHIND_WORDS: Record<HistoryMove, { done: string; press: string }> = {
  undo: { done: "undone", press: "Undo" },
  redo: { done: "redone", press: "Redo" },
  revert: { done: "reverted", press: "Revert" },
};

/**
 * Settles the draft before the history moves. Writes already on their way (a
 * blur from clicking Undo starts one) land first, and the mirror catches up
 * with whichever write last answered (even one that answered before this
 * click: its push comes separately; a restore is such a write too), so the target is worked out from the
 * state the person is undoing. A draft still
 * open after that is one that could not be saved or is out of date: left open
 * across a restore it goes stale and blocks every direct edit, so it is
 * dropped. For Undo, dropping it is the whole move: it was the latest change.
 *
 * Resolves to whether the history should still move. Rejects, with words for
 * the person, if the mirror has not caught up within the wait: the target
 * would come from the history before that write, and Undo would take back two
 * edits. Nothing has moved, so pressing again is safe.
 */
export async function settleForHistory(store: AppStore, kind: HistoryMove): Promise<boolean> {
  const before = mirrorHash(store);
  const last = lastStep(store);
  const writing = writesPending();
  const problems = await settleWrites();
  const hash = await store.getState().draft.settled();
  // The target is worked out from the steps, and one need not change the model: the name of a part's feature does not.
  const stepped = await untilMirror(store, () => store.getState().draft.stepDue() === null, STEP_WAIT_MS);
  // A write that failed changed nothing, so no push is coming for it.
  const shown = hash !== null ? await untilMirror(store, () => mirrorHash(store) === hash) : writing && problems.length === 0 ? await untilMirror(store, () => mirrorHash(store) !== before || lastStep(store) !== last) : true;
  if (!stepped || !shown) {
    const { done, press } = BEHIND_WORDS[kind];
    throw new Error(`The last change has not finished saving, so nothing was ${done}. Press ${press} again in a moment.`);
  }
  const draft = store.getState().draft;
  if (draft.ops.length === 0) return true;
  draft.discard();
  return kind !== "undo";
}

/** True when a key event belongs to the control it landed in: a shortcut must leave these alone. */
export function isEditableTarget(target: EventTarget | null): boolean {
  const el = target as { tagName?: string; isContentEditable?: boolean } | null;
  const tag = el?.tagName?.toUpperCase();
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el?.isContentEditable === true;
}

/** The shortcut an undo/redo key event means, or null (text fields keep their own undo). */
export function undoKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey" | "target">): "undo" | "redo" | null {
  if (e.altKey || !(e.metaKey || e.ctrlKey)) return null;
  if (isEditableTarget(e.target)) return null;
  const k = e.key.toLowerCase();
  if (k === "z") return e.shiftKey ? "redo" : "undo";
  if (k === "y" && e.ctrlKey && !e.metaKey) return "redo";
  return null;
}

/** `<input>` types with no text to undo. */
const NON_TEXT_INPUTS: ReadonlySet<string> = new Set(["button", "checkbox", "color", "file", "image", "radio", "range", "reset", "submit"]);

/** True for a control with its own text history, which a native Undo would change. */
export function isTextField(el: Element | null): boolean {
  if (el === null) return false;
  if ((el as HTMLElement).isContentEditable === true || el.tagName === "TEXTAREA") return true;
  return el.tagName === "INPUT" && !NON_TEXT_INPUTS.has((el as HTMLInputElement).type);
}

/**
 * The native menu's Undo or Redo in the focused text field, if there is one
 * (R0.10). A custom menu item suppresses the native action, so the field gets
 * it here. False means no text field has focus: it is the design history's.
 */
export function undoInField(kind: "undo" | "redo", doc: Pick<Document, "activeElement" | "execCommand">): boolean {
  if (!isTextField(doc.activeElement)) return false;
  doc.execCommand(kind);
  return true;
}
