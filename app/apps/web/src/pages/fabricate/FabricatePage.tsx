/**
 * The Fabricate tab's centre (R7.4, mockups 04-09): what the panel's request
 * will write, as Files (one row per file) or a 3D preview (an outline for DXF
 * and SVG; the rows stay under it), and after writing the Written rows with
 * the destination and Show in folder.
 *
 * It also runs the panel's dry runs (`useFabricateDryRun`): latest wins, one
 * at a time, rerun whenever an option, the selection or the model changes.
 * Everything shown comes from the answer; nothing is computed here.
 */
import { useEffect, useMemo, useRef, type ReactNode } from "react";
import type { RpcParams } from "@rw/contracts";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { selectedComponentIds } from "../../state/slices/selection.ts";
import { Icon } from "../../shell/Icon.tsx";
import { Banner } from "../../ui/Banner.tsx";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { ExportWarnings } from "./ExportWarning.tsx";
import { latestWins, type LatestWins } from "./dryRun.ts";
import { FilesTable } from "./FilesTable.tsx";
import { useRowThumbs } from "./rowThumbs.ts";
import {
  componentIndex,
  destinationOf,
  dryRunParams,
  fileNamesOf,
  fileRows,
  folderLabel,
  IDLE_DRY,
  pageState,
  pageSubtitle,
  pageTitle,
  partRequest,
  PICK_PARTS,
  requestKey,
  skippedLine,
  skippedParts,
  subjectOf,
  type FileRow,
} from "./model.ts";
import "./fabricate.css";

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));

/**
 * Keeps `fabricate.dry` answering the panel's request: a dry run of the same
 * `export_file` call, sent only once the previous one has returned, and only
 * the latest state (R7.4). No component chosen: nothing is sent.
 */
export function useFabricateDryRun(store: AppStore, client: RpcLike): void {
  const projectId = useAppState(store, (s) => s.project.projectId);
  const components = useAppState(store, (s) => s.fabricate.components);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const hash = useAppState(store, (s) => s.project.snapshot?.evaluated?.model_hash ?? null);
  const runner = useRef<LatestWins<RpcParams<"export.file">> | null>(null);
  useEffect(() => {
    const fab = () => store.getState().fabricate;
    const r = latestWins(
      (params: RpcParams<"export.file">) => client.call("export.file", params),
      (key, outcome) => fab().setDry(outcome.ok ? { status: "ready", out: outcome.value, error: null, key } : { status: "error", out: null, error: message(outcome.error), key }),
      // The last answer stays on screen, marked as being worked out again.
      () => fab().setDry({ ...fab().dry, status: "computing", error: null }),
    );
    runner.current = r;
    return () => {
      r.dispose();
      runner.current = null;
    };
  }, [store, client]);
  const request = useMemo(() => partRequest(components, panel), [components, panel]);
  const key = requestKey(request, hash);
  useEffect(() => {
    const r = runner.current;
    if (r === null) return;
    if (request === null || key === null || projectId === null) {
      r.request(null, null);
      if (store.getState().fabricate.dry !== IDLE_DRY) store.getState().fabricate.setDry(IDLE_DRY);
      return;
    }
    // Back on the tab with the same question answered: nothing to ask.
    const dry = store.getState().fabricate.dry;
    if (dry.key === key && dry.status === "ready") return;
    r.request(key, { projectId, ...dryRunParams(request) });
    // `request` is `key`'s, so the key alone says when to ask again.
  }, [key, projectId]);
}

/** While Fabricate is the page, picking parts in the tree picks them for the panel too (R7.4: chips preselected from the tree selection). */
function useTreePicks(store: AppStore): void {
  const seq = useAppState(store, (s) => s.selection.seq);
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    const s = store.getState();
    if (s.selection.source !== "tree") return;
    const ids = selectedComponentIds(s.selection.refs);
    if (ids.length > 0 && ids.join() !== s.fabricate.components.join()) s.fabricate.setComponents(ids);
  }, [seq, store]);
}

