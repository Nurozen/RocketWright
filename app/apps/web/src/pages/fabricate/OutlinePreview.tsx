/**
 * The Fabricate page's outline view for DXF and SVG (R7.4, mockup 06): the
 * 1:1 cutting outline `export.preview` returns as SVG (R5.4), drawn on a
 * millimetre drawing sheet with its layers told apart: the outer boundary is
 * the OUTLINE layer and every other closed path a HOLES path, as the DXF
 * writer puts them. The legend's counts are the dry run's entity census
 * (`ExportOut.files[].entities`) and the dimension callouts carry the dry
 * run's `size_mm`; both are marked as preview only, never in the file.
 *
 * Centre marks sit on the circles of the drawing, read from its own path
 * data (a full circle is written as two half arcs). Several parts come as
 * one sheet, each writer's `<path>` in a translated group (finding A10): the
 * contours, fill and marks are drawn where that translation puts them.
 */
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { fmtMm, layerCounts, type ExportOut } from "./model.ts";
import { usePreviewRequest } from "./previewFetch.ts";
import { usePreviewUi, type PreviewUi } from "./previewUi.ts";
import "./preview.css";

export interface OutlineDrawing {
  /** The drawing's viewBox (mm, y down). */
  box: { x: number; y: number; w: number; h: number };
  /** Each outline: its outer boundary and its holes, as path data, and where its groups move it on the sheet (mm). */
  outlines: { outer: string; holes: string[]; dx: number; dy: number }[];
}

export interface Circle {
  cx: number;
  cy: number;
  r: number;
}

const NUM = String.raw`([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)`;
const CIRCLE = new RegExp(String.raw`^M\s*${NUM}[ ,]+${NUM}\s*A\s*${NUM}[ ,]+${NUM}[ ,]+0[ ,]+1[ ,]+[01][ ,]+${NUM}[ ,]+${NUM}\s*A[^M]*$`, "i");

/** Splits path data into its closed subpaths (each starts with M). */
export function subpaths(d: string): string[] {
  return d
    .split(/(?=[Mm])/)
    .map((s) => s.trim())
    .filter((s) => s !== "");
}

/** The circle a subpath draws, when it is one (two half arcs from a point to its antipode), else null. */
export function circleOf(sub: string): Circle | null {
  const m = CIRCLE.exec(sub.replace(/[Zz]\s*$/, "").trim());
  if (m === null) return null;
  const [x0, y0, rx, , x1, y1] = [m[1], m[2], m[3], m[4], m[5], m[6]].map(Number) as [number, number, number, number, number, number];
  return { cx: (x0 + x1) / 2, cy: (y0 + y1) / 2, r: rx };
}

const TRANSLATE = new RegExp(String.raw`^translate\(\s*${NUM}(?:[\s,]+${NUM})?\s*\)`, "i");

/** The sum of the `translate`s in a `transform` list; null for any other transform, which the sheet does not draw. */
function translationOf(transform: string): [number, number] | null {
  let rest = transform.trim();
  let dx = 0;
  let dy = 0;
  while (rest !== "") {
    const m = TRANSLATE.exec(rest);
    if (m === null) return null;
    dx += Number(m[1]);
    dy += m[2] === undefined ? 0 : Number(m[2]);
    rest = rest.slice(m[0].length).replace(/^[\s,]+/, "");
  }
  return [dx, dy];
}

/** Reads the preview SVG: its viewBox and, per `<path>`, the first subpath as the outline and the rest as holes, with the translation of the path and its groups. Null for what it cannot place. */
export function parseOutlineSvg(svg: string): OutlineDrawing | null {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc.documentElement;
  if (root.nodeName.toLowerCase() !== "svg") return null;
  const vb = (root.getAttribute("viewBox") ?? "").trim().split(/[\s,]+/).map(Number);
  if (vb.length !== 4 || vb.some((v) => !Number.isFinite(v))) return null;
  const outlines: OutlineDrawing["outlines"] = [];
  for (const p of root.getElementsByTagName("path")) {
    const subs = subpaths(p.getAttribute("d") ?? "");
    if (subs.length === 0) continue;
    let dx = 0;
    let dy = 0;
    for (let at: Element | null = p; at !== null && at !== root; at = at.parentElement) {
      const t = translationOf(at.getAttribute("transform") ?? "");
      if (t === null) return null;
      dx += t[0];
      dy += t[1];
    }
    outlines.push({ outer: subs[0]!, holes: subs.slice(1), dx, dy });
  }
  return { box: { x: vb[0]!, y: vb[1]!, w: vb[2]!, h: vb[3]! }, outlines };
}

