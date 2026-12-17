/**
 * The left rail's agent threads and the shell actions on them (pure TS, no
 * React; B12, R6.9): the project's Lecturn threads bound to pages through
 * their `appData`, opening and creating them through the embedded pane's
 * bridge (`lecturn/thread.open`; new ones through the app server), Settings (Lecturn's
 * providers panel), and page navigation that keeps the pane on one of the
 * page's threads. Opening refs and result cards lives in
 * `state/navigation.ts`. (B17 removed the old chat these used to drive.)
 */
import type { PageId, RwRef, ThreadBinding } from "@rw/contracts";
import { entityOf, pageOfRef } from "../state/entities.ts";
import type { AppState } from "../state/types.ts";
import type { AppStore } from "../state/store.ts";
import { chatCovered } from "../state/slices/fabricate.ts";
import { activeRailKey, appDataOf, embedRailThreads, listedOn, paneOf, railKey, type RailThread } from "./threads.ts";

/**
 * Threads the rail lists on `page`, newest first: the project's Lecturn
 * threads bound to the page, or to an artifact that lives on it (by their
 * parsed `appData`), one entry per source thread (a copy and its sidecar
 * original are one, D21, D25), and unbound ones on every page. Empty until
 * the pane is mounted.
 */
export function railThreads(s: AppState, page: PageId = s.ui.page): RailThread[] {
  if (!lecturnRail(s)) return [];
  const on = threadPageOf(page);
  return embedRailThreads(s.chat.lecturn.threads ?? []).filter((t) => listedOn(t.binding, on, pageOfRef));
}

/** The page whose threads `page` lists and binds new ones to: Fabricate counts as Assembly (deviation 19). */
export function threadPageOf(page: PageId): PageId {
  return page === "fabricate" ? "assembly" : page;
}

/** The page a rail thread is listed on by its own binding (an unbound thread is listed everywhere: null). */
function bindingPage(t: RailThread): PageId | null {
  if (t.binding === null) return null;
  return "page" in t.binding ? threadPageOf(t.binding.page) : pageOfRef(t.binding.artifact);
}

/** The rail lists Lecturn's threads: the embed is mounted as the pane. */
export function lecturnRail(s: AppState): boolean {
  return s.chat.lecturn.embedded;
}

/** The rail entry that shows as selected: the embed's thread, by its rail key (D25). */
export function selectedRailId(s: AppState): string | null {
  if (!lecturnRail(s)) return null;
  const l = s.chat.lecturn;
  return activeRailKey(l.threads, l.activeThreadId, l.activeKey);
}

/** The Lecturn thread bound to `ref`, if any (its rail entry). */
export function embedArtifactThread(s: AppState, ref: RwRef): RailThread | undefined {
  return embedRailThreads(s.chat.lecturn.threads ?? []).find((t) => t.binding !== null && "artifact" in t.binding && t.binding.artifact === ref);
}

/** The embed's bridge when it is the pane and mounted, else null. */
function embedPane(store: AppStore) {
  return lecturnRail(store.getState()) ? paneOf(store) : null;
}

/** The project has no thread yet and none is on its way: the pane offers a first one. */
export function showStartChat(s: AppState): boolean {
  const l = s.chat.lecturn;
  return lecturnRail(s) && l.threads !== null && l.threads.length === 0 && l.activeThreadId === null;
}

/**
 * Opens a thread: `id` is a rail key or a Lecturn thread id; the pane is
 * asked to show its current thread (`lecturn/thread.open`).
 */
export async function openThread(store: AppStore, id: string): Promise<void> {
  const s = store.getState();
  if (!lecturnRail(s)) return;
  const entry = embedRailThreads(s.chat.lecturn.threads ?? []).find((t) => t.id === id || t.threadId === id);
  const threadId = entry?.threadId ?? id;
  const pane = paneOf(store);
  if (pane === null) return;
  s.chat.setLecturnThread(threadId);
  pane.openThread(threadId);
}

/** Settings (header, agent pane; W3.6): Lecturn's providers panel opens in the pane. */
export function openProviders(store: AppStore): void {
  embedPane(store)?.openProviders();
}