/** What 3D preview (step 7.8) gets to draw: the centre's own preview area. */
export interface FabricatePreviewProps {
  store: AppStore;
  client: RpcLike;
}

export interface FabricatePageProps {
  store: AppStore;
  client: RpcLike;
  /** The 3D preview or 1:1 outline; without one the view says it is not available here. */
  renderPreview?: ((props: FabricatePreviewProps) => ReactNode) | undefined;
  /** Reveals a written file in the file manager; absent where the host cannot (a browser). */
  showInFolder?: ((path: string) => Promise<void>) | undefined;
  onError?: ((message: string) => void) | undefined;
}

function ViewToggle({ store, flat }: { store: AppStore; flat: boolean }) {
  const view = useAppState(store, (s) => s.fabricate.view);
  const set = (v: "files" | "preview") => store.getState().fabricate.setView(v);
  const second = flat ? { id: "fabricate.view.outline", label: "Outline" } : { id: "fabricate.view.preview", label: "3D preview" };
  return (
    <div className="rw-fab-seg rw-fab-seg--view" role="group" aria-label="View">
      <button type="button" className="rw-fab-seg__button" data-testid="fabricate.view.files" aria-pressed={view === "files"} onClick={() => set("files")}>
        Files
      </button>
      <button type="button" className="rw-fab-seg__button" data-testid={second.id} aria-pressed={view === "preview"} onClick={() => set("preview")}>
        {second.label}
      </button>
    </div>
  );
}

function Notes({ store, written }: { store: AppStore; written: boolean }) {
  const out = useAppState(store, (s) => (written ? (s.fabricate.result?.out ?? null) : s.fabricate.dry.out));
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const skipped = skippedParts(out, componentIndex(evaluated));
  if (skipped.length === 0) return null;
  return (
    <div className="rw-fab-skipnote" data-testid="fabricate.skipped-note" data-ids={skipped.map((s) => s.id).join(",")}>
      {skipped.map((s) => (
        <p key={s.id} className="rw-fab-note">
          <Icon name="info" size={16} />
          {skippedLine(s)}
        </p>
      ))}
    </div>
  );
}

function Warnings({ store }: { store: AppStore }) {
  const out = useAppState(store, (s) => s.fabricate.dry.out);
  return <ExportWarnings store={store} out={out} testId="fabricate.warning" className="rw-fab-banner" />;
}

/**
 * Whether the table under a preview says something the panel's file card
 * does not (mockups 04 to 06 and 08): one file that is ready is the card
 * again, so the preview takes the height; several files, or one with a
 * status of its own (Loose, Approximated), keep their rows.
 */
export function previewNeedsTable(rows: readonly FileRow[]): boolean {
  return rows.length !== 1 || rows[0]!.status !== "ready";
}

