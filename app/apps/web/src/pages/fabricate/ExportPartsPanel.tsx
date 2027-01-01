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
import { Fragment, useId, useState, type ReactNode } from "react";
import type { ExportFileRequest, ExportFileResult } from "@rw/contracts";
import { iconFor } from "../assembly/ComponentTree.tsx";
import { PartThumb } from "../../render/PartThumb.tsx";
import { thumbKey } from "../../render/thumbnails.ts";
import { useCloseCover } from "../../shell/AgentCover.tsx";
import { Icon } from "../../shell/Icon.tsx";
import type { RpcLike } from "../../state/rpc.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { Chip, ChipBox } from "../../ui/Chip.tsx";
import { MenuButton, type MenuEntry } from "../../ui/Menu.tsx";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { Phrases } from "../../ui/Phrases.tsx";
import { exportBasis, leftOutLine, ownValues, partNames, partSubject, unsavedLine } from "./customPart.ts";
import { useFabricateDryRun, useFabricateRequestKey } from "./fabricateDryRun.ts";
import {
  approvedOut,
  AS_DRAWN,
  baseName,
  chosenCount,
  EXPORT_CONFLICT,
  componentIndex,
  contourWords,
  exportFileRequest,
  fileNamesOf,
  fileRows,
  formatCards,
  formatLabel,
  formatReasons,
  holdsFins,
  idsIn,
  isFlatFile,
  layerCounts,
  mmText,
  nameOf,
  partRequest,
  primaryAction,
  requestKey,
  resultCounts,
  settingsLines,
  skippedParts,
  slotOptions,
  subjectOf,
  surfaceWords,
  warningsOf,
  ON_THE_BED,
  PICK_PARTS,
  type ExportOut,
  type ExportRefusal,
  type FileRow,
  type PanelOptions,
  type PartFormat,
} from "./model.ts";
import { useRowThumbs } from "./rowThumbs.ts";
import { ThreadLines } from "./ThreadLines.tsx";
import { warningCopy, warningText } from "./warningCopy.ts";
import "./fabricate.css";

type OutSolid = NonNullable<ExportOut["solids"]>[number];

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
  const part = useAppState(store, (s) => s.fabricate.part);
  const at = useAppState(store, (s) => s.fabricate.at);
  const leftOut = useAppState(store, (s) => s.fabricate.leftOut);
  const list = useAppState(store, (s) => s.parts.list);
  const index = componentIndex(evaluated);
  const f = store.getState().fabricate;
  const chosen = new Set(components);
  const toggle = (id: string) => store.getState().fabricate.setComponents(chosen.has(id) ? components.filter((c) => c !== id) : [...components, id]);
  // A custom part is listed once, as itself and not as the components that place it: one nothing places is there too.
  const typed = (evaluated ?? []).filter((c) => c.shape.type !== "part");
  const items: MenuEntry[] = [
    ...typed.map((c) => ({ id: c.id, label: c.name, checked: chosen.has(c.id), onSelect: () => toggle(c.id) })),
    ...((list ?? []).length > 0 ? [{ kind: "heading" as const, id: "parts", label: "Custom parts, one at a time" }] : []),
    ...(list ?? []).map((p) => ({ id: `part:${p.id}`, testId: "part", label: p.name, checked: part === p.id, onSelect: () => store.getState().fabricate.setPart(part === p.id ? null : p.id) })),
  ];
  const left = leftOutLine(leftOut.map((id) => nameOf(index, id)), part !== null);
  const own = part === null ? [] : ownValues(part, evaluated);
  return (
    <>
    <ChipBox
      label="Components"
      testId="fabricate.components"
      count={chosenCount({ components, part })}
      empty={PICK_PARTS}
      trailing={
        <MenuButton
          testId="fabricate.components.add"
          label="Choose components"
          className="rw-icon-button"
          align="right"
          items={items}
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
      {part !== null && <Chip key={`part:${part}`} id={part} testId="fabricate.chip.part" label={partNames(list, null).get(part) ?? part} leading={<Icon name="part" size={18} />} onRemove={() => f.setPart(null)} />}
    </ChipBox>
    {left !== null && (
      <p className="rw-fab-note" data-testid="fabricate.left-out">
        <Icon name="info" size={16} />
        {left}
      </p>
    )}
    {own.length > 0 && (
      <label className="rw-fab-row" data-testid="fabricate.own-values">
        <span className="rw-fab-row__label">Values</span>
        <span className="rw-fab-select">
        <select data-testid="fabricate.values-of" data-value={at ?? undefined} value={at ?? ""} onChange={(e) => f.setPart(part, e.currentTarget.value === "" ? null : e.currentTarget.value)}>
          <option value="">The part's own</option>
          {own.map((c) => (
            <option key={c.id} value={c.id}>
              As {c.name} has it
            </option>
          ))}
        </select>
        </span>
      </label>
    )}
    </>
  );
}

