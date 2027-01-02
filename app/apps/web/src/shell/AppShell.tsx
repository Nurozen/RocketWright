/**
 * App shell (M1.19, M1.49; concepts.md §2-3): a five-region grid sized by the
 * layout tokens in `@rw/ui/tokens.css`. Header across the top; left rail and
 * workspace above an optional viewport toolbar and the history strip; the
 * agent pane at full height on the right. Every region carries the
 * `data-rw-region` the bar measures (tests/bar/regions.json). Presentational:
 * `ConnectedShell` feeds it from the store; `ShellApp` from a static model.
 */
import type { ReactNode } from "react";
import type { CheckPanelModel } from "./CheckIssuesPanel.tsx";
import type { ProjectMenuModel, ShellNavRow, ShellHistoryStep } from "./model.ts";
import { AgentPane } from "./AgentPane.tsx";
import { Header } from "./Header.tsx";
import { HistoryStrip } from "./HistoryStrip.tsx";
import { LeftRail } from "./LeftRail.tsx";
import { designTabs, TOP_TABS, type ShellModel, type TopTab } from "./model.ts";
import { Workspace } from "./Workspace.tsx";

/** Shell callbacks (all optional; the static shell passes none). */
export interface ShellHandlers {
  onCheckModel?: () => void;
  onOpenProjects?: () => void;
  onSwitchProject?: (projectId: string) => void;
  onSelectThread?: (id: string) => void;
  onNewThread?: () => void;
  onSelectNav?: (row: ShellNavRow) => void;
  onToggleNav?: (row: ShellNavRow) => void;
  onOpenNavThread?: (row: ShellNavRow) => void;
  onSelectStep?: (step: ShellHistoryStep) => void;
  onCompare?: () => void;
  /** The strip menu's `Revert to Step NN` (history_restore of the selected step). */
  onRevert?: () => void;
  /** The strip menu's `Tag Step NN…`: asks for a revision name (history_tag). */
  onTag?: () => void;
  /** Header undo/redo (history_restore of the step before/after the shown one). */
  onUndo?: () => void;
  onRedo?: () => void;
  /** Header Settings: RocketWright's own dialog (R3.4). */
  onOpenSettings?: () => void;
  /** The agent pane's Agent settings button (B12: `lecturn/providers.open` with the embed). */
  onOpenProviders?: () => void;
  /** Header Help (the same quick start as the native Help menu). */
  onOpenHelp?: () => void;
}

export interface AppShellProps {
  model: ShellModel;
  activeTab: TopTab;
  activeLocalTab?: string | null;
  onTabChange?: (tab: TopTab) => void;
  onLocalTabChange?: (id: string) => void;
  handlers?: ShellHandlers;
  /** The header's project menu (the live window; the static shell has none). */
  projectMenu?: ProjectMenuModel | undefined;
  /** Page content inside the workspace. */
  children?: ReactNode;
  /** Row between the workspace and the history strip (the viewport toolbar). */
  toolbar?: ReactNode;
  /** The agent pane's body without an embed (the static placeholder, a hint or an error). */
  agent?: ReactNode;
  /** The Lecturn embed's reserved rect (B10); when set, the pane shows it. */
  agentEmbed?: ReactNode;
  /** Page controls in the pane's RocketWright strip (`AgentExtras`). */
  agentExtras?: ReactNode;
  /** A page's panel over the agent pane (`AgentCover`, R7.4); the chat stays mounted under it. */
  agentCover?: ReactNode;
  /** The header's undo and redo are off (a panel covers the chat, deviation 19). */
  undoLocked?: boolean;
  /** Undo and redo of the open sketch, in place of the history's. */
  sketchUndo?: { undo: boolean; redo: boolean } | undefined;
  /** What the last check found (R2.6). */
  checkPanel?: CheckPanelModel | undefined;
  /** Rows below the history steps (compare result, run snapshots). */
  historyExtra?: ReactNode;
  /** The project's copies, beside the history's Compare. */
  snapshots?: ReactNode;
  comparing?: boolean;
  /** The Compare view is open (the strip's Compare shows pressed). */
  compareOpen?: boolean;
  /** `Revert to Step 02` in the strip menu (null: nothing to revert to). */
  revertLabel?: string | null;
  reverting?: boolean;
  /** `Tag Step 02…` in the strip menu (null: no step to tag). */
  tagLabel?: string | null;
  headStepId?: string | null;
  /** Page-owned body of the rail's navigation section (the 01 Components tree). */
  navBody?: ReactNode;
  /** Page-owned add control in the rail's navigation section head (the Components "+"). */
  navAdd?: ReactNode;
  /** Page-owned left rail section replacing `model.nav` (Results: Runs). */
  railNav?: ReactNode;
  /** Page-owned rail footer (02: view chips). */
  railFooter?: ReactNode;
  /** State page id, exposed as `data-page` for page-specific shell sizing. */
  page?: string;
  /** Show the Parts tab under Design (a setting, on as shipped). */
  partsWorkspace?: boolean;
}