/**
 * A new thread with its binding set as it is created (D12), then shown in the
 * pane. The app server makes it, because the guest's `lecturn/thread.new`
 * fails while the guest is connecting (`LecturnLink.createThread`); opening
 * a thread that exists works at any moment.
 */
async function newEmbedThread(store: AppStore, binding: ThreadBinding, title: string): Promise<void> {
  if (!lecturnRail(store.getState())) return;
  const threadId = await store.getState().chat.createThread({ title, appData: appDataOf(binding) });
  if (threadId !== null) await openThread(store, threadId);
}

/** `+ New thread` and the empty pane's Start a chat: a thread bound to the current page. */
export function newPageThread(store: AppStore, title?: string): Promise<void> {
  return newEmbedThread(store, { page: threadPageOf(store.getState().ui.page) }, title ?? "New thread");
}

/**
 * Opening an artifact (component, run, revision, step) opens its bound
 * thread, or asks for a new one bound to it with the artifact's name as the
 * title.
 */
export async function openArtifactThread(store: AppStore, ref: RwRef, title?: string): Promise<void> {
  const s = store.getState();
  if (!lecturnRail(s)) return;
  const bound = embedArtifactThread(s, ref);
  if (bound !== undefined) await openThread(store, bound.id);
  else await newEmbedThread(store, { artifact: ref }, title ?? entityOf(s.project.snapshot, ref, s.runs.overlay).label);
}

/**
 * Keeps the pane on one of the page's threads: when the selected thread is
 * not listed on the page, the newest page thread opens. A page without
 * threads keeps what the pane shows, and so does a page whose panel covers
 * the pane (Fabricate): closing it returns to the chat as it was.
 */
export async function ensurePageThread(store: AppStore): Promise<void> {
  const s = store.getState();
  if (!lecturnRail(s) || s.chat.lecturn.threads === null || paneOf(store) === null || chatCovered(s)) return;
  const listed = railThreads(s);
  const selected = selectedRailId(s);
  // A thread the list does not name yet (just made) is left alone until it does.
  if (selected === null && s.chat.lecturn.activeThreadId !== null) return;
  if (selected !== null && listed.some((t) => t.id === selected)) return;
  const first = listed[0];
  if (first !== undefined) await openThread(store, first.id);
}

/**
 * Leaves a page that covers the chat (Fabricate) for the page it was opened
 * from, so the chat shows again; with `threadId`, that thread opens and the
 * page is the one it was opened from when the thread is listed there, else
 * the page its binding names.
 */
export async function uncoverChat(store: AppStore, threadId?: string): Promise<void> {
  const s = store.getState();
  const back = s.fabricate.previous ?? "assembly";
  if (threadId === undefined) {
    if (chatCovered(s)) await navigatePage(store, back);
    return;
  }
  const entry = embedRailThreads(s.chat.lecturn.threads ?? []).find((t) => t.id === threadId || t.threadId === threadId);
  const target = entry === undefined || listedOn(entry.binding, threadPageOf(back), pageOfRef) ? back : (bindingPage(entry) ?? back);
  // Opened first, so the page change keeps it: `ensurePageThread` leaves a thread listed on the new page alone.
  await openThread(store, entry?.id ?? threadId);
  if (chatCovered(store.getState()) || store.getState().ui.page !== target) await navigatePage(store, target);
}

/**
 * The thread the covered chat would show an approval card in: the open
 * thread when it waits on one, else the newest waiting thread; null when
 * none waits (the panel's header badge, R7.4).
 */
export function awaitingApproval(s: AppState): RailThread | null {
  const threads = s.chat.lecturn.threads ?? [];
  const waiting = threads.filter((t) => t.state === "awaiting-approval");
  if (waiting.length === 0) return null;
  const pick = waiting.find((t) => t.threadId === s.chat.lecturn.activeThreadId) ?? [...waiting].sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt))[0]!;
  const key = railKey(pick);
  return embedRailThreads(threads).find((r) => r.id === key) ?? null;
}

/** Switches page and rebinds the agent pane to that page's threads. */
export async function navigatePage(store: AppStore, page: PageId, tab?: string): Promise<void> {
  await store.getState().ui.goToPage(page, tab);
  await ensurePageThread(store);
}
