/**
 * The Files rows' thumbnails (R7.4, mockups 07 and 09): pictures of the
 * solids the export writes, from one `export.preview` call for the whole
 * batch, rendered offscreen (`render/solidThumbs.ts`). Keyed by solid name
 * (`ExportOut.solids[].name`, which `FileRow.solid` carries).
 *
 * The preview is the 3D preview's own request (`solidsRequest`): STL for
 * STL, STEP, DXF and SVG (the same solids under the same names; a DXF or SVG
 * preview carries an outline, not solids), 3MF for 3MF. Each picture frames
 * its solid alone, so 3MF's bed layout does not show. One call serves the
 * rows and the 3D view; switching among STL, STEP and the outlines asks
 * nothing new, and the written result reuses the dry run's pictures. Asked
 * only once the dry run has answered, so a request the sidecar refuses is
 * never previewed.
 *
 * When there is no picture (no WebGPU, a failed preview, a solid with an
 * empty mesh) the table keeps the model's part thumbnail.
 */
import { useEffect, useMemo, useState } from "react";
import type { ExportPreview, RpcParams } from "@rw/contracts";
import { previewTriangles } from "../../render/meshGeometry.ts";
import { renderSolidThumbs } from "../../render/solidThumbs.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { exportBasis } from "./customPart.ts";
import { partRequest, requestKey } from "./model.ts";
import { clearPreviews, fetchPreview, solidsRequest } from "./previewFetch.ts";

export interface RowThumbs {
  /** `loading` while asked or rendering; `ready` with pictures; `fallback` when none could be made. */
  state: "idle" | "loading" | "ready" | "fallback";
  /** Solid name to PNG data URL. */
  urls: Readonly<Record<string, string>>;
  /** The preview call: wall time (ms), serialised response size (bytes), triangles over all solids. */
  previewMs: number | null;
  previewBytes: number | null;
  triangles: number | null;
  /** Rendering every thumbnail (ms). */
  renderMs: number | null;
}

export const NO_THUMBS: RowThumbs = { state: "idle", urls: {}, previewMs: null, previewBytes: null, triangles: null, renderMs: null };

/** The last few batches, so the result view, a format switch and coming back to the tab ask nothing again. */
const CACHE_SIZE = 4;
const cache = new Map<string, Promise<RowThumbs>>();

function remember(key: string, p: Promise<RowThumbs>): Promise<RowThumbs> {
  cache.delete(key);
  cache.set(key, p);
  while (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value!);
  return p;
}

/** Forgets every cached batch (tests). */
export function clearRowThumbs(): void {
  cache.clear();
  clearPreviews();
}

/** The preview call behind the row thumbnails: `solidsRequest`, the 3D preview's request. */
export function thumbsParams(projectId: string, request: NonNullable<ReturnType<typeof partRequest>>): RpcParams<"export.preview"> {
  return { projectId, ...request };
}

async function fetchThumbs(client: RpcLike, key: string, params: RpcParams<"export.preview">, onPartial: (t: RowThumbs) => void): Promise<RowThumbs> {
  try {
    // Shared with the 3D preview, which asks the same question (`previewFetch.ts`).
    const { preview, ms: previewMs, bytes: previewBytes }: { preview: ExportPreview; ms: number; bytes: number } = await fetchPreview(client, key, params);
    const triangles = preview.solids.reduce((n, s) => n + previewTriangles(s), 0);
    const base = { previewMs, previewBytes, triangles };
    const urls: Record<string, string> = {};
    const t1 = performance.now();
    const rendered = await renderSolidThumbs(preview.solids, (name, url) => {
      urls[name] = url;
      onPartial({ ...base, state: "loading", urls: { ...urls }, renderMs: null });
    });
    const renderMs = Math.round(performance.now() - t1);
    console.info(`fabricate thumbnails: export.preview ${previewMs} ms, ${previewBytes} bytes, ${preview.solids.length} solids, ${triangles} triangles; rendered ${rendered} in ${renderMs} ms`);
    return { ...base, state: rendered > 0 ? "ready" : "fallback", urls, renderMs };
  } catch (e) {
    console.warn("fabricate thumbnails:", e);
    return { ...NO_THUMBS, state: "fallback" };
  }
}

/** The row thumbnails of the panel's current request (see the module doc). The page and the panel's file cards share one call; without a client there are none. */
export function useRowThumbs(store: AppStore, client: RpcLike | null): RowThumbs {
  const projectId = useAppState(store, (s) => s.project.projectId);
  const components = useAppState(store, (s) => s.fabricate.components);
  const part = useAppState(store, (s) => s.fabricate.part);
  const at = useAppState(store, (s) => s.fabricate.at);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const hash = useAppState(store, (s) => exportBasis(s, s.fabricate.part));
  const answered = useAppState(store, (s) => s.fabricate.dry.status === "ready" || s.fabricate.result !== null);
  const request = useMemo(() => solidsRequest(components, panel, part, at), [components, panel, part, at]);
  const key = projectId === null ? null : requestKey(request, hash);
  const [thumbs, setThumbs] = useState<{ key: string | null; value: RowThumbs }>({ key: null, value: NO_THUMBS });
  useEffect(() => {
    if (client === null || key === null || request === null || projectId === null || !answered) return;
    let live = true;
    const show = (value: RowThumbs) => {
      // Pictures of the previous batch stay until this one's land: most solids keep their names.
      if (live) setThumbs((prev) => ({ key, value: { ...value, urls: { ...(prev.key === key ? {} : prev.value.urls), ...value.urls } } }));
    };
    let p = cache.get(key);
    if (p === undefined) {
      show({ ...NO_THUMBS, state: "loading" });
      p = remember(key, fetchThumbs(client, key, thumbsParams(projectId, request), show));
      // A failed call is not remembered: the next visit asks again.
      void p.then((t) => {
        if (t.previewMs === null && cache.get(key) === p) cache.delete(key);
      });
    }
    void p.then((t) => {
      if (live) setThumbs({ key, value: t });
    });
    return () => {
      live = false;
    };
    // `request` and `projectId` are in `key`.
  }, [key, answered, client]);
  return thumbs.value;
}