export function FabricatePage({ store, client, renderPreview, showInFolder, onError }: FabricatePageProps) {
  useFabricateDryRun(store, client);
  useTreePicks(store);
  const solidThumbs = useRowThumbs(store, client);
  const components = useAppState(store, (s) => s.fabricate.components);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const view = useAppState(store, (s) => s.fabricate.view);
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const exporting = useAppState(store, (s) => s.fabricate.exporting);
  const cancelled = useAppState(store, (s) => s.fabricate.cancelled);
  const result = useAppState(store, (s) => s.fabricate.result);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const index = useMemo(() => componentIndex(evaluated), [evaluated]);
  const flat = panel.format === "dxf" || panel.format === "svg";
  const state = pageState({ components: components.length, dry, exporting, written: result !== null, cancelled });
  const shownView = result !== null ? "files" : view === "preview" ? (flat ? "outline" : "preview") : "files";

  let head: ReactNode;
  let body: ReactNode;
  if (result !== null) {
    const files = fileNamesOf(result.out).length;
    const folder = destinationOf(result.out, result.written ?? undefined);
    const first = result.written?.[0];
    head = (
      <>
        <div className="rw-fab__titles">
          <h1 className="rw-page-title" data-testid="page.title">
            {pageTitle({ merge: false, written: files })}
          </h1>
          <p className="rw-fab__subtitle" data-testid="fabricate.result.folder" data-path={folder} title={folder}>
            <Icon name="folder" size={16} />
            {folderLabel(folder)}
          </p>
        </div>
        {showInFolder !== undefined && first !== undefined && (
          <button type="button" className="rw-button" data-testid="fabricate.result.show-in-folder" onClick={() => void showInFolder(first).catch((e: unknown) => onError?.(`Could not show the folder: ${message(e)}`))}>
            <Icon name="folder-open" size={18} />
            Show in folder
          </button>
        )}
      </>
    );
    body = (
      <>
        <FilesTable store={store} rows={fileRows(result.out, index, true)} index={index} state="written" merged={result.out.options?.merge === true} solidThumbs={solidThumbs} />
        <Notes store={store} written />
        <ExportWarnings store={store} out={result.out} testId="fabricate.warning" className="rw-fab-banner" />
      </>
    );
  } else {
    const out = dry.out;
    const files = out === null || dry.status === "error" ? null : fileNamesOf(out).length;
    head = (
      <>
        <div className="rw-fab__titles">
          <h1 className="rw-page-title" data-testid="page.title">
            {pageTitle({ merge: panel.merge, written: null })}
          </h1>
          <p className="rw-fab__subtitle" data-testid="fabricate.subtitle">
            {components.length === 0 ? "Nothing chosen" : pageSubtitle(subjectOf(index, components, panel.includeChildren), panel.format, files)}
          </p>
        </div>
        <ViewToggle store={store} flat={flat} />
      </>
    );
    const rows = out !== null && dry.status !== "error" ? fileRows(out, index, false) : null;
    // Under a preview, one ready file is the panel's card again: the preview takes its height.
    const table = rows !== null && (shownView === "files" || previewNeedsTable(rows)) ? <FilesTable store={store} rows={rows} index={index} state="ready" merged={panel.merge} dense={shownView !== "files"} solidThumbs={solidThumbs} /> : null;
    const preview =
      shownView === "files" ? null : renderPreview !== undefined ? (
        renderPreview({ store, client })
      ) : (
        <div className={shownView === "outline" ? "rw-fab-preview rw-fab-preview--outline" : "rw-fab-preview"} data-testid={shownView === "outline" ? "fabricate.outline" : "fabricate.preview"} data-state="disabled">
          <p className="rw-fab-note">{shownView === "outline" ? "The 1:1 outline is not available here." : "The 3D preview is not available here."}</p>
        </div>
      );
    body =
      components.length === 0 ? (
        <div className="rw-fab-empty">
          <Icon name="layers" size={28} />
          <p>{PICK_PARTS}</p>
        </div>
      ) : (
        <>
          {preview}
          {dry.status === "error" ? (
            <Banner tone="danger" className="rw-fab-banner" testId="fabricate.error">
              <DiagnosticText text={dry.error ?? "This export cannot be written."} />
            </Banner>
          ) : out === null ? (
            <div className="rw-fab-empty">
              <Icon name="spinner" size={24} className="rw-spin" />
              <p>Working out what will be written…</p>
            </div>
          ) : table === null ? null : (
            <div className="rw-fab__table" data-stale={dry.status === "computing" ? "true" : undefined}>
              {table}
            </div>
          )}
          {dry.status !== "error" && <Notes store={store} written={false} />}
          {dry.status !== "error" && <Warnings store={store} />}
        </>
      );
  }

  return (
    <section className="rw-fab" data-testid="fabricate-page" data-state={state} data-view={shownView} aria-busy={state === "computing" || state === "exporting"}>
      <header className="rw-fab__head">{head}</header>
      <div className="rw-fab__body">{body}</div>
    </section>
  );
}
