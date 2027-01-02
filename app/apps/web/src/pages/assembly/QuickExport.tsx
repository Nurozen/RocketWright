/**
 * Quick export (R7.4, mockup 10): the tree menu's flyout for one part. It
 * shows the part's size and volume, One / All instances, the formats with the
 * ones this part cannot take disabled and why, the defaults it uses and the
 * names of the files it will write, then goes straight to the save dialog
 * (a file for one, a folder for several). Options… opens Fabricate with the
 * part and these choices.
 *
 * As in Fabricate, everything shown is a dry run's `ExportOut` for the same
 * request, latest wins (`../fabricate/dryRun.ts`); nothing is computed here.
 */
import { createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ExportFileRequest, ExportFileResult, RpcParams } from "@rw/contracts";
import { PartThumb } from "../../render/PartThumb.tsx";
import { thumbKey } from "../../render/thumbnails.ts";
import { Icon } from "../../shell/Icon.tsx";
import type { RpcLike } from "../../state/rpc.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { failureText } from "../../state/writeWords.ts";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { useMenuClose } from "../../ui/Menu.tsx";
import { Phrases } from "../../ui/Phrases.tsx";
import { latestWins, type LatestWins } from "../fabricate/dryRun.ts";
import { documentOf, exportBasis, ownValues, partNames, unsavedLine } from "../fabricate/customPart.ts";
import { approvedOut, bedFit, componentIndex, dryRunParams, EXPORT_CONFLICT, exportFileRequest, fileNamesOf, fitsParts, formatCards, formatReasons, primaryAction, requestKey, warningsOf, type DryState, type ExportOut, type ExportRefusal } from "../fabricate/model.ts";
import { ExportWarning } from "../fabricate/ExportWarning.tsx";
import { fetchPreview } from "../fabricate/previewFetch.ts";
import { renderSolidThumbs } from "../../render/solidThumbs.ts";
import { iconFor } from "./ComponentTree.tsx";
import { FitPhrases } from "../fabricate/FitPhrases.tsx";
import { ThreadLines } from "../fabricate/ThreadLines.tsx";
import { instanceCount, openExportPart, QUICK_DEFAULT, QUICK_FORMAT_DESCRIPTION, quickRequest, quickSettings, quickSummary, type QuickChoice } from "./quickExport.ts";
import "./quickExport.css";

/** Writes a part export as Fabricate does; `notice` puts the outcome on the window's banner stack, since the flyout is gone by then. */
export type WriteParts = (request: ExportFileRequest, opts?: { notice?: boolean }) => Promise<ExportFileResult | null>;

export interface QuickExportDeps {
  client: RpcLike | null;
  writeParts: WriteParts | null;
  /** What the host will not write (a browser: one file, no STEP); absent on the desktop. */
  refusal?: ExportRefusal | null | undefined;
}

/** What the flyout needs from the surface: the tree menu is built from the store alone. */
export const QuickExportContext = createContext<QuickExportDeps>({ client: null, writeParts: null, refusal: null });

const COMPUTING: DryState = { status: "computing", out: null, error: null, key: null };

/** The last answer, so opening the flyout again on an unchanged model shows it at once. */
let lastAnswer: DryState | null = null;

/** Forgets the remembered answer (tests). */
export function clearQuickAnswer(): void {
  lastAnswer = null;
}

function useQuickDryRun(client: RpcLike | null, projectId: string | null, request: ReturnType<typeof quickRequest>, hash: string | null): DryState {
  const key = requestKey(request, hash);
  const [dry, setDry] = useState<DryState>(() => (lastAnswer !== null && lastAnswer.key === key ? lastAnswer : COMPUTING));
  const runner = useRef<LatestWins<RpcParams<"export.file">> | null>(null);
  useEffect(() => {
    if (client === null) return;
    const r = latestWins(
      (params: RpcParams<"export.file">) => client.call("export.file", params),
      (k, outcome) => {
        const next: DryState = outcome.ok ? { status: "ready", out: outcome.value, error: null, key: k } : { status: "error", out: null, error: failureText(outcome.error), key: k };
        if (outcome.ok) lastAnswer = next;
        setDry(next);
      },
      // The last answer stays on screen while the new one is worked out.
      () => setDry((d) => ({ ...d, status: "computing", error: null })),
    );
    runner.current = r;
    return () => {
      r.dispose();
      runner.current = null;
    };
  }, [client]);
  useEffect(() => {
    const r = runner.current;
    if (r === null || projectId === null || key === null) return;
    if (dry.key === key && dry.status === "ready") return;
    r.request(key, { projectId, ...dryRunParams(request) });
    // `request` is `key`'s.
  }, [key, projectId]);
  if (client === null) return { status: "error", out: null, error: "Not connected to the project's engine.", key: null };
  return dry;
}