/** The drawing's circles where the sheet shows them: each outline's outer one (or null), and the marks' (every other circle). */
export function outlineCircles(drawing: OutlineDrawing): { outer: (Circle | null)[]; marks: Circle[] } {
  const at = (c: Circle | null, o: { dx: number; dy: number }): Circle | null => (c === null ? null : { cx: c.cx + o.dx, cy: c.cy + o.dy, r: c.r });
  const outer = drawing.outlines.map((o) => at(circleOf(o.outer), o));
  const marks = drawing.outlines.flatMap((o, i) => {
    const own = outer[i] ?? null;
    return [o.outer, ...o.holes].flatMap((d) => {
      const c = at(circleOf(d), o);
      return c === null || (own !== null && own.cx === c.cx && own.cy === c.cy && own.r === c.r) ? [] : [c];
    });
  });
  return { outer, marks };
}

/** Each outline's fill, outer boundary and holes, in its own translated group. */
export function OutlineShapes({ drawing }: { drawing: OutlineDrawing }): ReactNode {
  return drawing.outlines.map((o, i) => (
    <g key={`o-${i}`} transform={`translate(${o.dx} ${o.dy})`}>
      <path d={[o.outer, ...o.holes].join(" ")} fillRule="evenodd" className="rw-fab-sheet__fill" />
      <path d={o.outer} fill="none" stroke={OUTLINE_COLOR} strokeWidth={2} vectorEffect="non-scaling-stroke" data-testid="fabricate.outline.path" data-layer="OUTLINE" />
      {o.holes.map((h, j) => (
        <path key={j} d={h} fill="none" stroke={HOLE_COLOR} strokeWidth={1.6} vectorEffect="non-scaling-stroke" data-testid="fabricate.outline.path" data-layer="HOLES" />
      ))}
    </g>
  ));
}

/** The legend's layer lines from the dry run's census, summed over files: `OUTLINE · 1 circle`. */
export function layerLines(out: ExportOut | null): { layer: string; text: string }[] {
  return layerCounts((out?.files ?? []).flatMap((f) => f.entities ?? []));
}

/** Pixels per drawing millimetre for a viewBox `box` shown `meet` in `w` x `h` px. */
export function pxPerMm(box: { w: number; h: number }, w: number, h: number): number {
  return Math.max(1e-6, Math.min(w / Math.max(box.w, 1e-6), h / Math.max(box.h, 1e-6)));
}

