/** Where the words of what is under the pointer stand: beside it, off the face it is on. Pure, in canvas pixels. */
interface XY {
  x: number;
  y: number;
}
type Rect = XY & { w: number; h: number };

/** The corners of the smallest outline without a dent round some places (Andrew's monotone chain). */
export function hullOf(points: readonly XY[]): XY[] {
  const p = points.toSorted((a, b) => a.x - b.x || a.y - b.y);
  if (p.length < 3) return p;
  const turn = (a: XY, b: XY, c: XY): number => (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
  const half = (run: readonly XY[]): XY[] => {
    const out: XY[] = [];
    for (const q of run) {
      while (out.length > 1 && turn(out.at(-2)!, out.at(-1)!, q) <= 0) out.pop();
      out.push(q);
    }
    return out.slice(0, -1);
  };
  return [...half(p), ...half(p.toReversed())];
}

/** The outline, `by` further out from its middle all round. */
export function grown(hull: readonly XY[], by: number): XY[] {
  const mid = { x: hull.reduce((n, p) => n + p.x, 0) / hull.length, y: hull.reduce((n, p) => n + p.y, 0) / hull.length };
  return hull.map((p) => {
    const d = Math.hypot(p.x - mid.x, p.y - mid.y) || 1;
    return { x: p.x + (by * (p.x - mid.x)) / d, y: p.y + (by * (p.y - mid.y)) / d };
  });
}

/** The outline and the rectangle have a part in common: no line runs between them. */
export function covers(r: Rect, hull: readonly XY[]): boolean {
  if (hull.length < 3) return false;
  const corners: XY[] = [[0, 0], [r.w, 0], [r.w, r.h], [0, r.h]].map(([x, y]) => ({ x: r.x + x!, y: r.y + y! }));
  const ways = [{ x: 1, y: 0 }, { x: 0, y: 1 }, ...hull.map((a, i) => ({ x: hull[(i + 1) % hull.length]!.y - a.y, y: a.x - hull[(i + 1) % hull.length]!.x }))];
  return ways.every((n) => {
    const on = (of: readonly XY[]) => of.map((q) => q.x * n.x + q.y * n.y);
    const [a, b] = [on(corners), on(hull)];
    return Math.max(...a) > Math.min(...b) && Math.max(...b) > Math.min(...a);
  });
}

/** How far off the pointer it may go before it is no longer seen to belong to it, and by what step. */
const FAR = 130;
const STEP = 14;

/**
 * The nearest place of the words to the pointer, for a line between the two.
 * Words that were moved off a face lie over its neighbour, and would be read
 * as that one's. Null where they are at the pointer as any tooltip is.
 */
export function leadTo(at: XY, tip: XY, { w, h }: { w: number; h: number }, face: readonly XY[]): XY | null {
  if (face.length === 0 || (tip.x === at.x + 16 && tip.y === at.y + 18)) return null;
  return { x: Math.max(tip.x, Math.min(tip.x + w, at.x)), y: Math.max(tip.y, Math.min(tip.y + h, at.y)) };
}

/**
 * The top left corner. Below and to the right of the pointer, as a tooltip is;
 * where that is over the face, the nearest place that is not, and where the
 * face is all there is round the pointer, below it again.
 */
export function tipAt(at: XY, { w, h }: { w: number; h: number }, face: readonly XY[], stage: { w: number; h: number }): XY {
  const inside = (r: XY): XY => ({ x: Math.max(4, Math.min(stage.w - w - 4, r.x)), y: Math.max(4, Math.min(stage.h - h - 4, r.y)) });
  const by = (dx: number, dy: number, away: number): XY => ({ x: dx > 0 ? at.x + 16 + away * dx : dx < 0 ? at.x - w - 12 + away * dx : at.x - w / 2, y: dy > 0 ? at.y + 18 + away * dy : dy < 0 ? at.y - h - 12 + away * dy : at.y - h / 2 });
  const fits = (r: XY): boolean => r.x >= 4 && r.y >= 4 && r.x + w <= stage.w - 4 && r.y + h <= stage.h - 4;
  const rest = [by(1, 1, 0), by(-1, 1, 0), by(1, -1, 0), by(-1, -1, 0)].find(fits) ?? inside(by(1, 1, 0));
  for (let away = 0; away <= FAR; away += STEP)
    for (const [dx, dy] of [[1, 1], [0, 1], [1, 0], [-1, 1], [1, -1], [0, -1], [-1, 0], [-1, -1]] as const) {
      const r = by(dx, dy, away);
      if (fits(r) && !covers({ ...r, w, h }, face)) return r;
    }
  return rest;
}
