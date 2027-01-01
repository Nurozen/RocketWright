/**
 * Design > Parts (concept: the custom-part workspace): a tab for each part,
 * the open part in the middle, its features and parameters in the left rail.
 *
 * What can be done with the part is in the shell's toolbar row
 * (`PartsToolbar`); picking and measuring are the view's.
 */
import { useState, type ReactNode, type RefObject } from "react";
import type { PageSlots } from "../../shell/ConnectedShell.tsx";
import { Icon } from "../../shell/Icon.tsx";
import { Strip } from "../../ui/Strip.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { MenuButton, type MenuEntry } from "../../ui/Menu.tsx";
import { AgentSteps } from "./AgentSteps.tsx";
import { BodiesDialog, type PickStep } from "./BodiesDialog.tsx";
import { exportPart } from "./exportPart.ts";
import { DeletePartDialog, NamePartDialog } from "./PartDialogs.tsx";
import { newPartName, unbuilt } from "./model.ts";
import { PartsRail } from "./PartsRail.tsx";
import { PartsToolbar } from "./PartsToolbar.tsx";
import { PartView } from "./PartView.tsx";
import { SketchBar } from "./sketch/SketchBar.tsx";
import { PICK_FILTERS, usePartsUi, type PartsUi } from "./partsUi.ts";
import { usePartsSync } from "./usePartsSync.ts";
import type { PickFilter } from "../../viewport/topoPick.ts";
import "./parts.css";
import "./sketch/sketch.css";

export function partsSlots(store: AppStore, ui: PartsUi, httpBase: string, meshDeps: KernelMeshDeps, pickStep: PickStep | null = null): PageSlots & { content: ReactNode } {
  return {
    railNav: <PartsRail store={store} ui={ui} />,
    toolbar: <PartsToolbar store={store} ui={ui} />,
    agentExtra: <AgentSteps store={store} ui={ui} />,
    content: <PartsWorkspace store={store} ui={ui} httpBase={httpBase} meshDeps={meshDeps} pickStep={pickStep} />,
  };
}

type Dialog = { kind: "new" | "bodies" } | { kind: "rename" | "delete"; id: string } | null;

