/**
 * The Export parts panel over the agent pane (R7.4, mockups 04-08), and the
 * Export result that replaces it once files are written (mockup 09).
 *
 * Top to bottom: Components (chips from the tree selection, editable),
 * Include children, Merge into one solid, Fin instances; Format as cards,
 * each disabled with the sidecar's reason when this selection or build
 * cannot take it; Placement, Tolerance, tab slots; a collapsed Advanced
 * group; then the summary. Every value a control shows before the person
 * sets it, and every number in the summary, is the dry run's (`ExportOut`).
 */
import { useId, useState, type ReactNode } from "react";
import type { ExportFileRequest, ExportFileResult } from "@rw/contracts";
import { iconFor } from "../assembly/ComponentTree.tsx";
import { PartThumb } from "../../render/PartThumb.tsx";
import { thumbKey } from "../../render/thumbnails.ts";
import { useCloseCover } from "../../shell/AgentCover.tsx";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { Chip, ChipBox } from "../../ui/Chip.tsx";
import { MenuButton } from "../../ui/Menu.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import {
  componentIndex,
  exportFileRequest,
  fileNamesOf,
  fileRows,
  fmtMm,
  formatCards,
  formatLabel,
  formatReasons,
  holdsFins,
  idsIn,
  mmText,
  nameOf,
  partRequest,
  primaryAction,
  resultCounts,
  settingsLines,
  skippedParts,
  subjectOf,
  warningsOf,
  warningTitle,
  PICK_PARTS,
  type ExportOut,
  type PanelOptions,
  type PartFormat,
} from "./model.ts";
import "./fabricate.css";

/** Writes a part export: the save dialog, then the sidecar, under the window's one action lock. Null when refused or failed (the window's banner says why). */
export type ExportParts = (request: ExportFileRequest) => Promise<ExportFileResult | null>;

// ---- small controls --------------------------------------------------------

function Section({ title, children, testId }: { title?: string; children: ReactNode; testId?: string }) {
  const id = useId();
  return (
    <section className="rw-fab-panel__section" aria-labelledby={title === undefined ? undefined : id} data-testid={testId}>
      {title !== undefined && (
        <h3 id={id} className="rw-fab-panel__heading">
          {title}
        </h3>
      )}
      {children}
    </section>
  );
}

function Check({ label, checked, onChange, testId, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; testId: string; disabled?: boolean }) {
  return (
    <label className="rw-fab-check">
      <input type="checkbox" data-testid={testId} checked={checked} disabled={disabled} onChange={(e) => onChange(e.currentTarget.checked)} />
      <span>{label}</span>
    </label>
  );
}

/** A length in millimetres: shows the person's value, else the sidecar's; Enter or leaving the field sets it, and an empty field goes back to the default. */
function MmField({ label, value, fallback, onCommit, testId, ariaLabel }: { label?: string; value: string | null; fallback: string; onCommit: (v: string | null) => void; testId: string; ariaLabel?: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? value ?? fallback;
  const commit = () => {
    if (draft === null) return;
    const t = draft.trim();
    setDraft(null);
    onCommit(t === "" ? null : t);
  };
  const input = (
    <span className="rw-fab-mm">
      <input
        className="rw-fab-mm__input"
        data-testid={testId}
        inputMode="decimal"
        aria-label={ariaLabel ?? label}
        value={shown}
        onChange={(e) => setDraft(e.currentTarget.value)}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
          if (e.key === "Escape") setDraft(null);
        }}
      />
      <span className="rw-fab-mm__unit" aria-hidden>
        mm
      </span>
    </span>
  );
  if (label === undefined) return input;
  return (
    <label className="rw-fab-row">
      <span className="rw-fab-row__label">{label}</span>
      {input}
    </label>
  );
}