function FormatList({ format, out, onChange, refusal }: { format: PartFormat; out: ExportOut | null; onChange: (f: PartFormat) => void; refusal: ExportRefusal | null }) {
  const cards = formatCards(out, refusal);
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

/** One file's card in the summary (mockups 04 to 06, 08): its picture, name and what it holds, then its numbers. */
function FileCard({ row, out, solid, thumb, icon }: { row: FileRow; out: ExportOut; solid: OutSolid | undefined; thumb: string | undefined; icon: ReturnType<typeof iconFor> | null }) {
  const flat = isFlatFile(row.file);
  const step = /\.step$/i.test(row.file);
  const entities = out.files?.find((f) => baseName(f.path) === row.file)?.entities ?? null;
  const contours = flat ? contourWords(entities) : null;
  const surfaces = step ? surfaceWords(solid?.faces_by_surface) : null;
  const holds = flat
    ? contours
    : [row.parts === null ? null : row.part !== null ? `${row.parts} ${row.parts === 1 ? "body" : "bodies"}` : row.parts === 1 ? "1 connected solid" : `${row.parts} loose parts`, step && solid?.faces != null ? `${solid.faces} faces` : null].filter((x) => x !== null).join(" · ") || null;
  return (
    // The same `data-*` as a Files row: with one ready file the preview shows no table, and the card is what is read.
    <div className="rw-fab-filecard" data-testid="fabricate.summary.file" data-file={row.file} data-component={row.componentId} data-part={row.part ?? undefined} data-bytes={row.bytes} data-status={row.status} data-size={row.size ?? undefined}>
      <div className="rw-fab-filecard__head">
        {icon !== null && <PartThumb url={thumb} icon={icon} size={44} width={48} testId="fabricate.summary.thumb" className="rw-fab-filecard__thumb" />}
        <div className="rw-fab-filecard__titles">
          <div className="rw-fab-filecard__name">{row.file}</div>
          <div className="rw-fab-filecard__sub">
            {row.label}
            {holds !== null && ` · ${holds}`}
          </div>
        </div>
      </div>
      <dl className="rw-fab-kv">
        <dt>{flat ? "Size (X × Y)" : "Size (X × Y × Z)"}</dt>
        <dd>{row.size === null ? "—" : `${row.size} mm`}</dd>
        {flat ? (
          layerCounts(entities).map((l) => (
            <Fragment key={l.layer}>
              <dt className="rw-fab-kv__layer">{l.layer}</dt>
              <dd>{l.text}</dd>
            </Fragment>
          ))
        ) : (
          <>
            <dt>Volume</dt>
            <dd>{row.volume === null ? "—" : `${row.volume} mm³`}</dd>
          </>
        )}
        {surfaces !== null && (
          <>
            <dt>Surfaces</dt>
            <dd data-testid="fabricate.summary.surfaces">{surfaces}</dd>
          </>
        )}
      </dl>
    </div>
  );
}

function Summary({ store, client, refusal }: { store: AppStore; client: RpcLike | null; refusal: ExportRefusal | null }) {
  const components = useAppState(store, (s) => chosenCount(s.fabricate));
  const list = useAppState(store, (s) => s.parts.list);
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const format = useAppState(store, (s) => s.fabricate.panel.format);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const modelThumbs = useAppState(store, (s) => s.thumbs.urls);
  const conflict = useAppState(store, (s) => s.fabricate.conflict);
  const unsaved = useAppState(store, (s) => unsavedLine(s, s.fabricate.part));
  // The same `export.preview` call the Files rows' pictures come from: no second request.
  const solidThumbs = useRowThumbs(store, client);
  const index = componentIndex(evaluated);
  const out = dry.out;
  const warnings = warningsOf(out);
  const skipped = skippedParts(out, index);
  const state = components === 0 ? "idle" : dry.status === "error" ? "error" : dry.status !== "ready" ? "computing" : warnings.length > 0 ? "warning" : "ready";
  const names = out === null ? [] : fileNamesOf(out);
  const files = names.length;
  const solids = out?.solids ?? [];
  const tone = warnings.length > 0 ? "warning" : "success";
  // A host that will not take this export says so where the export is described (a browser and several files).
  const refused = out === null || dry.status === "error" ? null : (refusal?.(format, names) ?? null);
  // One file: its count sits beside the heading and the card says the rest (mockups 04 to 06).
  const oneFile = out !== null && dry.status !== "error" && files === 1;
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
    const rows = files <= 3 ? fileRows(out, index, false, partNames(list, evaluated)) : [];
    body = (
      <>
        {!oneFile && (
          <div className="rw-fab-line" data-tone={tone} data-testid="fabricate.summary.count">
            <Icon name={warnings.length > 0 ? "alert" : "check-circle"} size={18} />
            <span>
              {/* With a warning the solids are not all "ready": the lines below say what is wrong. */}
              {files === 1 ? "1 file" : `${files} files`} · {solids.length === 1 ? "1 solid" : `${solids.length} solids`}
              {warnings.length > 0 ? "" : " ready"}
            </span>
          </div>
        )}
        {rows.map((r) => {
          const solid = solids.find((x) => x.name === r.solid) ?? solids.find((x) => r.file.startsWith(`${x.name}.`)) ?? solids.find((x) => x.component_ids[0] === r.componentId);
          const c = index.get(r.componentId);
          const thumb = (r.solid === null ? undefined : solidThumbs.urls[r.solid]) ?? (r.part === null ? modelThumbs[thumbKey(r.componentId)] : undefined);
          return <FileCard key={r.key} row={r} out={out} solid={solid} thumb={thumb} icon={r.part !== null ? "part" : c === undefined ? null : iconFor(c)} />;
        })}
        {warnings.map((d, i) => {
          const copy = warningCopy(d, { index, out, parts: partNames(list, evaluated) });
          return (
            <div key={`${d.code}-${i}`} className="rw-fab-line" data-tone="warning" data-testid="fabricate.summary.warning" data-code={d.code} title={warningText(copy)}>
              <Icon name="alert" size={18} />
              <span>
                {warnings.length === 1 ? "1 warning" : `Warning ${i + 1}`} · {copy.title}
              </span>
            </div>
          );
        })}
        <ThreadLines out={out} testId="fabricate.summary.threads" />
        {skipped.length > 0 && (
          <>
            <div className="rw-fab-line" data-testid="fabricate.summary.skipped">
              {skippedIcon(index, skipped)}
              <span>
                {skipped.length} skipped · {skipped.map((x) => x.name).join(", ")}
              </span>
            </div>
            {skipped.map((x) => x.reason !== null && <p key={x.id} className="rw-fab-note rw-fab-note--indent">{x.reason}</p>)}
          </>
        )}
        {refused !== null && (
          <p className="rw-fab-note" data-tone="danger" data-testid="fabricate.summary.refused">
            <Icon name="info" size={16} />
            {refused}
          </p>
        )}
      </>
    );
  }
  return (
    <section className="rw-fab-panel__section rw-fab-summary" aria-label="Summary" data-testid="fabricate.summary" data-state={state} data-files={files} data-skipped={skipped.length} data-format={format}>
      <div className="rw-fab-summary__head">
        <h3 className="rw-fab-panel__heading">{oneFile && dry.status === "ready" ? "Export preview" : "Summary"}</h3>
        {oneFile && (
          <span className="rw-fab-line rw-fab-summary__count" data-tone={tone} data-testid="fabricate.summary.count">
            <Icon name={warnings.length > 0 ? "alert" : "check-circle"} size={18} />1 file
          </span>
        )}
      </div>
      {conflict !== null && (
        <Banner tone="warning" className="rw-fab-conflict" testId="fabricate.conflict">
          {conflict}
        </Banner>
      )}
      {unsaved !== null && (
        <Banner tone="warning" className="rw-fab-conflict" testId="fabricate.unsaved">
          {unsaved}
        </Banner>
      )}
      {body}
    </section>
  );
}