export function AppShell({
  model,
  activeTab,
  activeLocalTab,
  onTabChange,
  onLocalTabChange,
  handlers = {},
  projectMenu,
  checkPanel,
  children,
  toolbar,
  agent,
  agentEmbed,
  agentExtras,
  agentCover,
  undoLocked = false,
  sketchUndo,
  historyExtra,
  snapshots,
  comparing = false,
  compareOpen = false,
  revertLabel = null,
  reverting = false,
  tagLabel = null,
  headStepId = null,
  navBody,
  navAdd,
  railNav,
  railFooter,
  page,
  partsWorkspace = true,
}: AppShellProps) {
  const thread = model.threads.find((t) => t.id === model.selectedThreadId);
  const tabLabel = TOP_TABS.find((t) => t.id === activeTab)?.label ?? "";
  const h = handlers;
  return (
    <div className="rw-shell" data-testid="app-shell" data-tab={activeTab} data-page={page} data-has-toolbar={toolbar ? "true" : "false"}>
      <Header
        projectName={model.projectName}
        saveState={model.saveState}
        saveTone={model.saveTone ?? "muted"}
        activeTab={activeTab}
        check={model.check}
        projects={model.projects ?? []}
        projectId={model.projectId ?? null}
        projectMenu={projectMenu}
        checkPanel={checkPanel}
        {...(onTabChange ? { onTabChange } : {})}
        {...(h.onCheckModel ? { onCheckModel: h.onCheckModel } : {})}
        {...(h.onOpenProjects ? { onOpenProjects: h.onOpenProjects } : {})}
        {...(h.onSwitchProject ? { onSwitchProject: h.onSwitchProject } : {})}
        {...(model.undo !== undefined ? { undo: model.undo, undoBusy: reverting || undoLocked } : {})}
        sketchUndo={sketchUndo}
        {...(h.onUndo ? { onUndo: h.onUndo } : {})}
        {...(h.onRedo ? { onRedo: h.onRedo } : {})}
        {...(h.onOpenSettings ? { onOpenSettings: h.onOpenSettings } : {})}
        {...(h.onOpenHelp ? { onOpenHelp: h.onOpenHelp } : {})}
      />
      <LeftRail
        threads={model.threads}
        threadStart={model.threadStart}
        selectedThreadId={model.selectedThreadId}
        nav={model.nav}
        selectedNavId={model.selectedNavId}
        {...(h.onSelectThread ? { onSelectThread: h.onSelectThread } : {})}
        {...(h.onNewThread ? { onNewThread: h.onNewThread } : {})}
        {...(h.onSelectNav ? { onSelectNav: h.onSelectNav } : {})}
        {...(h.onToggleNav ? { onToggleNav: h.onToggleNav } : {})}
        {...(h.onOpenNavThread ? { onOpenNavThread: h.onOpenNavThread } : {})}
        {...(navBody !== undefined ? { navBody } : {})}
        {...(navAdd !== undefined ? { navAdd } : {})}
        {...(railNav ? { navSlot: railNav } : {})}
        {...(railFooter !== undefined ? { footer: railFooter } : {})}
      />
      <Workspace
        {...(activeTab === "design" ? { localTabs: designTabs(partsWorkspace, activeLocalTab), activeLocalTab: activeLocalTab ?? "assembly" } : {})}
        {...(onLocalTabChange ? { onLocalTabChange } : {})}
      >
        {children}
      </Workspace>
      {toolbar}
      <HistoryStrip
        steps={model.history}
        currentStepId={model.currentStepId}
        headStepId={headStepId}
        comparing={comparing}
        compareOpen={compareOpen}
        revertLabel={revertLabel}
        reverting={reverting}
        tagLabel={tagLabel}
        snapshots={snapshots}
        {...(h.onTag ? { onTag: h.onTag } : {})}
        {...(h.onSelectStep ? { onSelectStep: h.onSelectStep } : {})}
        {...(h.onCompare ? { onCompare: h.onCompare } : {})}
        {...(h.onRevert ? { onRevert: h.onRevert } : {})}
      >
        {historyExtra}
      </HistoryStrip>
      <AgentPane
        title={thread?.title ?? tabLabel}
        provenance={model.provenance ?? null}
        embed={agentEmbed}
        extras={agentExtras}
        cover={agentCover}
        {...(h.onOpenProviders ? { onOpenSettings: h.onOpenProviders } : {})}
      >
        {agent}
      </AgentPane>
    </div>
  );
}
