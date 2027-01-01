/**
 * Camera auto-fit placement (concept 01): given the model's projected
 * footprint (screen rectangles), find the largest image scale and the
 * alignment inside the fit rect that keeps every footprint rectangle clear of
 * the occluders (inspector strip, gizmo). The model may pass under an
 * occluder's bottom edge (the aft end below the inspector). Pure; screen px.
 */

export interface FitRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface FitPlacement {
  /** Image scale relative to the footprint as given (<= the rect-limited scale). */
  scale: number;
  /** Alignment of the scaled footprint inside the rect's slack (0..1). */
  ax: number;
  ay: number;
  /** A clear placement was found. */
  clear: boolean;
}

export function unionRect(rs: readonly FitRect[]): FitRect | null {
  if (rs.length === 0) return null;
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const r of rs) {
    x0 = Math.min(x0, r.x);
    y0 = Math.min(y0, r.y);
    x1 = Math.max(x1, r.x + r.w);
    y1 = Math.max(y1, r.y + r.h);
  }
  return { x: x0, y: y0, w: Math.max(1, x1 - x0), h: Math.max(1, y1 - y0) };
}

export function rectsTouch(a: FitRect, b: FitRect, gap: number): boolean {
  return a.x < b.x + b.w + gap && b.x < a.x + a.w + gap && a.y < b.y + b.h + gap && b.y < a.y + a.h + gap;
}

/** Translation (px) that puts the footprint union `b` at alignment (ax, ay) in `rect`; centred on an axis without slack. */
export function alignOffset(b: FitRect, rect: FitRect, ax: number, ay: number): [number, number] {
  const sx = rect.w - b.w;
  const sy = rect.h - b.h;
  const tx = sx >= 0 ? rect.x + sx * ax - b.x : rect.x + sx / 2 - b.x;
  const ty = sy >= 0 ? rect.y + sy * ay - b.y : rect.y + sy / 2 - b.y;
  return [tx, ty];
}

/** Whether the footprint translated by (tx, ty) keeps `clearance` from every occluder. */
export function footprintClear(fp: readonly FitRect[], tx: number, ty: number, occluders: readonly FitRect[], clearance: number): boolean {
  for (const r of fp) {
    const m = { x: r.x + tx, y: r.y + ty, w: r.w, h: r.h };
    for (const o of occluders) if (rectsTouch(m, o, clearance)) return false;
  }
  return true;
}

/** Alignment grid, nearest to the preferred alignment first (deterministic). */
function alignments(steps: number, prefer: readonly [number, number], stepsY = steps): [number, number][] {
  const out: [number, number][] = [];
  for (let i = 0; i <= steps; i++) for (let j = 0; j <= stepsY; j++) out.push([i / steps, j / stepsY]);
  const d = (a: [number, number]) => Math.hypot(a[0] - prefer[0], a[1] - prefer[1]);
  return out.sort((a, b) => d(a) - d(b) || a[1] - b[1] || a[0] - b[0]);
}

/** How much of the view's width, and at most of its height, what is in focus takes: the rest is what is next to it. */
export const FOCUS_SHARE = { w: 0.56, h: 0.5 } as const;

/** What the rest of the rocket keeps from the occluders (px), so that a panel does not seem to rest on it, and how small the focus may get for it. */
const REST_GAPS = [[24, 0.9], [10, 0.75], [0, 0.5]] as const;
/** And from one at the foot of the view: a row of names goes between. */
const NAMES_GAP = 33;

/** The middle, from top to bottom, of what the occluders at the head and the foot of the view leave free: between that of all its width and that of where they leave least. */
function freeMiddle(view: { w: number; h: number }, occluders: readonly FitRect[]): number {
  let sum = 0;
  let n = 0;
  let least = { free: Infinity, at: view.h / 2 };
  for (let i = 0; i < 48; i++) {
    const x = ((i + 0.5) / 48) * view.w;
    let [top, foot] = [0, view.h];
    for (const o of occluders) {
      if (x < o.x || x > o.x + o.w) continue;
      if (o.y + o.h >= view.h) foot = Math.min(foot, o.y);
      else top = Math.max(top, o.y + o.h);
    }
    if (foot <= top) continue;
    const at = (top + foot) / 2;
    if (foot - top < least.free) least = { free: foot - top, at };
    sum += at;
    n++;
  }
  return n > 0 ? (sum / n + least.at) / 2 : view.h / 2;
}

const within = (r: FitRect, w: number, h: number): FitRect | null => {
  const x = Math.max(0, r.x);
  const y = Math.max(0, r.y);
  const out = { x, y, w: Math.min(w, r.x + r.w) - x, h: Math.min(h, r.y + r.h) - y };
  return out.w > 0 && out.h > 0 ? out : null;
};

