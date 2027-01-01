/**
 * The Fabricate page's 3D preview (R7.4, mockups 04, 05 and 08): the solids
 * the export will write, from `export.preview` (`previewFetch.ts`), in the
 * request's placement. `print` stands them on the bed of the dry run's size,
 * captioned with that size; `design` shows the body frame with its origin
 * marked and captioned. Dimension lines run along the part with the dry
 * run's sizes on them (`ExportOut.solids[].size_mm`): every number here is
 * the dry run's, never worked out on the page.
 *
 * Test ids and `data-*` are `fabricate-testids.md`'s; the element also
 * reports how long the last change took to reach the screen
 * (`data-change-ms`) and publishes a read-only bounding-box probe on
 * `window.__rwFabPreview` for the bar tooling.
 */
import { useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three/webgpu";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { AXIS_COLORS, gizmoAxes, type GizmoAxis } from "../../viewport/gizmo.ts";
import { bedFit, componentIndex, fmtBed, fmtLength, ofPart, ON_THE_BED, type ExportOut } from "./model.ts";
import { partNames } from "./customPart.ts";
import { hangingPieces } from "./pieces.ts";
import { usePreviewRequest } from "./previewFetch.ts";
import { buildPreviewScene, solidBounds, type Bounds, type PreviewScene } from "./previewScene.ts";
import { usePreviewUi, type PreviewUi } from "./previewUi.ts";
import { PreviewView, type PreviewBackend } from "./previewView.ts";
import { bedVerdict } from "./warningCopy.ts";
import { FitPhrases } from "./FitPhrases.tsx";
import { keptIn, labelBesideLine, labelOnLeader, labelSize } from "./overlayPlace.ts";
import "./preview.css";

const GIZMO_SIZE = 64;
const AXIS_NAME = ["X", "Y", "Z"] as const;

/** What the bar tooling reads (`app/e2e/capture/surfaces/s-fab-*.ts`). */
export interface FabPreviewProbe {
  state: string;
  placement: string;
  backend: PreviewBackend;
  /** Each drawn solid's bounds in its file's frame (mm, from the geometry). */
  bounds(): Record<string, Bounds>;
  /** The dry run's bounds for the same solids (mm). */
  dryBounds(): Record<string, Bounds>;
  /** Change to first frame (ms), the preview call (ms, bytes). */
  timing(): { changeMs: number | null; previewMs: number | null; previewBytes: number | null };
  /** Dimension labels as shown. */
  dimensions(): string[];
  caption(): string;
}

declare global {
  interface Window {
    __rwFabPreview?: FabPreviewProbe;
  }
}

type OutSolid = NonNullable<ExportOut["solids"]>[number];

/** The caption under the preview: the bed and its size (print), or where the origin is (design). Sizes are the dry run's. */
export function previewCaption(placement: "print" | "design", bedMm: readonly number[] | null, bedShown: boolean, part = false): string {
  if (placement === "design" && part) return "As drawn · in the part's own axes";
  if (placement === "design") return "Design position · origin at the nose tip, +X aft, +Z up";
  const how = part ? ON_THE_BED : "Print orientation";
  if (bedMm === null) return how;
  return bedShown ? `Print bed · ${fmtBed(bedMm)} mm` : `${how} · bed ${fmtBed(bedMm)} mm hidden`;
}

/** The dimension labels for the one solid shown: the dry run's size along X, Y and Z. */
export function dimensionLabels(solid: OutSolid | undefined): string[] {
  if (solid === undefined) return [];
  return solid.size_mm.map((v, k) => `${AXIS_NAME[k]} ${fmtLength(v)} mm`);
}

interface Overlay {
  dims: { x: number; y: number; text: string; axis: number }[];
  /** The origin's point, and its label held off the part on a short leader. */
  origin: { x: number; y: number; label: { x: number; y: number }; end: { x: number; y: number } } | null;
  gizmo: GizmoAxis[];
}

/** Air (px) between a dimension line and its label, and the origin's leader length. */
const DIM_GAP = 6;
const ORIGIN_LEADER = 26;

const NO_OVERLAY: Overlay = { dims: [], origin: null, gizmo: [] };

export function PartPreview({ store, client, ui }: { store: AppStore; client: RpcLike; ui: PreviewUi }) {
  const look = usePreviewUi(ui);
  const out = useAppState(store, (s) => s.fabricate.dry.out);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const list = useAppState(store, (s) => s.parts.list);
  const req = usePreviewRequest(store, client);
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewRef = useRef<PreviewView | null>(null);
  const [backend, setBackend] = useState<PreviewBackend>("pending");
  const [shown, setShown] = useState<{ key: string; changeMs: number } | null>(null);
  const [overlay, setOverlay] = useState<Overlay>(NO_OVERLAY);
  const [buildError, setBuildError] = useState<string | null>(null);

  const placement = out?.options?.placement ?? "print";
  const bedMm = out?.options?.bed_mm ?? null;
  const answer = req.answer;
  // The one file on show, when there is one: its solid's dry-run sizes label the dimension lines.
  const single = useMemo(() => {
    const solids = answer?.preview.solids ?? [];
    if (solids.length !== 1) return undefined;
    return out?.solids?.find((s) => s.name === solids[0]!.name);
  }, [answer, out]);
  const labels = dimensionLabels(single);

  // The renderer lives as long as the element.
  useEffect(() => {
    const canvas = canvasRef.current;
    const host = hostRef.current;
    if (canvas === null || host === null) return;
    const view = new PreviewView(canvas);
    viewRef.current = view;
    const ro = new ResizeObserver(() => view.resize(host.clientWidth, host.clientHeight));
    ro.observe(host);
    view.resize(host.clientWidth, host.clientHeight);
    void view.init().then((b) => setBackend(b));
    return () => {
      ro.disconnect();
      view.dispose();
      viewRef.current = null;
    };
  }, []);

  // A new answer: a new scene, framed; ready two frames after it is drawn.
  useEffect(() => {
    const view = viewRef.current;
    if (view === null || backend === "pending" || backend === "none" || answer === null || req.key === null) return;
    let scene: PreviewScene;
    try {
      scene = buildPreviewScene({ solids: answer.preview.solids, placement, files: out?.files?.map((f) => ({ solids: f.solids ?? [] })), bedMm, dimensions: answer.preview.solids.length === 1 });
      setBuildError(null);
    } catch (e) {
      setBuildError(e instanceof Error ? e.message : String(e));
      return;
    }
    view.setScene(scene, placement);
    view.setLook(ui.get());
    const key = req.key;
    const changedAt = req.changedAt;
    let live = true;
    const off = view.onFrame(() => {
      off();
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (!live) return;
          const changeMs = Math.round(performance.now() - changedAt);
          setShown({ key, changeMs });
          console.info(`fabricate preview: change to preview ${changeMs} ms (export.preview ${answer.ms} ms, ${answer.bytes} bytes, ${answer.preview.solids.length} solids)`);
        }),
      );
    });
    return () => {
      live = false;
      off();
    };
    // `ui` is read once here; later looks go through the next effect.
  }, [answer, backend, placement, bedMm, out?.files]);

  useEffect(() => {
    viewRef.current?.setLook(look);
  }, [look]);

  // Labels, origin and gizmo follow the camera.
  useEffect(() => {
    const view = viewRef.current;
    if (view === null) return;
    return view.onFrame(() => {
      const scene = view.current;
      if (scene === null) return;
      scene.frame.updateMatrixWorld(true);
      const toWorld = (p: readonly number[]) => new THREE.Vector3(p[0], p[1], p[2]).applyMatrix4(scene.frame.matrixWorld);
      // Labels go beside their line or point on the side away from the part's projected centre, never on its edge.
      const c = scene.box.getCenter(new THREE.Vector3());
      const centre = view.project(toWorld([c.x, c.y, c.z]));
      const dims = look.dimensions
        ? scene.dimensions.flatMap((d) => {
            const text = labels[d.axis];
            if (text === undefined) return [];
            const a = view.project(toWorld(d.a));
            const b = view.project(toWorld(d.b));
            if (a.z > 1 || b.z > 1) return [];
            const at = labelBesideLine(a, b, centre, labelSize(text), DIM_GAP);
            const host = hostRef.current;
            const { x, y } = host === null ? at : keptIn(at, labelSize(text), { w: host.clientWidth, h: host.clientHeight });
            return [{ x, y, text, axis: d.axis }];
          })
        : [];
      const p = placement === "design" ? view.project(toWorld([0, 0, 0])) : null;
      const o = p === null || p.z > 1 ? null : { x: p.x, y: p.y, ...labelOnLeader(p, centre, labelSize("Origin"), ORIGIN_LEADER) };
      setOverlay({ dims, origin: o, gizmo: gizmoAxes(view.basis(), GIZMO_SIZE) });
    });
  }, [backend, labels.join("|"), look.dimensions, placement]);

  const ready = shown !== null && shown.key === req.key && req.phase === "ready" && buildError === null;
  const state = backend === "none" ? "disabled" : req.phase === "error" || buildError !== null ? "error" : ready ? "ready" : "loading";
  const bedShown = placement === "print" && look.bed && bedMm !== null;
  const caption = previewCaption(placement, bedMm, bedShown, ofPart(out));
  // Loose pieces: which of them rest on the bed is read from the meshes on show, once they answer this request.
  const hanging = useMemo(() => {
    const fit = bedFit(out);
    return fit === null || !fit.fits || req.phase !== "ready" ? null : hangingPieces(fit.loose, answer?.preview.solids);
  }, [out, answer, req.phase]);
  const verdict = useMemo(() => bedVerdict(out, { index: componentIndex(evaluated), out, parts: partNames(list, evaluated) }, hanging), [out, evaluated, hanging, list]);
  const solidCount = answer?.preview.solids.length ?? 0;

  // The bar tooling's probe: reads, never drives.
  const probe = useRef<FabPreviewProbe | null>(null);
  probe.current = {
    state,
    placement,
    backend,
    bounds: () => (viewRef.current?.current ? solidBounds(viewRef.current.current) : {}),
    dryBounds: () => Object.fromEntries((out?.solids ?? []).map((s) => [s.name, { min: [...s.min_mm], max: [...s.max_mm] } as Bounds])),
    timing: () => ({ changeMs: shown?.changeMs ?? null, previewMs: answer?.ms ?? null, previewBytes: answer?.bytes ?? null }),
    dimensions: () => labels,
    caption: () => (verdict === null ? caption : `${caption} · ${verdict.text}`),
  };
  useEffect(() => {
    const p: FabPreviewProbe = {
      get state() {
        return probe.current!.state;
      },
      get placement() {
        return probe.current!.placement;
      },
      get backend() {
        return probe.current!.backend;
      },
      bounds: () => probe.current!.bounds(),
      dryBounds: () => probe.current!.dryBounds(),
      timing: () => probe.current!.timing(),
      dimensions: () => probe.current!.dimensions(),
      caption: () => probe.current!.caption(),
    };
    window.__rwFabPreview = p;
    return () => {
      if (window.__rwFabPreview === p) delete window.__rwFabPreview;
    };
  }, []);

  const c = GIZMO_SIZE / 2;
  return (
    <div
      className="rw-fab-preview rw-fab-3d"
      data-testid="fabricate.preview"
      data-state={state}
      data-placement={placement}
      data-bed={bedShown ? "on" : "off"}
      data-solids={solidCount}
      data-backend={backend}
      data-change-ms={shown?.changeMs ?? undefined}
      data-preview-ms={answer?.ms ?? undefined}
      aria-busy={state === "loading"}
    >
      <div className="rw-fab-3d__stage" ref={hostRef} data-stale={state === "loading" && answer !== null ? "true" : undefined}>
        <canvas ref={canvasRef} className="rw-fab-3d__canvas" aria-label={`3D preview of ${solidCount} solid${solidCount === 1 ? "" : "s"}`} />
      </div>
      {state === "ready" &&
        overlay.dims.map((d) => (
          <span key={d.axis} className="rw-fab-3d__dim" data-testid="fabricate.preview.dimension" data-axis={AXIS_NAME[d.axis]} style={{ left: d.x, top: d.y }}>
            {d.text}
          </span>
        ))}
      {state === "ready" && overlay.origin !== null && (
        <>
          <svg className="rw-fab-3d__leader" aria-hidden>
            <line x1={overlay.origin.x} y1={overlay.origin.y} x2={overlay.origin.end.x} y2={overlay.origin.end.y} />
          </svg>
          <span className="rw-fab-3d__origin" data-testid="fabricate.preview.origin" style={{ left: overlay.origin.label.x, top: overlay.origin.label.y }}>
            Origin
          </span>
        </>
      )}
      {state === "ready" && overlay.gizmo.length > 0 && (
        <svg className="rw-fab-3d__gizmo" width={GIZMO_SIZE} height={GIZMO_SIZE} role="img" aria-label="Axes: X red, Y green, Z blue">
          {overlay.gizmo.map((a) => (
            <g key={a.axis}>
              <line x1={c} y1={c} x2={a.x} y2={a.y} stroke={a.color} strokeWidth={1.6} />
              <text x={a.x + (a.x >= c ? 4 : -4)} y={a.y + (a.y >= c ? 9 : -3)} fill={AXIS_COLORS[a.axis]} textAnchor={a.x >= c ? "start" : "end"}>
                {a.axis}
              </text>
            </g>
          ))}
        </svg>
      )}
      <p className="rw-fab-3d__caption" data-testid="fabricate.preview.caption">
        {caption}
        {verdict !== null && (
          <>
            {" · "}
            <span className="rw-fab-3d__fit" data-testid="fabricate.preview.fit" data-fits={verdict.state === "fits" ? "true" : verdict.state === "loose" ? "partial" : "false"}>
              <FitPhrases parts={verdict.parts} iconSize={14} />
            </span>
          </>
        )}
        {answer?.preview.coarsened === true && <span className="rw-fab-3d__coarse"> · Drawn coarser than the export to fit the preview</span>}
      </p>
      {state === "loading" && (
        <span className="rw-fab-3d__status" role="status">
          <Icon name="spinner" size={20} className="rw-spin" />
          {answer === null ? "Building the preview…" : "Updating…"}
        </span>
      )}
      {state === "error" && (
        <p className="rw-fab-3d__status rw-fab-3d__status--error" role="status">
          <Icon name="alert" size={18} />
          {buildError ?? req.error ?? "The preview could not be drawn."}
        </p>
      )}
      {state === "disabled" && (
        <p className="rw-fab-3d__status" role="status">
          The 3D preview needs WebGPU or WebGL here.
        </p>
      )}
    </div>
  );
}