/** Pictures of one exported solid per part, by preview request: opening the flyout again asks nothing. */
const pictures = new Map<string, Promise<string | null>>();

/** Forgets the remembered pictures (tests). */
export function clearQuickPictures(): void {
  pictures.clear();
}

/**
 * The flyout's picture (mockup 10): the solid the export writes, one fin and
 * not the fin set, as the Files rows show it (`render/solidThumbs.ts`). One
 * `export.preview` of the part as STL with one instance, asked once the dry
 * run has answered (the sidecar runs one command at a time) and remembered
 * per part and model, so the format and instance choices ask nothing more.
 * Null until it lands, or when it cannot be made (the model thumbnail shows).
 */
function useSolidPicture(client: RpcLike | null, projectId: string | null, id: string, part: string | null, own: boolean, count: number, hash: string | null, answered: boolean): { url: string | null; state: "loading" | "solid" | "model" } {
  const params = useMemo(() => (projectId === null ? null : { projectId, ...quickRequest(id, { format: "stl", instances: count > 1 ? "one" : null }, part, own) }), [projectId, id, part, own, count]);
  const key = params === null ? null : `quick|${requestKey(params, hash) ?? ""}`;
  const [shown, setShown] = useState<{ key: string | null; url: string | null; done: boolean }>({ key: null, url: null, done: false });
  useEffect(() => {
    if (client === null || key === null || params === null || !answered) return;
    let live = true;
    let p = pictures.get(key);
    if (p === undefined) {
      p = fetchPreview(client, key, params)
        .then(async ({ preview }) => {
          let url: string | null = null;
          const first = preview.solids[0];
          if (first !== undefined) await renderSolidThumbs([first], (_, u) => (url = u));
          return url;
        })
        .catch((e: unknown) => {
          console.warn("quick export picture:", e);
          pictures.delete(key);
          return null;
        });
      pictures.set(key, p);
      while (pictures.size > 8) pictures.delete(pictures.keys().next().value!);
    }
    void p.then((url) => {
      if (live) setShown({ key, url, done: true });
    });
    return () => {
      live = false;
    };
    // `params` is `key`'s.
  }, [client, key, answered]);
  const mine = shown.key === key;
  return { url: mine ? shown.url : null, state: !mine || !shown.done ? "loading" : shown.url === null ? "model" : "solid" };
}

function Instances({ count, value, onChange, allRefused }: { count: number; value: QuickChoice["instances"]; onChange: (v: "one" | "all") => void; allRefused: string | null }) {
  const options = [
    { value: "one", label: "One" },
    { value: "all", label: `All ${count}` },
  ] as const;
  return (
    <div className="rw-qx__row">
      <span className="rw-qx__row-label">Instances</span>
      <div className="rw-qx__seg" role="group" aria-label="Instances" data-testid="quick-export.instances" data-value={value ?? undefined}>
        {options.map((o) => {
          const off = o.value === "all" && allRefused !== null;
          return (
            <button key={o.value} type="button" className="rw-qx__seg-button" data-testid={`quick-export.instances.${o.value}`} aria-pressed={o.value === value} disabled={off} title={off ? allRefused : undefined} onClick={() => onChange(o.value)}>
              {o.label}
            </button>
          );
        })}
      </div>
    </div>
  );
}