function Segmented<T extends string>({ value, options, onChange, label, testId }: { value: T | null; options: readonly { value: T; label: string }[]; onChange: (v: T) => void; label: string; testId: string }) {
  return (
    <div className="rw-fab-seg" role="group" aria-label={label} data-testid={testId} data-value={value ?? undefined}>
      {options.map((o) => (
        <button key={o.value} type="button" className="rw-fab-seg__button" data-testid={`${testId}.${o.value}`} aria-pressed={o.value === value} onClick={() => onChange(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

// ---- the options -----------------------------------------------------------

function ComponentsField({ store }: { store: AppStore }) {
  const components = useAppState(store, (s) => s.fabricate.components);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const thumbs = useAppState(store, (s) => s.thumbs.urls);
  const index = componentIndex(evaluated);
  const f = store.getState().fabricate;
  const chosen = new Set(components);
  const toggle = (id: string) => store.getState().fabricate.setComponents(chosen.has(id) ? components.filter((c) => c !== id) : [...components, id]);
  return (
    <ChipBox
      label="Components"
      testId="fabricate.components"
      count={components.length}
      empty={PICK_PARTS}
      trailing={
        <MenuButton
          testId="fabricate.components.add"
          label="Choose components"
          className="rw-icon-button"
          align="right"
          items={(evaluated ?? []).map((c) => ({ id: c.id, label: c.name, checked: chosen.has(c.id), onSelect: () => toggle(c.id) }))}
        >
          <Icon name="chevron-down" size={18} />
        </MenuButton>
      }
    >
      {components.map((id) => {
        const c = index.get(id);
        const leading = c === undefined ? undefined : <PartThumb url={thumbs[thumbKey(id)]} icon={iconFor(c)} size={24} width={18} testId="fabricate.chip.thumb" />;
        return <Chip key={id} id={id} testId="fabricate.chip" label={nameOf(index, id)} leading={leading} onRemove={() => f.setComponents(components.filter((x) => x !== id))} />;
      })}
    </ChipBox>
  );
}

function FormatList({ format, out, onChange }: { format: PartFormat; out: ExportOut | null; onChange: (f: PartFormat) => void }) {
  const cards = formatCards(out);
  const reasons = formatReasons(cards);
  const reasonIds = new Map(reasons.flatMap((r, i) => r.formats.map((f) => [f, `rw-fab-format-reason-${i}`] as const)));
  return (
    <>
      <div className="rw-fab-formats" role="radiogroup" aria-label="Format" data-testid="fabricate.format" data-value={format}>
        {cards.map((c) => {
          const checked = c.format === format;
          return (
            <button
              key={c.format}
              type="button"
              role="radio"
              className="rw-fab-format"
              data-testid={`fabricate.format.${c.format}`}
              data-state={c.writable ? "enabled" : "disabled"}
              aria-checked={checked}
              aria-disabled={!c.writable || undefined}
              aria-describedby={reasonIds.get(c.format)}
              title={c.reason ?? undefined}
              onClick={() => {
                if (c.writable) onChange(c.format);
              }}
            >
              <span className="rw-fab-format__label">{c.label}</span>
              <span className="rw-fab-format__description">{c.description}</span>
              {checked && <Icon name="check-circle" size={18} />}
            </button>
          );
        })}
      </div>
      {reasons.map((r, i) => (
        <p key={r.reason} id={`rw-fab-format-reason-${i}`} className="rw-fab-note" data-testid={r.formats.map((f) => `fabricate.format.${f}.reason`).join(" ")}>
          <Icon name="info" size={16} />
          {r.reason.endsWith(".") ? r.reason : `${r.reason}.`}
        </p>
      ))}
    </>
  );
}

/** The skipped line's icon: the part's own when one part is skipped (the parachute's canopy, as mockup 07), else an info mark. */
function skippedIcon(index: ReturnType<typeof componentIndex>, skipped: readonly { id: string }[]): ReactNode {
  const c = skipped.length === 1 ? index.get(skipped[0]!.id) : undefined;
  return <Icon name={c === undefined ? "info" : iconFor(c)} size={18} />;
}

function Summary({ store }: { store: AppStore }) {
  const components = useAppState(store, (s) => s.fabricate.components.length);
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const format = useAppState(store, (s) => s.fabricate.panel.format);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const index = componentIndex(evaluated);
  const out = dry.out;
  const warnings = warningsOf(out);
  const skipped = skippedParts(out, index);
  const state = components === 0 ? "idle" : dry.status === "error" ? "error" : dry.status !== "ready" ? "computing" : warnings.length > 0 ? "warning" : "ready";
  const files = out === null ? 0 : fileNamesOf(out).length;
  const solids = out?.solids ?? [];
  let body: ReactNode;
  if (components === 0) body = <p className="rw-fab-note">{PICK_PARTS}</p>;
  else if (dry.status === "error")
    body = (
      <div className="rw-fab-line" data-tone="danger">
        <Icon name="error-circle" size={18} />
        <span>
          <DiagnosticText text={dry.error ?? "This export cannot be written."} />
        </span>
      </div>
    );
  else if (out === null)
    body = (
      <div className="rw-fab-line">
        <Icon name="spinner" size={18} className="rw-spin" />
        <span>Working out what will be written…</span>
      </div>
    );
  else {
    const rows = files <= 3 ? fileRows(out, index, false) : [];
    body = (
      <>
        <div className="rw-fab-line" data-tone={warnings.length > 0 ? "warning" : "success"}>
          <Icon name={warnings.length > 0 ? "alert" : "check-circle"} size={18} />
          <span>
            {files === 1 ? "1 file" : `${files} files`} · {solids.length === 1 ? "1 solid" : `${solids.length} solids`} ready
          </span>
        </div>
        {rows.map((r) => {
          const solid = solids.find((s) => r.file.startsWith(`${s.name}.`)) ?? solids.find((s) => s.component_ids[0] === r.componentId);
          return (
            <div key={r.key} className="rw-fab-filecard" data-testid="fabricate.summary.file" data-file={r.file}>
              <div className="rw-fab-filecard__name">{r.file}</div>
              <div className="rw-fab-filecard__sub">
                {r.label}
                {r.parts !== null && ` · ${r.parts === 1 ? "1 connected solid" : `${r.parts} loose parts`}`}
              </div>
              <dl className="rw-fab-kv">
                <dt>Size (X × Y × Z)</dt>
                <dd>{r.size === null ? "—" : `${r.size} mm`}</dd>
                <dt>Volume</dt>
                <dd>{r.volume === null ? "—" : `${r.volume} mm³`}</dd>
                {solid?.faces != null && (
                  <>
                    <dt>Faces</dt>
                    <dd>
                      {solid.faces}
                      {Object.keys(solid.faces_by_surface ?? {}).length > 0 &&
                        ` · ${Object.entries(solid.faces_by_surface ?? {})
                          .map(([k, v]) => `${v} ${k}`)
                          .join(", ")}`}
                    </dd>
                  </>
                )}
              </dl>
            </div>
          );
        })}
        {warnings.map((d, i) => (
          <div key={`${d.code}-${i}`} className="rw-fab-line" data-tone="warning" title={d.message}>
            <Icon name="alert" size={18} />
            <span>
              {warnings.length === 1 ? "1 warning" : `Warning ${i + 1}`} · {warningTitle(d.code)}
            </span>
          </div>
        ))}
        {skipped.length > 0 && (
          <>
            <div className="rw-fab-line" data-testid="fabricate.summary.skipped">
              {skippedIcon(index, skipped)}
              <span>
                {skipped.length} skipped · {skipped.map((s) => s.name).join(", ")}
              </span>
            </div>
            {skipped.map((s) => s.reason !== null && <p key={s.id} className="rw-fab-note rw-fab-note--indent">{s.reason}</p>)}
          </>
        )}
      </>
    );
  }
  return (
    <section className="rw-fab-panel__section rw-fab-summary" aria-label="Summary" data-testid="fabricate.summary" data-state={state} data-files={files} data-skipped={skipped.length} data-format={format}>
      <h3 className="rw-fab-panel__heading">{files === 1 && dry.status === "ready" ? "Export preview" : "Summary"}</h3>
      {body}
    </section>
  );
}

const PLACEMENTS = [
  { value: "print", label: "Print orientation" },
  { value: "design", label: "Design position" },
] as const;

function Options({ store }: { store: AppStore }) {
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const components = useAppState(store, (s) => s.fabricate.components);
  const out = useAppState(store, (s) => s.fabricate.dry.out);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const [advanced, setAdvanced] = useState(false);
  const set = (patch: Partial<PanelOptions>) => store.getState().fabricate.setPanel(patch);
  const index = componentIndex(evaluated);
  const used = out?.options ?? null;
  const fins = holdsFins(index, idsIn(components, out));
  const flat = panel.format === "dxf" || panel.format === "svg";
  const placement = panel.placement ?? used?.placement ?? null;
  const tabSlots = panel.tabSlots ?? used?.tab_slots ?? true;
  const bed = panel.bed ?? (used === null ? null : ([mmText(used.bed_mm[0]), mmText(used.bed_mm[1]), mmText(used.bed_mm[2])] as const));
  return (
    <>
      <Section title="Components">
        <ComponentsField store={store} />
        <Check label="Include children" testId="fabricate.include-children" checked={panel.includeChildren} onChange={(v) => set({ includeChildren: v })} />
        <Check label="Merge into one solid" testId="fabricate.merge" checked={panel.merge} onChange={(v) => set({ merge: v })} />
        {fins &&
          (panel.merge ? (
            <div className="rw-fab-row" data-testid="fabricate.instances" data-value="all">
              <span className="rw-fab-row__label">Fin instances</span>
              <span className="rw-fab-row__value">All · Required for merge</span>
            </div>
          ) : (
            <div className="rw-fab-row">
              <span className="rw-fab-row__label">Fin instances</span>
              <Segmented
                label="Fin instances"
                testId="fabricate.instances"
                value={panel.instances ?? used?.instances ?? null}
                options={[
                  { value: "one", label: "One" },
                  { value: "all", label: "All" },
                ]}
                onChange={(v) => set({ instances: v })}
              />
            </div>
          ))}
      </Section>
      <Section title="Format">
        <FormatList format={panel.format} out={out} onChange={(format) => set({ format })} />
      </Section>
      <Section>
        <label className="rw-fab-row">
          <span className="rw-fab-row__label">Placement</span>
          <span className="rw-fab-select">
            <select data-testid="fabricate.placement" data-value={placement ?? undefined} value={placement ?? ""} onChange={(e) => set({ placement: e.currentTarget.value as "print" | "design" })}>
              {placement === null && <option value="" disabled />}
              {PLACEMENTS.map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label}
                </option>
              ))}
            </select>
            <Icon name="chevron-down" size={16} />
          </span>
        </label>
        <MmField label="Tolerance" testId="fabricate.tolerance" value={panel.tolerance} fallback={mmText(used?.tolerance_mm)} onCommit={(v) => set({ tolerance: v })} />
        {panel.format === "step" && <p className="rw-fab-note">Applies to spline-fitted surfaces only.</p>}
        {flat && <p className="rw-fab-note">Drawn 1:1, millimetres.</p>}
        {fins &&
          (panel.merge ? (
            <p className="rw-fab-note">No slots needed for merged fins.</p>
          ) : (
            <>
              <Check label="Cut tab slots" testId="fabricate.tab-slots" checked={tabSlots} onChange={(v) => set({ tabSlots: v })} />
              {tabSlots && <MmField label="Slot clearance per side" testId="fabricate.slot-clearance" value={panel.slotClearance} fallback={mmText(used?.slot_clearance_mm)} onCommit={(v) => set({ slotClearance: v })} />}
            </>
          ))}
        <button type="button" className="rw-fab-disclosure" aria-expanded={advanced} data-testid="fabricate.advanced" onClick={() => setAdvanced((a) => !a)}>
          <Icon name={advanced ? "chevron-down" : "chevron-right"} size={16} />
          Advanced
        </button>
        {advanced && (
          <div className="rw-fab-advanced">
            <MmField label="Minimum wall" testId="fabricate.min-wall" value={panel.minWall} fallback={mmText(used?.min_wall_mm)} onCommit={(v) => set({ minWall: v })} />
            <div className="rw-fab-row">
              <span className="rw-fab-row__label">Bed size</span>
              <span className="rw-fab-bed">
                {(["X", "Y", "Z"] as const).map((axis, i) => (
                  <MmField
                    key={axis}
                    testId={`fabricate.bed.${axis.toLowerCase()}`}
                    ariaLabel={`Bed ${axis}`}
                    value={panel.bed?.[i] ?? null}
                    fallback={bed?.[i] ?? ""}
                    onCommit={(v) => {
                      const next = [...(bed ?? ["", "", ""])] as [string, string, string];
                      next[i] = v ?? (used === null ? "" : fmtMm(used.bed_mm[i] ?? 0));
                      set({ bed: next.every((b) => b !== "") ? next : null });
                    }}
                  />
                ))}
              </span>
            </div>
          </div>
        )}
      </Section>
      <Summary store={store} />
    </>
  );
}

// ---- the result --------------------------------------------------------------

function Result({ store }: { store: AppStore }) {
  const result = useAppState(store, (s) => s.fabricate.result);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  if (result === null) return null;
  const index = componentIndex(evaluated);
  const counts = resultCounts(result.out);
  const skipped = skippedParts(result.out, index);
  const approximated = result.out.approximated ?? [];
  return (
    <div className="rw-fab-result" data-testid="fabricate.result" data-state="written" data-files={counts.files} data-skipped={counts.skipped} data-approximated={counts.approximated}>
      <Section>
        <div className="rw-fab-result__done">
          <Icon name="check-circle" size={22} />
          Export complete
        </div>
        <dl className="rw-fab-kv rw-fab-kv--counts">
          <dt>{formatLabel(result.format)} files</dt>
          <dd>{counts.files}</dd>
          <dt>Skipped</dt>
          <dd>{counts.skipped}</dd>
          <dt>Approximated</dt>
          <dd>{counts.approximated}</dd>
        </dl>
      </Section>
      {skipped.length > 0 && (
        <Section title="Skipped">
          {skipped.map((s) => {
            const c = index.get(s.id);
            return (
              <div key={s.id} className="rw-fab-skipped" data-testid="fabricate.result.skipped" data-id={s.id}>
                <div className="rw-fab-skipped__name">
                  {c !== undefined && <Icon name={iconFor(c)} size={18} />}
                  {s.name}
                  <span className="rw-fab-skipped__id">{s.id}</span>
                </div>
                {s.reason !== null && <p className="rw-fab-note">{s.reason}</p>}
              </div>
            );
          })}
        </Section>
      )}
      {approximated.length > 0 && (
        <Section title="Approximated">
          {approximated.map((line) => (
            <p key={line} className="rw-fab-note">
              {line}
            </p>
          ))}
        </Section>
      )}
      <Section title="Export settings" testId="fabricate.result.settings">
        <ul className="rw-fab-settings">
          {settingsLines(result.out, result.subject).map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      </Section>
    </div>
  );
}

// ---- the cover's body and footer ---------------------------------------------

export function ExportPartsBody({ store }: { store: AppStore }) {
  const mode = useAppState(store, (s) => (s.fabricate.result === null ? "options" : "result"));
  return <div className="rw-fab-panel">{mode === "result" ? <Result store={store} /> : <Options store={store} />}</div>;
}

export function ExportPartsFooter({ store, exportParts }: { store: AppStore; exportParts: ExportParts }) {
  const close = useCloseCover();
  const mode = useAppState(store, (s) => (s.fabricate.result === null ? "options" : "result"));
  const components = useAppState(store, (s) => s.fabricate.components);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const exporting = useAppState(store, (s) => s.fabricate.exporting);
  const projectId = useAppState(store, (s) => s.project.projectId);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  if (mode === "result") {
    return (
      <>
        <button type="button" className="rw-button" data-testid="fabricate.export-again" onClick={() => store.getState().fabricate.clearResult()}>
          Export again…
        </button>
        <button
          type="button"
          className="rw-button rw-button--primary rw-fab-primary"
          data-testid="fabricate.done"
          onClick={() => {
            store.getState().fabricate.clearResult();
            close();
          }}
        >
          Done
        </button>
      </>
    );
  }
  const action = primaryAction({ components: components.length, dry, format: panel.format, exporting });
  const go = async () => {
    const request = partRequest(components, panel);
    const answered = store.getState().fabricate.dry.out;
    if (request === null || answered === null || projectId === null || action.disabled) return;
    const subject = subjectOf(componentIndex(evaluated), components, panel.includeChildren);
    const f = store.getState().fabricate;
    f.exportStarted();
    let done: ExportFileResult | null = null;
    try {
      done = await exportParts(exportFileRequest(projectId, request, answered));
    } finally {
      const end = store.getState().fabricate.exportEnded;
      if (done === null) end(null, false);
      else if (done.canceled) end(null, true);
      else end({ out: done.out, written: done.written ?? null, subject, format: request.format }, false);
    }
  };
  return (
    <>
      <button type="button" className="rw-button" data-testid="fabricate.cancel" onClick={close}>
        Cancel
      </button>
      <button
        type="button"
        className="rw-button rw-button--primary rw-fab-primary"
        data-testid="fabricate.export"
        data-state={action.state}
        disabled={action.disabled}
        title={action.reason ?? undefined}
        onClick={() => void go().catch((e: unknown) => console.error("export parts", e))}
      >
        {exporting ? <Icon name="spinner" size={16} className="rw-spin" /> : null}
        {action.label}
      </button>
    </>
  );
}
