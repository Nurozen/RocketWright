/**
 * Typed values that have not reached the model yet (D22). `project.disconnect`
 * clears the draft, a page change unmounts the fields with no blur, and a
 * native accelerator fires with no blur, so anything that leaves a project or
 * a page asks here first: every field that holds typed text registers, and
 * every write a field starts is tracked, so a flush can wait for the ones
 * already on their way.
 *
 * A module of its own rather than store state: a field is a closure over its
 * component, and only one project surface is mounted at a time.
 */
import { useEffect, useRef } from "react";
import { unsavedParts } from "./slices/partFeatures.ts";
import type { AppStore } from "./store.ts";
import type { AppState } from "./types.ts";

export interface DirtyField {
  /** Holds typed text the model does not have. */
  dirty(): boolean;
  /** Writes the text. A string says why it cannot be saved as typed; null means it was sent (or there was nothing to send). */
  commit(): string | null;
  /** The person chose not to save this: forget the typed text, so nothing later writes it. */
  discard?(): void;
}

/**
 * A blur from the window losing focus, not from focus moving inside the page:
 * a native dialog opened, or another app came forward. The person has not left
 * the field, so its blur must neither commit nor reset the text: Keep editing
 * would find it gone. The field regains focus when the window does.
 *
 * Every field that registers here checks this before acting on a blur.
 *
 * The agent pane is a view of its own, so a click into it reads here as the
 * window losing focus too. Electron main hears the pane take focus and asks
 * for the same flush Save and quit uses (`host.onFlush`), which saves what a
 * focus move inside the page would and leaves invalid text typed and marked.
 */
export function windowLostFocus(): boolean {
  return !document.hasFocus();
}

const fields = new Set<DirtyField>();
/**
 * Writes on their way; each resolves to why it failed, or null. True for one
 * that the page which started it has to be there for: a custom part's edits
 * are kept by the store, with why one was refused, so only leaving the
 * project or moving its history waits for those.
 */
const writes = new Map<Promise<string | null>, boolean>();
/** Told when a field comes or goes and when a write lands. */
const listeners = new Set<() => void>();

function changed(): void {
  for (const listener of [...listeners]) listener();
}

