/**
 * Where the 3D preview's labels go on screen (mockups 04, 05, 08): beside
 * the projected dimension lines and the origin, on the side away from the
 * part, so a label never sits on the part's edge. Screen pixels, y down.
 * Pure layout; the numbers on the labels are the dry run's.
 */

export interface P2 {
  x: number;
  y: number;
}

export interface Size2 {
  w: number;
  h: number;
}

/** About the size (px) of a label pill holding `text` (12 px type, 7 px side padding). */
export function labelSize(text: string): Size2 {
  return { w: Math.ceil(text.length * 7.2) + 16, h: 22 };
}

/** How far (px) a box of `size` reaches from its centre along unit direction `n`. */
const reach = (n: P2, size: Size2): number => (Math.abs(n.x) * size.w) / 2 + (Math.abs(n.y) * size.h) / 2;

/**
 * The centre of a label for the line `a`-`b`: beside the line's middle, on
 * the side away from `away` (the part's projected centre), its near edge
 * `gap` px past the line. A line seen end-on (a point) puts it straight
 * away from `away`.
 */
export function labelBesideLine(a: P2, b: P2, away: P2, size: Size2, gap: number): P2 {
  const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  let n = { x: -(b.y - a.y), y: b.x - a.x };
  const len = Math.hypot(n.x, n.y);
  if (len < 1e-6) {
    const d = Math.hypot(mid.x - away.x, mid.y - away.y) || 1;
    n = { x: (mid.x - away.x) / d, y: (mid.y - away.y) / d };
  } else {
    n = { x: n.x / len, y: n.y / len };
    if ((mid.x - away.x) * n.x + (mid.y - away.y) * n.y < 0) n = { x: -n.x, y: -n.y };
  }
  const r = reach(n, size) + gap;
  return { x: mid.x + n.x * r, y: mid.y + n.y * r };
}

/**
 * A label for point `p` held off the part by a short leader: the leader runs
 * `leader` px from `p` straight away from `away` (the part's projected
 * centre), and the label's centre sits past its end. `p` on `away` leans the
 * leader up and to the left, where the preview has room.
 */
export function labelOnLeader(p: P2, away: P2, size: Size2, leader: number): { label: P2; end: P2 } {
  let d = { x: p.x - away.x, y: p.y - away.y };
  const len = Math.hypot(d.x, d.y);
  d = len < 1e-6 ? { x: -Math.SQRT1_2, y: -Math.SQRT1_2 } : { x: d.x / len, y: d.y / len };
  const end = { x: p.x + d.x * leader, y: p.y + d.y * leader };
  const r = reach(d, size) + 2;
  return { label: { x: end.x + d.x * r, y: end.y + d.y * r }, end };
}

/** A label's centre moved as little as keeps the whole label in a stage of `stage` px. */
export function keptIn(at: P2, size: Size2, stage: Size2, edge = 6): P2 {
  const keep = (v: number, half: number, end: number): number => Math.max(half + edge, Math.min(v, end - half - edge));
  return { x: keep(at.x, size.w / 2, stage.w), y: keep(at.y, size.h / 2, stage.h) };
}

/** True when two centred boxes overlap. */
export function boxesOverlap(a: P2, as: Size2, b: P2, bs: Size2): boolean {
  return Math.abs(a.x - b.x) * 2 < as.w + bs.w && Math.abs(a.y - b.y) * 2 < as.h + bs.h;
}