/**
 * Where to put a part of the model (`focus`) that is to be seen close up. The
 * rest of it (`all`) may run out of the view, and what of it stays in the view
 * is kept from under the occluders too where that can be; `scale` is at most 1.
 * It lies in the middle of what the occluders leave of the view's height.
 */
export function focusPlacement(focus: readonly FitRect[], all: readonly FitRect[], rect: FitRect, view: { w: number; h: number }, occluders: readonly FitRect[], clearance: number): FitPlacement {
  const b = unionRect(focus);
  if (!b) return { scale: 1, ax: 0.5, ay: 0.5, clear: true };
  const middle = freeMiddle(view, occluders);
  for (const [rest, gap, least] of [...REST_GAPS.map(([g, s]) => [all, g, s] as const), [[], 0, 0.5] as const]) {
    const kept = occluders.map((o) => (gap > 0 && o.y > 0 && o.y + o.h >= view.h ? { ...o, y: o.y - NAMES_GAP + gap } : o));
    for (let scale = 1; scale > least; scale -= 0.02) {
      const at = (r: FitRect): FitRect => ({ x: (r.x - b.x) * scale, y: (r.y - b.y) * scale, w: r.w * scale, h: r.h * scale });
      const [near, far] = [focus.map(at), rest.map(at)];
      const ub = { x: 0, y: 0, w: b.w * scale, h: b.h * scale };
      // Off the middle toward the nose: of a rocket's parts the ones behind are the larger.
      const level = (middle - ub.h / 2 - rect.y) / Math.max(1, rect.h - ub.h);
      for (const [ax, ay] of alignments(8, [0.4, Math.min(1, Math.max(0, level))], 48)) {
        const [tx, ty] = alignOffset(ub, rect, ax, ay);
        const seen = far.flatMap((r) => within({ ...r, x: r.x + tx, y: r.y + ty }, view.w, view.h) ?? []);
        if (footprintClear(near, tx, ty, occluders, clearance) && footprintClear(seen, 0, 0, kept, gap)) return { scale, ax, ay, clear: true };
      }
    }
  }
  return { scale: 1, ax: 0.5, ay: 0.5, clear: false };
}

/** How small the whole model may get, of what fits the rect, before it is left to lie under a panel. */
const LEAST = 0.35;

/**
 * Largest scale in [minScale, rect-limited] (bisection) at which some
 * alignment is clear, and below that only where nothing else is; the footprint is scaled about its own origin (exact for
 * an orthographic image, close for a narrow perspective one).
 */
export function fitPlacement(
  fp: readonly FitRect[],
  rect: FitRect,
  occluders: readonly FitRect[],
  clearance: number,
  opts: { minScale?: number; steps?: number; prefer?: readonly [number, number] } = {},
): FitPlacement {
  const b = unionRect(fp);
  if (!b) return { scale: 1, ax: 0.5, ay: 0.5, clear: true };
  const maxScale = Math.min(rect.w / b.w, rect.h / b.h);
  const minScale = Math.min(maxScale, opts.minScale ?? 0.55 * maxScale);
  let grid = alignments(opts.steps ?? 16, opts.prefer ?? [0.5, 0.5]);
  const tryScale = (s: number): [number, number] | null => {
    const scaled = fp.map((r) => ({ x: (r.x - b.x) * s, y: (r.y - b.y) * s, w: r.w * s, h: r.h * s }));
    const ub = { x: 0, y: 0, w: b.w * s, h: b.h * s };
    for (const [ax, ay] of grid) {
      const [tx, ty] = alignOffset(ub, rect, ax, ay);
      if (footprintClear(scaled, tx, ty, occluders, clearance)) return [ax, ay];
    }
    return null;
  };
  const top = tryScale(maxScale);
  if (top) return { scale: maxScale, ax: top[0], ay: top[1], clear: true };
  let lo = minScale;
  let best = tryScale(lo);
  if (!best && opts.minScale === undefined) {
    // A low strip under a tall panel: smaller still, and looked for more closely from top to bottom.
    lo = LEAST * maxScale;
    grid = alignments(opts.steps ?? 16, opts.prefer ?? [0.5, 0.5], 48);
    best = tryScale(lo);
  }
  if (!best) return { scale: maxScale, ax: 0.5, ay: 0.5, clear: false };
  let hi = maxScale;
  for (let i = 0; i < 12; i++) {
    const mid = (lo + hi) / 2;
    const a = tryScale(mid);
    if (a) {
      lo = mid;
      best = a;
    } else hi = mid;
  }
  return { scale: lo, ax: best[0], ay: best[1], clear: true };
}