const PLACEMENTS = [
  { value: "print", label: "Print orientation" },
  { value: "design", label: "Design position" },
] as const;
/** A custom part's: it is set down as it was drawn, never turned. */
const PART_PLACEMENTS = [
  { value: "print", label: ON_THE_BED },
  { value: "design", label: AS_DRAWN },
] as const;

/** The print bed's three sides, which are one setting. */
function BedFields({ panel, used, onChange }: { panel: PanelOptions; used: readonly number[] | null; onChange: (bed: PanelOptions["bed"]) => void }) {
  const bed = panel.bed ?? (used === null ? null : ([mmText(used[0]), mmText(used[1]), mmText(used[2])] as const));
  return (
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
              // An emptied field goes back to the default, as every other field here does, and the whole bed with it. Its other sides are never "what the last answer used", which would keep a custom bed for good.
              if (v === null) {
                onChange(null);
                return;
              }
              const next = [...(bed ?? ["", "", ""])] as [string, string, string];
              next[i] = v;
              onChange(next.every((b) => b !== "") ? next : null);
            }}
          />
        ))}
      </span>
    </div>
  );
}

function Options({ store, client, refusal }: { store: AppStore; client: RpcLike | null; refusal: ExportRefusal | null }) {
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const components = useAppState(store, (s) => s.fabricate.components);
  // A custom part has fewer choices: the engine writes it whole, once.
  const custom = useAppState(store, (s) => s.fabricate.part !== null);
  const out = useAppState(store, (s) => s.fabricate.dry.out);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const [advanced, setAdvanced] = useState(false);
  const set = (patch: Partial<PanelOptions>) => store.getState().fabricate.setPanel(patch);
  const index = componentIndex(evaluated);
  const used = out?.options ?? null;
  const ids = idsIn(components, out);
  const fins = holdsFins(index, ids);
  // Slots are the parent's: shown whenever a part the export holds has a tabbed fin set that would cut it, chosen or not.
  const slots = slotOptions(index, components, panel);
  // "All 3" for one fin set, as mockup 04; "All" when several sets count differently.
  const finCounts = [...new Set(ids.flatMap((id) => (index.get(id)?.shape.type.endsWith("fin_set") === true ? [Math.max(1, index.get(id)?.instances?.length ?? 0)] : [])))];
  const allLabel = finCounts.length === 1 && finCounts[0]! > 1 ? `All ${finCounts[0]!}` : "All";
  const flat = panel.format === "dxf" || panel.format === "svg";
  const placement = panel.placement ?? used?.placement ?? null;
  const tabSlots = panel.tabSlots ?? used?.tab_slots ?? true;
  const bed = <BedFields panel={panel} used={used?.bed_mm ?? null} onChange={(b) => set({ bed: b })} />;
  return (
    <>
      <Section title="Components">
        <ComponentsField store={store} />
        {!custom && (
          <>
            <Check label="Include children" testId="fabricate.include-children" checked={panel.includeChildren} onChange={(v) => set({ includeChildren: v })} />
            <Check label="Merge into one solid" testId="fabricate.merge" checked={panel.merge} onChange={(v) => set({ merge: v })} />
          </>
        )}
        {fins &&
          (panel.merge ? (
            <div className="rw-fab-row" data-testid="fabricate.instances" data-value="all">
              <span className="rw-fab-row__label">Fin instances</span>
              <span className="rw-fab-row__value">{allLabel} · Required for merge</span>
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
                  { value: "all", label: allLabel },
                ]}
                onChange={(v) => set({ instances: v })}
              />
            </div>
          ))}
      </Section>
      <Section title="Format">
        <FormatList format={panel.format} out={out} refusal={refusal} onChange={(format) => set({ format })} />
      </Section>
      <Section>
        {custom && panel.format === "step" ? (
          // A STEP file is for another CAD program: it has the part where it was drawn, so there is nothing to choose.
          <div className="rw-fab-row" data-testid="fabricate.placement" data-value="design">
            <span className="rw-fab-row__label rw-fab-row__label--muted">Placement</span>
            <span className="rw-fab-row__field rw-fab-row__field--text">{AS_DRAWN}</span>
          </div>
        ) : flat ? (
          // An outline is drawn flat at 1:1 whatever the placement: the engine does not place it, so there is nothing to choose (mockup 06).
          <div className="rw-fab-row" data-testid="fabricate.drawing-scale">
            <span className="rw-fab-row__label rw-fab-row__label--muted">Drawing scale</span>
            <span className="rw-fab-row__field rw-fab-row__field--text">1:1 · Millimetres</span>
          </div>
        ) : (
        <label className="rw-fab-row">
          <span className="rw-fab-row__label">Placement</span>
          <span className="rw-fab-select">
            <select data-testid="fabricate.placement" data-value={placement ?? undefined} value={placement ?? ""} onChange={(e) => set({ placement: e.currentTarget.value as "print" | "design" })}>
              {placement === null && <option value="" disabled />}
              {(custom ? PART_PLACEMENTS : PLACEMENTS).map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label}
                </option>
              ))}
            </select>
            <Icon name="chevron-down" size={16} />
          </span>
        </label>
        )}
        {custom && !flat && panel.format !== "step" && placement === "print" && (
          <>
            <p className="rw-fab-note">It stands on the bed with the side down that is down in the drawing.</p>
            {bed}
          </>
        )}
        {!(custom && panel.format === "step") && <MmField label="Tolerance" testId="fabricate.tolerance" value={panel.tolerance} fallback={mmText(used?.tolerance_mm)} onCommit={(v) => set({ tolerance: v })} />}
        {!custom && panel.format === "step" && <p className="rw-fab-note">Applies to spline-fitted surfaces only.</p>}
        {slots === "merged" && <p className="rw-fab-note">No slots needed for merged fins.</p>}
        {slots === "controls" && (
          <>
            <Check label="Cut tab slots" testId="fabricate.tab-slots" checked={tabSlots} onChange={(v) => set({ tabSlots: v })} />
            {tabSlots && <MmField label="Slot clearance per side" testId="fabricate.slot-clearance" value={panel.slotClearance} fallback={mmText(used?.slot_clearance_mm)} onCommit={(v) => set({ slotClearance: v })} />}
          </>
        )}
        {!custom && (
          <button type="button" className="rw-fab-disclosure" aria-expanded={advanced} data-testid="fabricate.advanced" onClick={() => setAdvanced((a) => !a)}>
            <Icon name={advanced ? "chevron-down" : "chevron-right"} size={16} />
            Advanced
          </button>
        )}
        {!custom && advanced && (
          <div className="rw-fab-advanced">
            <MmField label="Minimum wall" testId="fabricate.min-wall" value={panel.minWall} fallback={mmText(used?.min_wall_mm)} onCommit={(v) => set({ minWall: v })} />
            {bed}
          </div>
        )}
      </Section>
      <Summary store={store} client={client} refusal={refusal} />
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
      {(result.out.threads ?? []).length > 0 && (
        <Section title="Threads">
          <ThreadLines out={result.out} testId="fabricate.result.threads" />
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
            <li key={line}>
              <Phrases text={line} />
            </li>
          ))}
        </ul>
      </Section>
    </div>
  );
}

