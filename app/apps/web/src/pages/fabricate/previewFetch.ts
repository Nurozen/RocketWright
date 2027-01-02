/**
 * One `export.preview` call per question (R7.4, deviation 14): the Files
 * rows' thumbnails (`rowThumbs.ts`) and the 3D preview (`PartPreview.tsx`)
 * ask the same request (`solidsRequest`), so they share the answer instead of
 * making the sidecar, which runs one command at a time, mesh the selection
 * twice. Options that change no geometry are left out of it.
 *
 * Keyed by the request and what it is asked of (`requestKey`, `exportBasis`),
 * since the answers outlive the project they are of; a failed call is
 * forgotten, so the next visit asks again. The last few answers are kept so
 * a format switch, the result view or coming back to the tab asks nothing.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import type { ExportPreview, RpcParams } from "@rw/contracts";
import type { RpcLike } from "../../state/rpc.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { failureText } from "../../state/writeWords.ts";
import { exportBasis } from "./customPart.ts";
import { partRequest, requestKey, type PanelOptions } from "./model.ts";

export interface PreviewAnswer {
  preview: ExportPreview;
  /** Wall time of the call (ms) and its serialised size (bytes). */
  ms: number;
  bytes: number;
}

const CACHE_SIZE = 6;
const cache = new Map<string, Promise<PreviewAnswer>>();

/** The preview for `key`, asked once while it is remembered. */
export function fetchPreview(client: RpcLike, key: string, params: RpcParams<"export.preview">): Promise<PreviewAnswer> {
  const hit = cache.get(key);
  if (hit !== undefined) {
    // Most recently used last.
    cache.delete(key);
    cache.set(key, hit);
    return hit;
  }
  const p = (async () => {
    const t0 = performance.now();
    const preview: ExportPreview = await client.call("export.preview", params);
    return { preview, ms: Math.round(performance.now() - t0), bytes: JSON.stringify(preview).length };
  })();
  cache.set(key, p);
  while (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value!);
  p.catch(() => {
    if (cache.get(key) === p) cache.delete(key);
  });
  return p;
}

/** Forgets every remembered answer (tests). */
export function clearPreviews(): void {
  cache.clear();
}

export type PreviewPhase = "idle" | "loading" | "ready" | "error";

export interface PreviewRequestState {
  phase: PreviewPhase;
  /** The answer on show: the latest, or the previous one while the next is asked. */
  answer: PreviewAnswer | null;
  /** The request it answers (`requestKey`), null with nothing chosen. */
  key: string | null;
  /** `performance.now()` when the question last changed: the change-to-preview clock starts here. */
  changedAt: number;
  error: string | null;
}

const IDLE: PreviewRequestState = { phase: "idle", answer: null, key: null, changedAt: 0, error: null };

/**
 * The panel less what only judges the solids: the bed and the thinnest wall
 * feed the dry run's warnings, never a mesh (`rw-solid` `diag.rs`; 3MF lays
 * its solids out by their own sizes, not the bed's). Left out of the preview
 * request, so changing them asks nothing new.
 */
export function geometryPanel(panel: PanelOptions): PanelOptions {
  return { ...panel, minWall: null, bed: null };
}

/**
 * The solids the export writes, as one preview: STL for STL and STEP (the
 * same solids under the same names), 3MF for 3MF (its bed layout). The 3D
 * preview and the row thumbnails both ask this, so one call serves both. A
 * custom part's STEP file is asked as itself: it has its bodies as one solid.
 */
export function solidsRequest(components: readonly string[], panel: PanelOptions, part: string | null = null, at: string | null = null): ReturnType<typeof partRequest> {
  const own = panel.format === "3mf" || (part !== null && panel.format === "step");
  return partRequest(components, { ...geometryPanel(panel), format: own ? panel.format : "stl" }, part, at);
}

/** The preview request for the panel's state: the solids (`solidsRequest`), or the outline for DXF and SVG. */
export function previewRequest(components: readonly string[], panel: PanelOptions, part: string | null = null, at: string | null = null): ReturnType<typeof partRequest> {
  const flat = panel.format === "dxf" || panel.format === "svg";
  return flat ? partRequest(components, geometryPanel(panel), part, at) : solidsRequest(components, panel, part, at);
}

/**
 * The `export.preview` answer for the panel's current request, asked once
 * the dry run has answered (so a request the sidecar refuses is never
 * previewed) and shared with the row thumbnails.
 */
export function usePreviewRequest(store: AppStore, client: RpcLike): PreviewRequestState {
  const projectId = useAppState(store, (s) => s.project.projectId);
  const components = useAppState(store, (s) => s.fabricate.components);
  const part = useAppState(store, (s) => s.fabricate.part);
  const at = useAppState(store, (s) => s.fabricate.at);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const hash = useAppState(store, (s) => exportBasis(s, s.fabricate.part));
  const dry = useAppState(store, (s) => s.fabricate.dry);
  const request = useMemo(() => previewRequest(components, panel, part, at), [components, panel, part, at]);
  const key = projectId === null ? null : requestKey(request, hash);
  // The dry run of this very request (not the one before it) has answered.
  const dryKey = useMemo(() => requestKey(partRequest(components, panel, part, at), hash), [components, panel, part, at, hash]);
  const dryStatus = dry.status === "error" ? "error" : dry.status === "ready" && dry.key === dryKey ? "ready" : "computing";
  // When the question last changed (stamped as the change commits): the change-to-preview clock.
  const changed = useRef<{ key: string | null; at: number }>({ key: null, at: 0 });
  const [state, setState] = useState<PreviewRequestState>(IDLE);
  useEffect(() => {
    if (changed.current.key !== key) changed.current = { key, at: performance.now() };
    if (key === null || request === null || projectId === null) {
      setState(IDLE);
      return;
    }
    const changedAt = changed.current.at;
    if (dryStatus === "error") {
      setState((prev) => ({ ...prev, phase: "error", key, changedAt, error: "This export cannot be written, so there is nothing to preview." }));
      return;
    }
    if (dryStatus !== "ready") {
      // A change the preview does not ask about (the bed, the thinnest wall) keeps the answer on show.
      setState((prev) => (prev.phase === "ready" && prev.key === key ? prev : { ...prev, phase: "loading", key, changedAt, error: null }));
      return;
    }
    let live = true;
    setState((prev) => ({ ...prev, phase: "loading", key, changedAt, error: null }));
    fetchPreview(client, key, { projectId, ...request }).then(
      (answer) => {
        if (live) setState({ phase: "ready", answer, key, changedAt, error: null });
      },
      (e: unknown) => {
        if (live) setState((prev) => ({ ...prev, phase: "error", key, changedAt, error: failureText(e) }));
      },
    );
    return () => {
      live = false;
    };
    // `request` and `projectId` are in `key`.
  }, [key, dryStatus, client]);
  return state;
}
