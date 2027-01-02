/**
 * The app shell driven by the store (M1.49): header (project switcher, save
 * state, tabs, Check model), rail (page threads, Components tree or Runs with
 * eye toggles), history strip (steps, revisions, Compare), and the agent pane.
 * Every action goes through the store or the RPC client (I1, I2); page bodies
 * come from `renderPage` (pages and the viewport belong to their own steps).
 *
 * The agent pane (B10): with a connection and a project the pane body is the
 * Lecturn embed (`EmbedPane`; when Lecturn is unavailable it says so in the
 * rect), and page extras render into the RocketWright strip (`AgentExtras`)
 * outside its rect. B17 removed the old chat that used to stand in for it.
 *
 * The rail (B12) lists the project's Lecturn threads and its
 * actions go through the pane's bridge (`lecturn/thread.open`), and new
 * threads through the app server (`embed.createThread`); Settings opens Lecturn's providers
 * panel; `embed/wiring.ts` handles navigate, mentions, the D12 fallback,
 * run subtitles and the host context.
 */
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import type { PageId, RwRef } from "@rw/contracts";
import { awaitingApproval, ensurePageThread, navigatePage, newPageThread, openArtifactThread, openProviders, openThread, showStartChat, uncoverChat } from "../embed/rail.ts";
import { setPane } from "../embed/threads.ts";
import { wirePane } from "../embed/wiring.ts";
import type { PaneBridge } from "../embed/bridge.ts";
import { EmbedPane } from "../embed/EmbedPane.tsx";
import { StartChatPrompt } from "../embed/StartChatPrompt.tsx";
import { type Losing, losingTo, RestoreDialog, Snapshots, useProjectCopies } from "./Snapshots.tsx";
import { defaultCompare, versionLabel } from "../pages/compare/model.ts";
import { deleteAlso, deleteKeyTarget, isPartDeleteKey, overlayOpen } from "../pages/assembly/partOps.ts";
import { PartDialogs } from "../pages/assembly/PartActions.tsx";
import { RpcCallError, type RpcLike } from "../state/rpc.ts";
import { openRef } from "../state/navigation.ts";
import { chatCovered } from "../state/slices/fabricate.ts";
import { type AppStore, useAppState } from "../state/store.ts";
import type { ViewId } from "@rw/contracts";
import { AgentCover, type AgentCoverSlot } from "./AgentCover.tsx";
import { AppShell, type ShellHandlers } from "./AppShell.tsx";
import { checkIssuesOf, type CheckPanelModel } from "./CheckIssuesPanel.tsx";
import { ErrorBoundary } from "./ErrorBoundary.tsx";
import type { CommandHandlers } from "./commands.ts";
import { shellModelFrom } from "./connect.ts";
import { TagVersionDialog } from "./TagVersionDialog.tsx";
import { isTopTab, PAGE_TABS, pageOf, type DesignTab, type TopTab, type ProjectMenuModel, type ShellHistoryStep, type ShellNavRow, type ShellProject } from "./model.ts";
import { isShut } from "../pages/parts/sketch/model.ts";
import { settleForHistory, undoKey, type HistoryMove } from "./undo.ts";
import { UnsavedPrompt } from "./useProjectActions.tsx";
import { ViewportToolbar, type ViewChip } from "./ViewportToolbar.tsx";