// ---- the cover's body and footer ---------------------------------------------

/**
 * The panel's body. `client` lets the file cards show the exported solid's
 * picture (the Files rows' preview call, shared); `refusal` is the host's own
 * limit (a browser: one file, no STEP), shown on the controls it disables.
 */
export function ExportPartsBody({ store, client = null, refusal = null }: { store: AppStore; client?: RpcLike | null; refusal?: ExportRefusal | null }) {
  // The panel outlives the page (History Compare stands in for it): its button needs a live dry run (finding A2).
  useFabricateDryRun(store, client);
  const mode = useAppState(store, (s) => (s.fabricate.result === null ? "options" : "result"));
  return <div className="rw-fab-panel">{mode === "result" ? <Result store={store} /> : <Options store={store} client={client} refusal={refusal} />}</div>;
}

export function ExportPartsFooter({ store, exportParts, refusal = null }: { store: AppStore; exportParts: ExportParts; refusal?: ExportRefusal | null }) {
  const close = useCloseCover();
  const mode = useAppState(store, (s) => (s.fabricate.result === null ? "options" : "result"));
  const chosen = useAppState(store, (s) => chosenCount(s.fabricate));
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const exporting = useAppState(store, (s) => s.fabricate.exporting);
  const projectId = useAppState(store, (s) => s.project.projectId);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const current = useFabricateRequestKey(store);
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
  const action = primaryAction({ components: chosen, dry, current, format: panel.format, exporting, refusal });
  const go = async () => {
    // What the store holds now, not what this render saw: the save dialog gets only the answer to this very request and model.
    const now = store.getState();
    const request = partRequest(now.fabricate.components, now.fabricate.panel, now.fabricate.part, now.fabricate.at);
    const answered = approvedOut(now.fabricate.dry, requestKey(request, exportBasis(now, now.fabricate.part)));
    if (request === null || answered === null || projectId === null || action.disabled) return;
    const { part, at } = now.fabricate;
    const subject = part !== null ? partSubject(part, at, partNames(now.parts.list, evaluated)) : subjectOf(componentIndex(evaluated), now.fabricate.components, now.fabricate.panel.includeChildren);
    const f = store.getState().fabricate;
    f.exportStarted();
    let done: ExportFileResult | null = null;
    try {
      // Bound to `answered` (A3): if the design changes before the write, nothing is written and `done.conflict` says so.
      done = await exportParts(exportFileRequest(projectId, request, answered));
    } finally {
      const fab = store.getState().fabricate;
      if (done === null) fab.exportEnded(null, false);
      // Never a second write by itself: the dry run is asked again, and the person presses Export again for a fresh dialog.
      else if (done.canceled && done.conflict !== undefined) fab.exportConflict(EXPORT_CONFLICT);
      else if (done.canceled) fab.exportEnded(null, true);
      else fab.exportEnded({ out: done.out, written: done.written ?? null, subject, format: request.format }, false);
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