export function onDirtyFieldsChanged(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

export function registerDirtyField(field: DirtyField): () => void {
  fields.add(field);
  changed();
  return () => {
    fields.delete(field);
    changed();
  };
}

/** Registers `field` for this component's life, always reading its latest render. */
export function useDirtyField(field: DirtyField): void {
  const latest = useRef(field);
  latest.current = field;
  useEffect(() => registerDirtyField({ dirty: () => latest.current.dirty(), commit: () => latest.current.commit(), discard: () => latest.current.discard?.() }), []);
}

/** Lets a flush wait for `write`. `failure` turns its result into the reason it did not save. `onPage` is false for a write a page change need not wait for. */
export function trackWrite<T>(write: Promise<T>, failure?: (result: T) => string | null, onPage = true): Promise<T> {
  const settled: Promise<string | null> = write.then(
    (result) => failure?.(result) ?? null,
    (e: unknown) => (e instanceof Error ? e.message : String(e)),
  );
  writes.set(settled, onPage);
  void settled.finally(() => {
    writes.delete(settled);
    changed();
  });
  return write;
}

export type WriteScope = "page" | "project";
const pending = (of: WriteScope): Promise<string | null>[] => [...writes].flatMap(([p, onPage]) => (onPage || of === "project" ? [p] : []));

/** True while a tracked write is still on its way. */
export function writesPending(of: WriteScope = "project"): boolean {
  return pending(of).length > 0;
}

/** Waits for the tracked writes; resolves to why any failed. */
export async function settleWrites(of: WriteScope = "project"): Promise<string[]> {
  const problems: string[] = [];
  // A write that lands can start another (a field's commit settling an open draft). A write stays
  // listed until it answers (`trackWrite` removes it), so a page change during this wait still sees it.
  const seen = new Set<Promise<string | null>>();
  for (let batch = pending(of); batch.length > 0; batch = pending(of).filter((p) => !seen.has(p))) {
    for (const p of batch) seen.add(p);
    for (const problem of await Promise.all(batch)) if (problem !== null) problems.push(problem);
  }
  return problems;
}

export function anyDirtyField(): boolean {
  return [...fields].some((f) => f.dirty());
}

/** Commits every dirty field and waits for the writes. Returns what could not be saved; empty means all of it was. */
export async function flushDirtyFields(of: WriteScope = "project"): Promise<string[]> {
  const problems: string[] = [];
  for (const field of [...fields]) {
    if (!field.dirty()) continue;
    const problem = field.commit();
    if (problem !== null) problems.push(problem);
  }
  problems.push(...(await settleWrites(of)));
  return problems;
}

/**
 * Saves what is typed and not yet in the model, draft included; for `page`,
 * what leaving the page would lose. A placement is only tried until its tick,
 * so an open one is named, never written.
 */
export async function flushProject(store: Pick<AppStore, "getState">, of: WriteScope = "project"): Promise<string[]> {
  const problems = await flushDirtyFields(of);
  // The tick was pressed: that one is on its way.
  if (store.getState().draft.placement !== null) await store.getState().draft.settled();
  const { draft, project } = store.getState();
  if (draft.ops.length === 0) return problems;
  if (draft.placement !== null) {
    const { id } = draft.placement;
    const name = [draft.preview, project.snapshot?.evaluated].flatMap((m) => m?.components ?? []).find((c) => c.id === id)?.name ?? id;
    return [...problems, `The placement of ${name} is not accepted. Accept or cancel it on the Assembly page.`];
  }
  if (draft.stale) return [...problems, "The model changed under your unsaved edit."];
  try {
    await draft.commit();
  } catch (e) {
    problems.push(e instanceof Error ? e.message : String(e));
  }
  return problems;
}

/**
 * The same before the project itself is left. A feature or a sketch that is
 * open on a custom part, or was left open on one, is only in this window, and
 * only the person can say that it is done: it is named, never written.
 */
export async function flushAll(store: Pick<AppStore, "getState">): Promise<string[]> {
  const problems = await flushProject(store);
  const { parts, ui } = store.getState();
  const nameOf = (id: string): string => parts.list?.find((p) => p.id === id)?.name ?? id;
  return [...problems, ...unsavedParts(parts, ui.units).map(({ part, name }) => `${name} on ${nameOf(part)} is not saved. Accept or cancel it on the Parts page.`)];
}

/** Each field forgets its typed text: the person chose not to save it. */
export function discardDirtyFields(): void {
  for (const field of [...fields]) field.discard?.();
}

/**
 * Typed text, an open draft, or a write still on its way, which a page change
 * would lose: a field reads clean from the moment its blur sends the save, and
 * a failure that comes back after the page is gone has nobody to tell. What is
 * open on a custom part is there again when its page is.
 */
export function hasUnsavedOnPage(state: { draft: { ops: readonly unknown[] } }): boolean {
  return state.draft.ops.length > 0 || anyDirtyField() || writesPending("page");
}

/** What quitting, or closing the project or changing to another, would lose. */
export function hasUnsavedWork(state: Pick<AppState, "draft" | "parts" | "ui">): boolean {
  return hasUnsavedOnPage(state) || writesPending() || unsavedParts(state.parts, state.ui.units).length > 0;
}

/** Test seam: forgets everything registered. */
export function resetDirtyFields(): void {
  fields.clear();
  writes.clear();
  listeners.clear();
}

/** Where typed text comes and goes without the store hearing of it: typing, Escape, a blur that commits. */
const FIELD_EVENTS = ["input", "change", "focusout", "keyup", "click"] as const;

export interface DirtyWatch {
  isDirty: () => boolean;
  send: (dirty: boolean) => void;
  target: Pick<EventTarget, "addEventListener" | "removeEventListener">;
  /** Other sources of change, each returning its unsubscribe. */
  sources: readonly ((listener: () => void) => () => void)[];
}

/**
 * Pushes whether anything is unsaved, only when that changes (R3.7), and false
 * when the watch ends: nothing is left to lose once a surface is gone. Checks
 * run after a timer because a capture of the event comes before React has
 * rendered the keystroke it carries.
 */
export function watchDirty({ isDirty, send, target, sources }: DirtyWatch): () => void {
  let last = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const check = (): void => {
    timer = null;
    const now = isDirty();
    if (now === last) return;
    last = now;
    send(now);
  };
  const schedule = (): void => {
    timer ??= setTimeout(check, 0);
  };
  for (const event of FIELD_EVENTS) target.addEventListener(event, schedule, true);
  const off = sources.map((source) => source(schedule));
  schedule();
  return () => {
    for (const event of FIELD_EVENTS) target.removeEventListener(event, schedule, true);
    for (const stop of off) stop();
    if (timer !== null) clearTimeout(timer);
    if (last) send(false);
  };
}