export interface ConnectedShellProps {
  store: AppStore;
  /** The connection (project list, Check model, Compare); actions that need it are inert without one. */
  client?: RpcLike | null;
  /** The page body for `page` (pages are separate steps). */
  renderPage?: (page: PageId) => ReactNode;
  /**
   * The Compare view (M2.7), shown in the workspace in place of the page
   * while `ui.compare` is set (the strip's Compare, `Show differences ›`).
   */
  renderCompare?: () => ReactNode;
  /** Page controls inside the viewport toolbar row. */
  toolbarControls?: (page: PageId) => ReactNode;
  /**
   * Page-owned shell slots (M1.50 Assembly, M1.51 Results): a whole toolbar
   * row replacing the default one, the body of the rail's navigation section
   * or the whole section, and rows below the history steps.
   */
  pageSlots?: (page: PageId) => PageSlots | null;
  now?: () => number;
  /** Also gets the embedded pane's bridge (the shell itself drives mentions, threads and providers through it, B12). */
  onPaneBridge?: (bridge: PaneBridge | null) => void;
  /** Show another open project; `AppRoot` owns which one is on screen. */
  onSwitchProject?: (projectId: string) => void;
  /** A shell action failed; given the window's banner rather than the pane's error line. */
  onError?: ((message: string) => void) | undefined;
  /** What writes said of files, for the window's banner. */
  onFileNotes?: ((notes: readonly string[]) => void) | undefined;
  /** Recents and the project commands; `AppRoot` owns both. */
  projectMenu?: ProjectMenuModel | undefined;
  /** Filled while mounted: the native menu commands that act on this project's shell. */
  commandsRef?: RefObject<CommandHandlers | null> | undefined;
  /** Header Help. */
  onOpenHelp?: (() => void) | undefined;
  /** Header Settings (R3.4); `AppRoot` owns the dialog. Without it the gear opens Lecturn's providers panel. */
  onOpenSettings?: (() => void) | undefined;
}

/** Shell slots a page may own; absent ones keep the shell defaults. */
export interface PageSlots {
  toolbar?: ReactNode;
  /** Body of the rail's navigation section (keeps the section head). */
  nav?: ReactNode;
  /** Add control in the rail's navigation section head, replacing the plain "+". */
  navAdd?: ReactNode;
  /** The whole rail navigation section (Results: Runs). */
  railNav?: ReactNode;
  /** Rows below the history steps, after any compare result (Results: run snapshots). */
  historyExtra?: ReactNode;
  /** The agent pane's RocketWright strip (`AgentExtras`; 02: Changed fields, thread history; 03: Run configurations; 05: Missing inputs). */
  agentExtra?: ReactNode;
  /** Footer pinned to the rail bottom (02: view chips). */
  railFooter?: ReactNode;
  /**
   * A panel over the agent pane (R7.4 Fabricate: Export parts). The chat stays
   * mounted under it as a snapshot; its close and Cancel go back to the page
   * Fabricate was opened from, and its header badges a pending approval.
   */
  agentCover?: AgentCoverSlot;
}

/**
 * Window event a page dispatches to open the history-strip Compare for two
 * versions (`step:<n>`; 02 "Compare revisions ›").
 */
export const COMPARE_EVENT = "rw:compare-versions";
export interface CompareEventDetail {
  a: string;
  b: string;
}

/** Pages with a viewport toolbar row (C§4.1, C§4.3). */
const TOOLBAR_PAGES: ReadonlySet<PageId> = new Set(["assembly", "configurations"]);

/** The pane body's hint before the embed mounts (no project yet); concept 06 has none. */
const HINTS: Record<PageId, string | null> = {
  assembly: "Select any part to ask about it.",
  components: "Select any part to ask about it.",
  configurations: "Select a configuration to ask about it.",
  parts: "Open a part to ask about it.",
  fabricate: null,
  results: "Select a run to ask about it.",
  liquid: "Select a component to ask about it.",
  "propulsion-sim": null,
};

const chipOf = (v: ViewId): ViewChip => (v[0]!.toUpperCase() + v.slice(1)) as ViewChip;

const sketching = (s: { ui: { page: PageId }; parts: { sketch: unknown } }): boolean => s.ui.page === "parts" && s.parts.sketch !== null;
const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