function Formats({ format, out, onChange, refusal }: { format: QuickChoice["format"]; out: ExportOut | null; onChange: (f: QuickChoice["format"]) => void; refusal: ExportRefusal | null }) {
  const cards = formatCards(out, refusal);
  const reasons = formatReasons(cards);
  return (
    <>
      <div className="rw-qx__formats" role="radiogroup" aria-label="Format" data-testid="quick-export.format" data-value={format}>
        {cards.map((c) => {
          const checked = c.format === format;
          return (
            <button
              key={c.format}
              type="button"
              role="radio"
              className="rw-qx__format"
              data-testid={`quick-export.format.${c.format}`}
              data-state={c.writable ? "enabled" : "disabled"}
              aria-checked={checked}
              aria-disabled={!c.writable || undefined}
              title={c.reason ?? undefined}
              onClick={() => {
                if (c.writable) onChange(c.format);
              }}
            >
              <span className="rw-qx__format-label">{c.label}</span>
              <span className="rw-qx__format-description">{QUICK_FORMAT_DESCRIPTION[c.format]}</span>
              {checked && <Icon name="check-circle" size={16} />}
            </button>
          );
        })}
      </div>
      {reasons.map((r) => (
        <p key={r.reason} className="rw-qx__note" data-testid="quick-export.format.reason">
          {r.reason.endsWith(".") ? r.reason : `${r.reason}.`}
        </p>
      ))}
    </>
  );
}