export function PartsWorkspace({ store, ui, httpBase, meshDeps, pickStep = null }: { store: AppStore; ui: PartsUi; httpBase: string; meshDeps: KernelMeshDeps; pickStep?: PickStep | null }) {
  usePartsSync(store);
  const parts = useAppState(store, (s) => s.parts);
  const projectId = useAppState(store, (s) => s.project.projectId);
  const { section, filter, box } = usePartsUi(ui);
  const [dialog, setDialog] = useState<Dialog>(null);
  const list = parts.list;
  const entry = list?.find((p) => p.id === parts.open) ?? null;
  const target = dialog !== null && "id" in dialog ? (list?.find((p) => p.id === dialog.id) ?? null) : null;

  /** What was begun on a part and left. */
  const draftOf = (id: string): string | undefined => parts.drafts[id]?.dialog.name ?? parts.sketches[id]?.name;

  const menu = (id: string): MenuEntry[] => [
    { id: "rename", label: "Rename…", icon: <Icon name="pencil" size={16} />, disabled: parts.busy, onSelect: () => setDialog({ kind: "rename", id }) },
    { id: "duplicate", label: "Duplicate", icon: <Icon name="copy" size={16} />, disabled: parts.busy, onSelect: () => void store.getState().parts.duplicate(id) },
    { id: "export", testId: "export", label: "Export…", icon: <Icon name="file" size={16} />, onSelect: () => exportPart(store, id) },
    { kind: "divider", id: "d" },
    { id: "delete", label: "Delete…", icon: <Icon name="trash" size={16} />, danger: true, disabled: parts.busy, onSelect: () => setDialog({ kind: "delete", id }) },
  ];
  const newPart = () => {
    store.getState().parts.dismissProblem();
    setDialog({ kind: "new" });
  };

  return (
    <div className="rw-part-docs" data-testid="parts" data-open={parts.open ?? ""} data-busy={parts.busy ? "true" : undefined}>
      {list !== null && list.length > 0 && (
        <div className="rw-part-docs__bar">
          <Strip className="rw-part-docs__strip" names={["Parts before", "Parts after"]} current='[data-open="true"]' on={[parts.open, list?.length]}>
            {(row) => (
              <div ref={row as RefObject<HTMLDivElement | null>} className="rw-part-docs__tabs" role="tablist" aria-label="Parts" data-testid="parts.tabs">
                {list.map((p) => (
                  <span key={p.id} className="rw-part-docs__tab" data-open={p.id === parts.open ? "true" : undefined}>
                    <button
                      type="button"
                      role="tab"
                      className="rw-part-docs__tab-name"
                      data-testid="parts.tab"
                      data-part={p.id}
                      data-state={p.state}
                      aria-selected={p.id === parts.open}
                      title={p.name}
                      onClick={() => store.getState().parts.show(p.id)}
                    >
                      {unbuilt(p.state) ? <Icon name="spinner" size={14} className="rw-spin" label="Building" /> : p.state !== "current" ? <Icon name="alert" size={14} className="rw-part-docs__tab-alert" label="Needs attention" /> : null}
                      <span className="rw-part-docs__tab-text">{p.name}</span>
                      {draftOf(p.id) !== undefined && <span className="rw-part-docs__tab-draft" data-testid="parts.tab.draft" role="img" aria-label="Unsaved feature" title={`${draftOf(p.id)} is not saved yet`} />}
                    </button>
                    {p.id === parts.open && (
                      <MenuButton testId="parts.menu" label={`${p.name}: actions`} className="rw-icon-button rw-part-docs__tab-menu" items={menu(p.id)}>
                        <Icon name="more" size={16} />
                      </MenuButton>
                    )}
                  </span>
                ))}
              </div>
            )}
          </Strip>
          <button type="button" className="rw-icon-button" data-testid="parts.new" aria-label="New part" title="New part" disabled={parts.busy} onClick={newPart}>
            <Icon name={parts.busy ? "spinner" : "plus"} size={18} className={parts.busy ? "rw-spin" : undefined} />
          </button>
          <button type="button" className="rw-icon-button" data-testid="parts.bodies" aria-label="STEP bodies" title="STEP bodies: bring in a solid from another CAD program" disabled={parts.busy} onClick={() => setDialog({ kind: "bodies" })}>
            <Icon name="sk-import" size={18} />
          </button>
          <span className="rw-part-docs__pick">
            <span className="rw-select rw-select--native">
              <select data-testid="parts.filter" aria-label="What can be picked" title="What can be picked" disabled={parts.sketch !== null} value={filter} onChange={(e) => ui.setFilter(e.currentTarget.value as PickFilter)}>
                {PICK_FILTERS.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.label}
                  </option>
                ))}
              </select>
              <Icon name="chevron-down" size={14} />
            </span>
            <button type="button" className="rw-icon-button" data-testid="parts.box-select" aria-label="Box select" title="Box select: drag right for what is inside, left for what is touched (B, or hold Shift)" aria-pressed={box} disabled={parts.sketch !== null} onClick={() => ui.setBox(!box)}>
              <Icon name="box-select" size={18} />
            </button>
          </span>
          <button type="button" role="switch" className="rw-switch rw-part-docs__section" data-testid="parts.section" aria-checked={section.on} disabled={parts.sketch !== null} onClick={() => ui.setSection({ on: !section.on })}>
            <span className="rw-switch__track" aria-hidden>
              <span className="rw-switch__thumb" />
            </span>
            Section
          </button>
        </div>
      )}
      {parts.problem !== null && dialog === null && (
        <Banner tone="danger" testId="parts.problem" className="rw-part-docs__banner" onDismiss={() => store.getState().parts.dismissProblem()}>
          <strong>{parts.problem.title}.</strong> <DiagnosticText text={parts.problem.messages.join(" ")} />
          {parts.problem.force !== undefined && (
            <button type="button" className="rw-part-link rw-part-docs__force" data-testid="parts.problem.force" onClick={() => void store.getState().parts.change(parts.problem!.force!.title, parts.problem!.force!.ops, parts.problem!.force!.label, true)}>
              Do it all the same
            </button>
          )}
          {parts.problem.hint !== null && <span className="rw-part-docs__hint"> <DiagnosticText text={parts.problem.hint} /></span>}
        </Banner>
      )}
      <SketchBar store={store} ui={ui} doc={parts.doc?.part === parts.open ? parts.doc : null} />
      <div className="rw-part-docs__body">
        {parts.listError !== null && list === null ? (
          <div className="rw-parts-empty" data-testid="parts.error" role="alert">
            <p className="rw-parts-empty__title">The project's parts could not be read</p>
            <p className="rw-parts-empty__hint">{parts.listError}</p>
          </div>
        ) : list === null ? (
          <p className="rw-part-docs__wait" role="status">
            <Icon name="spinner" size={18} className="rw-spin" />
            Reading the parts…
          </p>
        ) : entry === null || projectId === null ? (
          <div className="rw-parts-empty" data-testid="parts.empty">
            <Icon name="part" size={36} />
            <p className="rw-parts-empty__title">No custom parts yet</p>
            <p className="rw-parts-empty__hint">Make a part of your own for what the standard components do not cover: a sled, a bracket, a carrier.</p>
            <button type="button" className="rw-button rw-button--primary" data-testid="parts.new-first" disabled={parts.busy} onClick={newPart}>
              <Icon name="plus" size={18} />
              New part
            </button>
          </div>
        ) : (
          <PartView store={store} httpBase={httpBase} projectId={projectId} entry={entry} doc={parts.doc?.part === entry.id ? parts.doc : null} docError={parts.docError} ui={ui} meshDeps={meshDeps} />
        )}
      </div>
      {dialog?.kind === "new" && <NamePartDialog store={store} title="New part" action="Create" initial={newPartName((list ?? []).map((p) => p.name))} submit={(name) => store.getState().parts.create(name)} onClose={() => setDialog(null)} />}
      {dialog?.kind === "bodies" && <BodiesDialog store={store} pick={pickStep} onClose={() => setDialog(null)} />}
      {dialog?.kind === "rename" && target !== null && <NamePartDialog store={store} title="Rename part" action="Rename" initial={target.name} submit={(name) => store.getState().parts.rename(target.id, name)} onClose={() => setDialog(null)} />}
      {dialog?.kind === "delete" && target !== null && <DeletePartDialog store={store} part={target} onClose={() => setDialog(null)} />}
    </div>
  );
}