export function ConnectedShell({ store, client = null, renderPage, renderCompare, toolbarControls, pageSlots, now = Date.now, onPaneBridge, onSwitchProject, onError, onFileNotes, projectMenu, commandsRef, onOpenHelp, onOpenSettings }: ConnectedShellProps) {
  const s = useAppState(store, (x) => x);
  const [clock, setClock] = useState(now());
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [projects, setProjects] = useState<ShellProject[] | null>(null);
  const [projectsError, setProjectsError] = useState<string | null>(null);
  const [reverting, setReverting] = useState(false);
  /** The step the Tag dialog names, captured on open so later steps cannot change its target. */
  const [tagging, setTagging] = useState<string | null>(null);
  const [losing, setLosing] = useState<(Losing & { id: string }) | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [lastDesign, setLastDesign] = useState<DesignTab>("assembly");

  // The embed covers the agent pane's error line, so with a window to tell, failures go on its banner. A dropped socket has its own banner there.
  const fail = useCallback(
    (e: unknown) => {
      if (e instanceof RpcCallError && e.code === "closed") return;
      (onError ?? setError)(message(e));
    },
    [onError],
  );
  const { fileNotes } = s.ui;
  useEffect(() => {
    if (fileNotes.length === 0 || onFileNotes === undefined) return;
    onFileNotes(fileNotes);
    store.getState().ui.toldFileNotes();
  }, [store, fileNotes, onFileNotes]);
  useEffect(() => {
    const t = setInterval(() => setClock(now()), 30_000);
    return () => clearInterval(t);
  }, [now]);

  const page = s.ui.page;
  const connected = s.project.connection === "open";
  // B12: once Lecturn's list is in and the pane is up to be told (then on page changes only:
  // a deep-linked or guest-made thread is not switched away from when the list changes).
  const lecturnListed = s.chat.lecturn.threads !== null;
  const [bridge, setBridge] = useState<PaneBridge | null>(null);
  useEffect(() => {
    if (connected) ensurePageThread(store).catch(fail);
  }, [store, connected, page, lecturnListed, bridge, fail]);
  useEffect(() => {
    const local = PAGE_TABS[page].local;
    // The Design tab reopens the last Design page, but never a panel over the chat (Fabricate is not remembered, R7.4).
    if (local !== null && !chatCovered({ ui: { page } })) setLastDesign(local);
  }, [page]);

  // A page asks for a two-version Compare (02 "Compare revisions ›"): the
  // Compare view (M2.7) opens on those versions.
  useEffect(() => {
    const on = (e: Event) => {
      const d = (e as CustomEvent<CompareEventDetail>).detail;
      if (!d?.a || !d.b) return;
      store.getState().ui.setCompare({ old: d.a, new: d.b });
    };
    window.addEventListener(COMPARE_EVENT, on);
    return () => window.removeEventListener(COMPARE_EVENT, on);
  }, [store]);

  const model = useMemo(
    () => shellModelFrom(s, clock, { checking, ...(projects !== null ? { projects } : {}) }),
    [s, clock, checking, projects],
  );
  const { tab, local } = PAGE_TABS[page];
  const projectId = s.project.projectId;
  const slots = pageSlots?.(page) ?? null;
  const embedded = client !== null && projectId !== null;

  // B12: the rail lists Lecturn's threads while the embed is the pane; the
  // mounted pane's bridge drives threads, mentions, navigation, host context.
  useEffect(() => {
    store.getState().chat.setEmbedded(embedded);
  }, [store, embedded]);
  const paneCb = useRef(onPaneBridge);
  paneCb.current = onPaneBridge;
  const onBridge = useCallback(
    (b: PaneBridge | null) => {
      setPane(store, b);
      setBridge(b);
      paneCb.current?.(b);
    },
    [store],
  );
  useEffect(() => {
    if (bridge === null || client === null || projectId === null) return;
    return wirePane(store, client, projectId, bridge, { onError: fail });
  }, [store, client, projectId, bridge, fail]);
  const run = (p: Promise<unknown>) => void p.catch(fail);
  // Revert, undo, and redo are all `history_restore` (never a separate undo stack).
  const restore = (kind: HistoryMove, target: () => string | null) => {
    if (client === null || projectId === null || reverting) return;
    setReverting(true);
    run(
      settleForHistory(store, kind)
        .then(async (go) => {
          if (!go) return;
          const version = target();
          if (version === null) return;
          // The next click can come before the push that shows this one.
          store.getState().draft.noteLanded(await client.call("history.restore", { projectId, version }), true);
          store.getState().ui.setCompare(null);
        })
        .finally(() => setReverting(false)),
    );
  };
  const { copies, read: readCopies } = useProjectCopies(client, projectId, s.project.snapshot?.history.steps.at(-1)?.seq ?? null, s.project.snapshot?.sidecar?.state === "ready");
  /** `agreed`: the person was told which parts it deletes and which library files it replaces. The session asks agents that, and not a window. */
  const restoreCopy = (id: string, agreed = false): void => {
    if (client === null || projectId === null || reverting) return;
    setReverting(true);
    run(
      settleForHistory(store, "revert")
        .then(async (go) => {
          if (!go) return;
          const losing = agreed ? null : await losingTo(client, projectId, id);
          if (losing !== null && losing.parts.length + losing.library.length > 0) {
            setLosing({ id, ...losing });
            return;
          }
          store.getState().draft.noteLanded(await client.call("snapshot.restore", { projectId, id }), true);
          store.getState().ui.setCompare(null);
        })
        .finally(() => setReverting(false)),
    );
  };
  /** The target undo or redo move to now: the model rendered with the click can be a step behind what just settled. */
  const liveMove = (kind: "undo" | "redo") => (): string | null => shellModelFrom(store.getState(), now(), { checking: false }).undo?.[kind]?.id ?? null;

  const handlers: ShellHandlers = {
    onCheckModel: () => {
      if (client === null || projectId === null) return;
      setChecking(true);
      setCheckError(null);
      // Said in the panel that asked: this pane's error line is hidden behind the embed.
      void client
        .call("check.run", { projectId })
        .catch((e: unknown) => setCheckError(message(e)))
        .finally(() => setChecking(false));
    },
    onOpenProjects: () => {
      projectMenu?.onOpen();
      // Said in the menu that asked: this pane's error line is hidden behind the embed.
      client?.call("project.list", {}).then(
        (r) => {
          setProjects(r.projects.map((p) => ({ id: p.projectId, name: p.name })));
          setProjectsError(null);
        },
        (e: unknown) => setProjectsError(`Could not list the open projects: ${message(e)}`),
      );
    },
    onSwitchProject: (id) => onSwitchProject?.(id),
    // With the chat covered, a thread picked in the rail is shown: the panel gives way to it.
    onSelectThread: (id) => run(chatCovered(store.getState()) ? uncoverChat(store, id) : openThread(store, id)),
    onNewThread: () => run(chatCovered(store.getState()) ? uncoverChat(store).then(() => newPageThread(store)) : newPageThread(store)),
    onSelectNav: (row: ShellNavRow) => {
      if (row.ref === undefined) return;
      if (page === "results") {
        // A run row: select its latest run and open the run's thread (R6.9).
        const entry = s.project.snapshot?.runs.runs.find((r) => r.sim === row.id);
        const ref: RwRef = entry?.run_id ? `rw:run/${entry.run_id}` : row.ref;
        store.getState().selection.select([ref], "tree");
        run(openArtifactThread(store, row.ref, row.label));
      } else {
        store.getState().selection.select([row.ref], "tree");
      }
    },
    onToggleNav: (row) => (row.status ? store.getState().runs.toggleOverlay(row.id) : store.getState().ui.toggleHidden(row.id)),
    onOpenNavThread: (row) => {
      if (row.ref !== undefined) run(openArtifactThread(store, row.ref, row.label));
    },
    onSelectStep: (step: ShellHistoryStep) => {
      if (step.ref !== undefined) store.getState().selection.select([step.ref], "history");
    },
    onCompare: () => {
      if (model.history.length === 0) return;
      const ui = store.getState().ui;
      // The strip's Compare toggles the view: the selected step (or the one before the latest) against the latest.
      ui.setCompare(ui.compare !== null ? null : defaultCompare(s.project.snapshot, model.currentStepId));
    },
    onRevert: () => {
      const version = model.currentStepId;
      if (version === null || version === model.shownStepId) return;
      restore("revert", () => version);
    },
    ...(client !== null && projectId !== null ? { onTag: () => setTagging(model.currentStepId) } : {}),
    // Off while a panel covers the chat (deviation 19): the model must not change behind the panel's preview.
    // In an open sketch both are the drawing's own; one with nothing left to undo leaves the project alone.
    onUndo: () => {
      if (sketching(store.getState())) return void store.getState().parts.undoDraw();
      if (chatCovered(store.getState())) return;
      if (model.undo?.undo || store.getState().draft.ops.length > 0) restore("undo", liveMove("undo"));
    },
    onRedo: () => {
      if (sketching(store.getState())) return void store.getState().parts.redoDraw();
      if (chatCovered(store.getState())) return;
      if (model.undo?.redo) restore("redo", liveMove("redo"));
    },
    // W3.6: with the embed, the agent pane's own button shows Lecturn's providers panel in the pane.
    onOpenProviders: () => openProviders(store),
    onOpenSettings: onOpenSettings ?? (() => openProviders(store)),
    ...(onOpenHelp !== undefined ? { onOpenHelp } : {}),
  };
  const { sketch } = s.parts;
  const sketchUndo = !sketching(s) || sketch === null ? undefined : { undo: sketch.past.length > 0 && !isShut(sketch), redo: sketch.future.length > 0 && !isShut(sketch) };
  const goToTab = (t: TopTab) => run(navigatePage(store, pageOf(t, t === "design" ? lastDesign : null)));

  // Undo/redo shortcuts (text fields keep their own undo).
  const keys = useRef(handlers);
  keys.current = handlers;
  const toTab = useRef(goToTab);
  toTab.current = goToTab;
  useEffect(() => {
    if (commandsRef === undefined) return;
    const table: CommandHandlers = {
      "edit.undo": () => {
        if (!overlayOpen(document)) keys.current.onUndo?.();
      },
      "edit.redo": () => {
        if (!overlayOpen(document)) keys.current.onRedo?.();
      },
      "view.tab": ({ tab }) => {
        if (isTopTab(tab)) toTab.current(tab);
      },
    };
    commandsRef.current = table;
    return () => {
      if (commandsRef.current === table) commandsRef.current = null;
    };
  }, [commandsRef]);
  useEffect(() => {
    const on = (e: KeyboardEvent) => {
      // A control that handled the key already said so (the fin outline's Delete, for one).
      if (e.defaultPrevented) return;
      const k = undoKey(e);
      if (k !== null) {
        e.preventDefault();
        // A dialog owns the keyboard; the model must not change behind it.
        if (overlayOpen(document)) return;
        if (k === "undo") keys.current.onUndo?.();
        else keys.current.onRedo?.();
        return;
      }
      if (!isPartDeleteKey(e) || overlayOpen(document)) return;
      const state = store.getState();
      if (chatCovered(state)) return;
      const id = deleteKeyTarget(state);
      if (id === null) return;
      e.preventDefault();
      const also = deleteAlso(state, id);
      state.ui.setPartDialog(also.length > 0 ? { kind: "delete", id, also } : { kind: "delete", id });
    };
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, [store]);

  const snap = s.project.snapshot;
  const compareOpen = s.ui.compare !== null && renderCompare !== undefined;
  const checkIssues = useMemo(() => checkIssuesOf(snap?.check?.diagnostics ?? [], snap?.evaluated?.components ?? [], { engines: snap?.evaluated?.engines, configs: snap?.evaluated?.configs, sims: snap?.evaluated?.sims }), [snap?.check, snap?.evaluated]);
  const checkPanel: CheckPanelModel = {
    issues: checkIssues,
    checked: snap?.check != null,
    running: checking,
    error: checkError,
    onRunAgain: () => handlers.onCheckModel?.(),
    onGoTo: (ref) => {
      // The Compare view stands in for the page, so the target would be selected out of sight.
      store.getState().ui.setCompare(null);
      run(openRef(store, ref, "check"));
    },
  };

  // The pane's own "no threads" line is Lecturn's, and offers nothing to do.
  const startChat = showStartChat(s) ? <StartChatPrompt start={s.chat.lecturn.threadStart} onStart={() => run(newPageThread(store))} /> : null;
  const agentExtras = startChat === null ? slots?.agentExtra : (
    <>
      {startChat}
      {slots?.agentExtra}
    </>
  );
  const coverSlot = slots?.agentCover;
  const approval = coverSlot === undefined ? null : awaitingApproval(s);
  const cover =
    coverSlot === undefined ? undefined : (
      <AgentCover
        {...coverSlot}
        approval={approval}
        onOpenApproval={() => {
          if (approval !== null) run(uncoverChat(store, approval.id));
        }}
        onClose={() => run(uncoverChat(store))}
      />
    );
  const embed = embedded ? <EmbedPane key={projectId} projectId={projectId} client={client} onBridge={onBridge} /> : undefined;
  // Without an embed (no project yet): the page's hint, or what went wrong.
  const hint = error ?? (slots?.agentExtra !== undefined ? null : HINTS[page]);
  const agent = hint === null ? null : (
    <p className="rw-agent__hint" data-testid={error !== null ? "agent.error" : "agent.hint"}>
      {hint}
    </p>
  );

  const toolbar = compareOpen ? undefined : slots?.toolbar !== undefined ? slots.toolbar : TOOLBAR_PAGES.has(page) ? (
    <ViewportToolbar view={chipOf(s.ui.view)} units={s.ui.units} onViewChange={(v) => s.ui.setView({ view: v.toLowerCase() as ViewId })}>
      {toolbarControls?.(page)}
    </ViewportToolbar>
  ) : undefined;

  return (
    <AppShell
      model={model}
      activeTab={tab}
      activeLocalTab={local}
      onTabChange={goToTab}
      onLocalTabChange={(id) => run(navigatePage(store, id as PageId))}
      handlers={handlers}
      checkPanel={checkPanel}
      projectMenu={projectMenu === undefined || projectsError === null ? projectMenu : { ...projectMenu, errors: [...projectMenu.errors, projectsError] }}
      agent={agent}
      agentEmbed={embed}
      agentExtras={agentExtras}
      agentCover={cover}
      undoLocked={cover !== undefined}
      sketchUndo={sketchUndo}
      compareOpen={compareOpen}
      reverting={reverting}
      tagLabel={model.currentStepId !== null ? `Tag ${versionLabel(model.currentStepId, snap)}…` : null}
      revertLabel={model.currentStepId !== null && model.currentStepId !== model.shownStepId ? `Revert to ${versionLabel(model.currentStepId, snap)}` : null}
      headStepId={model.headStepId}
      historyExtra={slots?.historyExtra}
      snapshots={<Snapshots copies={copies} steps={model.history} busy={reverting} onOpen={readCopies} onRestore={restoreCopy} />}
      {...(toolbar ? { toolbar } : {})}
      {...(slots?.nav !== undefined ? { navBody: slots.nav } : {})}
      {...(slots?.navAdd !== undefined ? { navAdd: slots.navAdd } : {})}
      {...(slots?.railNav !== undefined ? { railNav: slots.railNav } : {})}
      {...(slots?.railFooter !== undefined ? { railFooter: slots.railFooter } : {})}
      page={page}
      partsWorkspace={s.ui.partsWorkspace}
    >
      <ErrorBoundary key={compareOpen ? "compare" : page}>{compareOpen ? renderCompare() : renderPage?.(page)}</ErrorBoundary>
      <PartDialogs store={store} />
      {s.ui.leaving !== null && <UnsavedPrompt question={{ problems: s.ui.leaving.problems, answer: (leave) => store.getState().ui.answerLeave(leave) }} />}
      {losing !== null && (
        <RestoreDialog
          parts={losing.parts}
          library={losing.library}
          onRestore={() => {
            setLosing(null);
            restoreCopy(losing.id, true);
          }}
          onClose={() => setLosing(null)}
        />
      )}
      {tagging !== null && client !== null && projectId !== null && (
        <TagVersionDialog versionLabel={versionLabel(tagging, snap)} onTag={(name) => client.call("history.tag", { projectId, name, version: tagging })} onClose={() => setTagging(null)} />
      )}
    </AppShell>
  );
}

export { RunComparePanel, runDelta } from "../pages/compare/RunComparePanel.tsx";