export function QuickExport({ store, id }: { store: AppStore; id: string }) {
  const { client, writeParts, refusal = null } = useContext(QuickExportContext);
  const close = useMenuClose();
  const projectId = useAppState(store, (s) => s.project.projectId);
  const component = useAppState(store, (s) => s.project.snapshot?.evaluated?.components.find((c) => c.id === id));
  const part = documentOf(component);
  const hash = useAppState(store, (s) => exportBasis(s, part));
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const list = useAppState(store, (s) => s.parts.list);
  const unsaved = useAppState(store, (s) => unsavedLine(s, part));
  // It is this component that is exported: the part as the rocket has it here.
  const own = part !== null && ownValues(part, evaluated).some((c) => c.id === id);
  const thumb = useAppState(store, (s) => s.thumbs.urls[thumbKey(id, "card")] ?? s.thumbs.urls[thumbKey(id)]);
  const count = instanceCount(component);
  // A host that takes one file at a time (a browser) starts a fin set on one fin: every fin is several files.
  const allRefused = count > 1 ? (refusal?.("stl", Array.from({ length: count }, (_, i) => `${id}-${i + 1}.stl`)) ?? null) : null;
  const [choice, setChoice] = useState<QuickChoice>(() => (allRefused !== null ? { ...QUICK_DEFAULT, instances: "one" } : QUICK_DEFAULT));
  const request = useMemo(() => quickRequest(id, choice, part, own), [id, choice, part, own]);
  const dry = useQuickDryRun(client, projectId, request, hash);
  const out = dry.out;
  const names = out === null ? [] : fileNamesOf(out);
  const warnings = warningsOf(out);
  const current = requestKey(request, hash);
  const action = primaryAction({ components: 1, dry, current, format: choice.format, exporting: false, refusal });
  const refused = out === null || dry.status !== "ready" ? null : (refusal?.(choice.format, names) ?? null);
  const picture = useSolidPicture(client, projectId, id, part, own, count, hash, dry.status === "ready");
  const blocked = writeParts === null ? "This build cannot write files." : null;
  const state = dry.status === "ready" ? "ready" : dry.status === "error" ? "error" : "computing";
  const summary = quickSummary(out);
  const settings = quickSettings(out);
  // The engine's bed verdict: "fits" only where it looked and found nothing; a bed warning is its banner below.
  const fit = dry.status === "ready" ? bedFit(out) : null;

  const go = () => {
    // Only the finished answer to this request on the model as it is now names the files (finding A2).
    const approved = approvedOut(dry, requestKey(request, exportBasis(store.getState(), part)));
    if (action.disabled || blocked !== null || approved === null || projectId === null || writeParts === null) return;
    // Bound to `approved` (A3): a design change before the write refuses it, and nothing is written.
    const write = exportFileRequest(projectId, request, approved);
    close();
    void writeParts(write, { notice: true })
      .then((done) => {
        // Never a second write by itself: Fabricate opens on the part with a fresh dry run, and the person exports again from there.
        if (done?.canceled === true && done.conflict !== undefined) openExportPart(store, id, choice, EXPORT_CONFLICT);
      })
      .catch((e: unknown) => console.error("quick export", e));
  };

  return (
    <div className="rw-qx" data-testid="quick-export" data-state={state} data-component={id} data-files={out === null ? undefined : names.length} data-warnings={warnings.length}>
      {/* The body scrolls and the foot stays: the flyout keeps inside the viewport (`panelWithin`), short on a small window. */}
      <div className="rw-qx__body">
        <header className="rw-qx__head">
          <span className="rw-qx__thumb-box" data-testid="quick-export.picture" data-source={picture.state}>
            <PartThumb url={picture.url ?? thumb} icon={component === undefined ? "fin-set" : iconFor(component)} size={52} width={72} testId="quick-export.thumbnail" className="rw-qx__thumb" />
          </span>
          <div className="rw-qx__title">
            <h3 className="rw-qx__name">{component?.name ?? id}</h3>
            {/* Size on one line, volume on the next: never a separator left at a line's end. */}
            <p className="rw-qx__summary" data-testid="quick-export.summary">
              {summary === null
                ? state === "error"
                  ? "Cannot be exported"
                  : "Working out the size…"
                : summary.map((line, k) => (
                    <span key={k} className="rw-qx__summary-line rw-phrase" data-testid="quick-export.summary.line">
                      {line}
                    </span>
                  ))}
            </p>
          </div>
          {state === "computing" && <Icon name="spinner" size={16} className="rw-spin rw-qx__busy" />}
        </header>
        {count > 1 && <Instances count={count} value={choice.instances ?? out?.options?.instances ?? null} allRefused={allRefused} onChange={(v) => setChoice((c) => ({ ...c, instances: v }))} />}
        <Formats format={choice.format} out={out} refusal={refusal} onChange={(format) => setChoice((c) => ({ ...c, format }))} />
        {settings !== null && (
          <p className="rw-qx__settings">
            <Phrases text={settings} />
          </p>
        )}
        {own && (
          <p className="rw-qx__note" data-testid="quick-export.own-values">
            The file has the values {component?.name ?? id} gives the part, not those of the part's document.
          </p>
        )}
        {fit !== null && fit.fits && (
          // Loose pieces are never a bare "fits": the size fits, and the line says the part is in pieces.
          <p className="rw-qx__fit" data-testid="quick-export.fit" data-fits={fit.loose.length > 0 ? "partial" : "true"}>
            <span>
              <FitPhrases parts={fitsParts(fit)} />
            </span>
          </p>
        )}
        <ThreadLines out={out} testId="quick-export.threads" />
        {refused !== null && (
          <p className="rw-qx__note" data-tone="danger" data-testid="quick-export.refused">
            {refused}
          </p>
        )}
        {dry.status === "error" && (
          <Banner tone="danger" className="rw-qx__banner" testId="quick-export.error">
            <DiagnosticText text={dry.error ?? "This export cannot be written."} />
          </Banner>
        )}
        {unsaved !== null && (
          <Banner tone="warning" className="rw-qx__banner" testId="quick-export.unsaved">
            {unsaved}
          </Banner>
        )}
        {warnings.map((w, i) => (
          <ExportWarning key={`${w.code}:${i}`} d={w} names={{ index: componentIndex(evaluated), out, parts: partNames(list, evaluated) }} testId="quick-export.warning" className="rw-qx__banner" />
        ))}
        {names.length > 0 && (
          <ul className="rw-qx__files" aria-label="Files to write" data-stale={state === "computing" || undefined}>
            {names.map((n) => (
              <li key={n} data-testid="quick-export.file" data-file={n}>
                <Icon name="document" size={16} />
                <span>{n}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
      <footer className="rw-qx__foot">
        <button
          type="button"
          className="rw-button"
          data-testid="quick-export.options"
          onClick={() => {
            close();
            openExportPart(store, id, choice);
          }}
        >
          Options…
        </button>
        <button
          type="button"
          className="rw-button rw-button--primary rw-qx__primary"
          data-testid="quick-export.choose-folder"
          data-state={blocked === null ? action.state : "disabled"}
          disabled={action.disabled || blocked !== null}
          title={action.reason ?? blocked ?? undefined}
          onClick={go}
        >
          {action.label}
        </button>
      </footer>
    </div>
  );
}