/** Screen room (px) round the drawing: the callouts' lines and labels, or a plain border without them. */
export interface SheetMargins {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

/** The callouts' layout on screen (px): how far the dimension lines stand off the drawing, the label type and the air round it. */
export const CALLOUT = {
  /** Drawing edge to dimension line. */
  gap: 22,
  /** Extension lines and ticks run this far past the dimension line. */
  ext: 4,
  tick: 4,
  /** Dimension line to the near edge of its label. */
  labelGap: 7,
  /** Label type size, and the label's knockout box: its height and side padding. */
  font: 12,
  labelH: 17,
  labelPad: 5,
  /** Centre lines end this far short of a dimension line. */
  centreClear: 6,
} as const;

/** About a label's width (px) in 12 px type, with its knockout's padding. */
export const labelWidthPx = (text: string): number => Math.ceil(text.length * 7.2) + 2 * CALLOUT.labelPad;

/** The room the callouts take: the width line and its label under the drawing, the height line and its label to its right. */
export function calloutMargins(heightLabel: string | null): SheetMargins {
  if (heightLabel === null) return { left: 12, right: 12, top: 12, bottom: 12 };
  return { left: 12, right: CALLOUT.gap + CALLOUT.labelGap + labelWidthPx(heightLabel) + 10, top: 12, bottom: CALLOUT.gap + CALLOUT.labelGap + CALLOUT.labelH + 8 };
}

type Seg = { x1: number; y1: number; x2: number; y2: number };
type Rect = { x: number; y: number; w: number; h: number };

/** What the sheet draws round the drawing (drawing mm): dimension lines, their labels with the knockout behind each, and centre lines. */
export interface SheetCallouts {
  dims: Seg[];
  labels: { axis: "X" | "Y"; text: string; x: number; y: number; box: Rect }[];
  centres: Seg[];
}

/**
 * Lays out the callouts of a drawing `box` (mm, y down) at `scale` px/mm:
 * the overall width on a line under it with its label below the line, the
 * height on a line to its right with its label beyond, and centre lines
 * through each outer circle. Labels sit outside every line, so no centre
 * line, extension line or tick reaches them at any size or zoom; each
 * label also gets a knockout box so the grid stops at its edge. Centre lines
 * end `centreClear` px short of the dimension lines. `size` gives the
 * labels (the dry run's millimetres); null draws only centre lines.
 */
export function sheetCallouts(box: { x: number; y: number; w: number; h: number }, scale: number, circles: readonly (Circle | null)[], size: readonly [string, string] | null): SheetCallouts {
  const u = (p: number) => p / Math.max(scale, 1e-9);
  const yb = box.y + box.h + u(CALLOUT.gap);
  const xr = box.x + box.w + u(CALLOUT.gap);
  const dims: Seg[] = [];
  const labels: SheetCallouts["labels"] = [];
  if (size !== null) {
    const ext = u(CALLOUT.ext);
    const t = u(CALLOUT.tick);
    dims.push(
      { x1: box.x, y1: box.y + box.h + u(4), x2: box.x, y2: yb + ext },
      { x1: box.x + box.w, y1: box.y + box.h + u(4), x2: box.x + box.w, y2: yb + ext },
      { x1: box.x, y1: yb, x2: box.x + box.w, y2: yb },
      { x1: box.x - t, y1: yb + t, x2: box.x + t, y2: yb - t },
      { x1: box.x + box.w - t, y1: yb + t, x2: box.x + box.w + t, y2: yb - t },
      { x1: box.x + box.w + u(4), y1: box.y, x2: xr + ext, y2: box.y },
      { x1: box.x + box.w + u(4), y1: box.y + box.h, x2: xr + ext, y2: box.y + box.h },
      { x1: xr, y1: box.y, x2: xr, y2: box.y + box.h },
      { x1: xr - t, y1: box.y + t, x2: xr + t, y2: box.y - t },
      { x1: xr - t, y1: box.y + box.h + t, x2: xr + t, y2: box.y + box.h - t },
    );
    const h = u(CALLOUT.labelH);
    const wx = u(labelWidthPx(size[0]));
    const wy = u(labelWidthPx(size[1]));
    // Under the width line, centred on the drawing; beyond the height line, centred on it.
    const xTop = yb + u(CALLOUT.labelGap);
    const xc = box.x + box.w / 2;
    labels.push({ axis: "X", text: size[0], x: xc, y: xTop + h / 2, box: { x: xc - wx / 2, y: xTop, w: wx, h } });
    const yLeft = xr + u(CALLOUT.labelGap);
    const yc = box.y + box.h / 2;
    labels.push({ axis: "Y", text: size[1], x: yLeft + wy / 2, y: yc, box: { x: yLeft, y: yc - h / 2, w: wy, h } });
  }
  // Past each circle's edge by a quarter radius, 8 to 24 px, but short of the dimension lines when they are drawn.
  const xEnd = size === null ? Infinity : xr - u(CALLOUT.centreClear);
  const yEnd = size === null ? Infinity : yb - u(CALLOUT.centreClear);
  const centres = circles.flatMap((c) => {
    if (c === null) return [];
    const reach = c.r + Math.min(Math.max(c.r * 0.25, u(8)), u(24));
    return [
      { x1: c.cx - reach, y1: c.cy, x2: Math.min(c.cx + reach, xEnd), y2: c.cy },
      { x1: c.cx, y1: c.cy - reach, x2: c.cx, y2: Math.min(c.cy + reach, yEnd) },
    ];
  });
  return { dims, labels, centres };
}

/** Height (px) kept clear at the sheet's foot for its `1:1 · Millimetres` caption. */
const CAPTION_PX = 36;
/** The legend's inset from the sheet's top right corner (px), as `preview.css` places it, and the air kept beside it. */
const LEGEND_INSET = { top: 14, right: 16, air: 10 };

/**
 * Where the drawing goes on a `stage` px sheet (R7.4, mockup 06): as large as
 * the old 22 % border allowed, centred, with its callouts clear of the caption
 * and of the layers legend in the top right corner. When the centred drawing
 * would run under the legend it goes beside it or below it, whichever leaves
 * it larger, so a tall ring, a wide fin and a long strip all stay apart from
 * it. Returns the SVG viewBox (mm) that puts it there and the scale (px/mm).
 */
export function sheetView(box: { x: number; y: number; w: number; h: number }, stage: { w: number; h: number }, legend: { w: number; h: number }, m: SheetMargins): { view: { x: number; y: number; w: number; h: number }; scale: number } {
  const bw = Math.max(box.w, 1e-6);
  const bh = Math.max(box.h, 1e-6);
  const pad = Math.max(bw, bh) * 0.22;
  const cap = Math.min(stage.w / (bw + 2 * pad), stage.h / (bh + 2 * pad));
  type Region = { x0: number; y0: number; x1: number; y1: number };
  const fit = (r: Region) => {
    const s = Math.max(1e-6, Math.min(cap, (r.x1 - r.x0 - m.left - m.right) / bw, (r.y1 - r.y0 - m.top - m.bottom) / bh));
    const cw = bw * s + m.left + m.right;
    const ch = bh * s + m.top + m.bottom;
    const cx0 = r.x0 + (r.x1 - r.x0 - cw) / 2;
    const cy0 = r.y0 + (r.y1 - r.y0 - ch) / 2;
    return { s, ox: cx0 + m.left, oy: cy0 + m.top, rect: { x0: cx0, y0: cy0, x1: cx0 + cw, y1: cy0 + ch } };
  };
  const foot = stage.h - CAPTION_PX;
  const centred = fit({ x0: 0, y0: 0, x1: stage.w, y1: foot });
  const lx0 = stage.w - LEGEND_INSET.right - legend.w - LEGEND_INSET.air;
  const ly1 = LEGEND_INSET.top + legend.h + LEGEND_INSET.air;
  const underLegend = legend.w > 0 && legend.h > 0 && centred.rect.x1 > lx0 && centred.rect.y0 < ly1;
  let best = centred;
  if (underLegend) {
    const beside = fit({ x0: 0, y0: 0, x1: lx0, y1: foot });
    const below = fit({ x0: 0, y0: ly1, x1: stage.w, y1: foot });
    best = beside.s >= below.s ? beside : below;
  }
  const s = best.s;
  return { view: { x: box.x - best.ox / s, y: box.y - best.oy / s, w: stage.w / s, h: stage.h / s }, scale: s };
}

const OUTLINE_COLOR = "var(--rw-accent)";
const HOLE_COLOR = "#8fc7e8";
const DIM_COLOR = "var(--rw-text-secondary)";

export function OutlinePreview({ store, client, ui }: { store: AppStore; client: RpcLike; ui: PreviewUi }) {
  const look = usePreviewUi(ui);
  const out = useAppState(store, (s) => s.fabricate.dry.out);
  const req = usePreviewRequest(store, client);
  const svgText = req.answer?.preview.svg ?? null;
  const drawing = useMemo(() => (svgText === null ? null : parseOutlineSvg(svgText)), [svgText]);
  const hostRef = useRef<HTMLDivElement>(null);
  const legendRef = useRef<HTMLDivElement>(null);
  const [px, setPx] = useState({ w: 800, h: 600 });
  const [legendPx, setLegendPx] = useState({ w: 0, h: 0 });
  const [shown, setShown] = useState<{ key: string; changeMs: number } | null>(null);

  useEffect(() => {
    const host = hostRef.current;
    if (host === null) return;
    const legend = legendRef.current;
    const measure = () => {
      setPx({ w: host.clientWidth, h: host.clientHeight });
      if (legend !== null) setLegendPx((l) => (l.w === legend.offsetWidth && l.h === legend.offsetHeight ? l : { w: legend.offsetWidth, h: legend.offsetHeight }));
    };
    const ro = new ResizeObserver(measure);
    ro.observe(host);
    if (legend !== null) ro.observe(legend);
    measure();
    return () => ro.disconnect();
  }, []);

  // Ready once the drawing of this request is on screen.
  useEffect(() => {
    if (req.phase !== "ready" || drawing === null || req.key === null) return;
    const key = req.key;
    const changedAt = req.changedAt;
    let live = true;
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        if (!live) return;
        const changeMs = Math.round(performance.now() - changedAt);
        setShown({ key, changeMs });
        console.info(`fabricate outline: change to preview ${changeMs} ms (export.preview ${req.answer?.ms ?? "?"} ms)`);
      }),
    );
    return () => {
      live = false;
    };
  }, [req.phase, req.key, drawing]);

  const solids = out?.solids ?? [];
  const one = solids.length === 1 ? solids[0] : undefined;
  const layers = layerLines(out);
  const state = svgText === null && req.phase === "ready" ? "error" : req.phase === "error" ? "error" : shown !== null && shown.key === req.key && req.phase === "ready" && drawing !== null ? "ready" : "loading";

  // The sheet: the drawing with room round it for the callouts, clear of the legend and the caption.
  const heightLabel = look.dimensions && one !== undefined ? `${fmtMm(one.size_mm[1] ?? 0)} mm` : null;
  const sheet = useMemo(() => (drawing === null ? null : sheetView(drawing.box, px, legendPx, calloutMargins(heightLabel))), [drawing, px, legendPx, heightLabel]);
  const view = sheet?.view ?? null;
  const scale = sheet?.scale ?? 1;
  const u = (p: number) => p / scale; // screen px to drawing mm
  const { outer: outerCircles, marks } = drawing === null ? { outer: [], marks: [] } : outlineCircles(drawing);
  const sizes: readonly [string, string] | null = heightLabel === null || one === undefined ? null : [`${fmtMm(one.size_mm[0] ?? 0)} mm`, heightLabel];
  const callouts = drawing === null ? null : sheetCallouts(drawing.box, scale, outerCircles, sizes);

  return (
    <div className="rw-fab-preview rw-fab-sheet" data-testid="fabricate.outline" data-state={state} data-scale="1:1" data-change-ms={shown?.changeMs ?? undefined} data-preview-ms={req.answer?.ms ?? undefined} aria-busy={state === "loading"}>
      <div className="rw-fab-sheet__stage" ref={hostRef} data-grid={look.grid ? "on" : "off"} data-stale={state === "loading" && drawing !== null ? "true" : undefined}>
        {drawing !== null && view !== null && (
          <svg className="rw-fab-sheet__svg" viewBox={`${view.x} ${view.y} ${view.w} ${view.h}`} preserveAspectRatio="xMidYMid meet" role="img" aria-label="Cutting outline at 1:1, millimetres">
            {look.grid && (
              <>
                <defs>
                  <pattern id="rw-fab-grid-10" width={10} height={10} patternUnits="userSpaceOnUse" x={drawing.box.x} y={drawing.box.y}>
                    <path d="M 10 0 L 0 0 0 10" fill="none" className="rw-fab-sheet__grid" vectorEffect="non-scaling-stroke" />
                  </pattern>
                  <pattern id="rw-fab-grid-50" width={50} height={50} patternUnits="userSpaceOnUse" x={drawing.box.x} y={drawing.box.y}>
                    <path d="M 50 0 L 0 0 0 50" fill="none" className="rw-fab-sheet__grid rw-fab-sheet__grid--major" vectorEffect="non-scaling-stroke" />
                  </pattern>
                </defs>
                <rect x={view.x - view.w * 4} y={view.y - view.h * 4} width={view.w * 9} height={view.h * 9} fill="url(#rw-fab-grid-10)" />
                <rect x={view.x - view.w * 4} y={view.y - view.h * 4} width={view.w * 9} height={view.h * 9} fill="url(#rw-fab-grid-50)" />
              </>
            )}
            {/* Centre lines through each outer circle, past its edge and short of the dimension lines. */}
            {callouts !== null && callouts.centres.length > 0 && (
              <g className="rw-fab-sheet__centre" data-testid="fabricate.outline.centreline">
                {callouts.centres.map((l, i) => (
                  <line key={i} {...l} vectorEffect="non-scaling-stroke" />
                ))}
              </g>
            )}
            <OutlineShapes drawing={drawing} />
            {/* Centre marks on the holes. */}
            {marks.map((c, i) => (
              <g key={`cm-${i}`} className="rw-fab-sheet__mark">
                <line x1={c.cx - Math.min(c.r * 0.35, u(10))} y1={c.cy} x2={c.cx + Math.min(c.r * 0.35, u(10))} y2={c.cy} vectorEffect="non-scaling-stroke" />
                <line x1={c.cx} y1={c.cy - Math.min(c.r * 0.35, u(10))} x2={c.cx} y2={c.cy + Math.min(c.r * 0.35, u(10))} vectorEffect="non-scaling-stroke" />
              </g>
            ))}
            {callouts !== null && callouts.labels.length > 0 && <Callouts callouts={callouts} fontPx={CALLOUT.font} scale={scale} />}
          </svg>
        )}
      </div>
      <div className="rw-fab-sheet__legend" data-testid="fabricate.outline.layers" ref={legendRef}>
        <p className="rw-fab-sheet__legend-title">Layers</p>
        {layers.map((l) => (
          <p key={l.layer} className="rw-fab-sheet__layer" data-layer={l.layer}>
            <span className="rw-fab-sheet__swatch" style={{ background: l.layer === "OUTLINE" ? OUTLINE_COLOR : l.layer === "HOLES" ? HOLE_COLOR : DIM_COLOR }} aria-hidden />
            <span className="rw-fab-sheet__layer-name">{l.layer}</span>
            <span className="rw-fab-sheet__layer-count">{l.text}</span>
          </p>
        ))}
        {look.dimensions && one !== undefined && (
          <p className="rw-fab-sheet__layer rw-fab-sheet__layer--note" data-layer="dimensions">
            <span className="rw-fab-sheet__swatch rw-fab-sheet__swatch--dim" aria-hidden />
            <span>Dimensions · preview only, not in the file</span>
          </p>
        )}
      </div>
      <p className="rw-fab-3d__caption" data-testid="fabricate.outline.caption">
        1:1 · Millimetres
      </p>
      {state === "loading" && (
        <span className="rw-fab-3d__status" role="status">
          <Icon name="spinner" size={20} className="rw-spin" />
          {drawing === null ? "Drawing the outline…" : "Updating…"}
        </span>
      )}
      {state === "error" && (
        <p className="rw-fab-3d__status rw-fab-3d__status--error" role="status">
          <Icon name="alert" size={18} />
          {req.error ?? "The outline could not be drawn."}
        </p>
      )}
    </div>
  );
}

/** The dimension lines, then each label on its knockout (the grid and lines stop at its edge), with the dry run's sizes. */
function Callouts({ callouts, fontPx, scale }: { callouts: SheetCallouts; fontPx: number; scale: number }) {
  const fs = fontPx / Math.max(scale, 1e-9);
  return (
    <g className="rw-fab-sheet__dim" data-testid="fabricate.outline.dimensions">
      {callouts.dims.map((l, i) => (
        <line key={i} {...l} vectorEffect="non-scaling-stroke" />
      ))}
      {callouts.labels.map((l) => (
        <g key={l.axis} data-testid="fabricate.outline.label" data-axis={l.axis}>
          <rect className="rw-fab-sheet__knockout" x={l.box.x} y={l.box.y} width={l.box.w} height={l.box.h} rx={l.box.h / 4} />
          <text x={l.x} y={l.y} fontSize={fs} textAnchor="middle" dominantBaseline="central" data-axis={l.axis}>
            {l.text}
          </text>
        </g>
      ))}
    </g>
  );
}
