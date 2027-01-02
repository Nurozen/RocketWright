/**
 * Names on a rocket seen close up, each with one line to its own part: the
 * labels of an assembly drawing, for the few parts that a placement is about.
 * `labels.ts` spreads a name for every part along the exploded rocket; here
 * several parts lie in one another around the same point, so a line may start
 * anywhere its part is seen, and the layout picks where.
 *
 * Hard rules, met or the label is left out: inside the view, off the panels
 * and off the rocket, no line across a line or through a name, no two lines
 * from one point, and no line that turns back under its own name. The part the
 * placement is for (`keep`) is not left out for another one's name, and where
 * there is no room beside the rocket its name goes over it.
 * Pure; screen pixels, y down.
 */
import { labelWidth, leaderSegments, rectsOverlap, segmentHitsRect, segmentsCross, type Obstacle, type PlacedLabel, type Rect } from "./labels.ts";

export interface CalloutAnchor {
  id: string;
  text: string;
  /** Width of the text (px); without it, an estimate. */
  width?: number | undefined;
  /** Room for the button after the name (px). */
  accessory?: number;
  /** Where the part is seen, the best place for a line first. */
  points: readonly (readonly [number, number])[];
  /** It is a mark with an axis straight up: its own line leaves it to one side, and no other starts in line with it, whether it has a name or not. */
  aside?: boolean;
  /** Its name comes before how many of the others have theirs. */
  keep?: boolean;
}

export interface CalloutOptions {
  width: number;
  height: number;
  /** Panels and marks: no name goes there. */
  avoid?: readonly Rect[];
  /** What of the rocket is where: names stay off it, lines leave it by the shortest way. */
  obstacles?: readonly Obstacle[];
}

const BOX_H = 18;
const PAD = 6;
const RUN = 12;
const GAP = 4;
/** From the rocket's edge to the line's bend (px): two or three rows of names, no more. */
const REACHES = [22, 46, 70, 94, 120, 148, 178] as const;
const SLIDES = [0, 14, 28, 44, 64, 90, 120, 156] as const;
/** Lines start this far apart (px), or two parts seem to be one. */
const APART = 16;
/** What a pixel of line over the rocket costs: a line that crosses other parts says less. */
const OVER = 1;
/** What it costs to start right over or under another line: the two seem to be one. */
const IN_LINE = 90;

/**
 * The slices of each part with the gaps between them closed: a plain tube has
 * its corners at its ends, so its middle has no slice of its own, and a name
 * would take the inside of the tube for free space.
 */
export function bridged<T extends Obstacle & { id: string }>(slices: readonly T[]): T[] {
  const byPart = new Map<string, T[]>();
  for (const s of slices) byPart.set(s.id, [...(byPart.get(s.id) ?? []), s]);
  const out: T[] = [];
  for (const own of byPart.values()) {
    own.sort((a, b) => a.x - b.x);
    own.forEach((s, i) => {
      out.push(s);
      const next = own[i + 1];
      const from = s.x + s.w;
      if (next === undefined || next.x - from <= 1) return;
      const n = Math.ceil((next.x - from) / 12);
      for (let k = 0; k < n; k++) {
        const t = (k + 0.5) / n;
        const top = s.y + (next.y - s.y) * t;
        const bottom = s.y + s.h + (next.y + next.h - s.y - s.h) * t;
        out.push({ ...s, x: from + ((next.x - from) * k) / n, y: top, w: (next.x - from) / n, h: bottom - top });
      }
    });
  }
  return out;
}

/** How far up and down the rocket reaches in the column of pixels at `x`. */
function edges(obstacles: readonly Rect[], x: number, y: number): [number, number] {
  let [top, bottom] = [y, y];
  for (const o of obstacles) {
    if (x < o.x - 1 || x > o.x + o.w + 1) continue;
    top = Math.min(top, o.y);
    bottom = Math.max(bottom, o.y + o.h);
  }
  return [top, bottom];
}

function place(a: CalloutAnchor, placed: readonly PlacedLabel[], opts: CalloutOptions): { label: PlacedLabel; cost: number } | null {
  const { width, height, avoid = [], obstacles = [] } = opts;
  const accessory = Math.max(0, a.accessory ?? 0);
  const w = (a.width === undefined ? labelWidth(a.text, 7.2, PAD) : Math.ceil(a.width) + 2 * PAD) + accessory;
  let best: { label: PlacedLabel; cost: number } | null = null;
  a.points.forEach((p, i) => {
    if (placed.some((l) => Math.hypot(l.start[0] - p[0], l.start[1] - p[1]) < APART)) return;
    const [top, bottom] = edges(obstacles, p[0], p[1]);
    const inLine = placed.some((l) => Math.abs(l.start[0] - p[0]) < APART) ? IN_LINE : 0;
    for (const side of [1, -1] as const) {
      const over = OVER * (side > 0 ? p[1] - top : bottom - p[1]);
      for (const reach of REACHES) {
        const y = side > 0 ? top - reach : bottom + reach;
        for (const slide of SLIDES) {
          if (a.aside === true && slide === 0) continue;
          for (const dir of [1, -1] as const) {
            const cost = inLine + over + i * 5 + reach + slide * 0.5 + (side > 0 ? 0 : 34) + (dir > 0 ? 0 : 12);
            if (best !== null && cost >= best.cost) continue;
            const start: [number, number] = [p[0], p[1]];
            const elbow: [number, number] = [p[0] + dir * slide, y];
            const end: [number, number] = [elbow[0] + dir * RUN, y];
            const box: Rect = { x: dir > 0 ? end[0] : end[0] - w, y: y - BOX_H / 2, w, h: BOX_H };
            if (box.x < GAP || box.y < GAP || box.x + box.w > width - GAP || box.y + box.h > height - GAP) continue;
            if (avoid.some((r) => rectsOverlap(box, r, GAP)) || obstacles.some((r) => rectsOverlap(box, r, GAP))) continue;
            const segs = leaderSegments({ start, elbow, end });
            if (avoid.some((r) => segs.some((s) => segmentHitsRect(s, r)))) continue;
            const met = placed.some((l) => {
              const other = leaderSegments(l);
              return rectsOverlap(box, l.box, GAP) || other.some((s) => segmentHitsRect(s, box, 3)) || segs.some((s) => segmentHitsRect(s, l.box, 3) || other.some((t) => segmentsCross(s, t)));
            });
            if (met) continue;
            best = { label: { id: a.id, text: a.text, start, elbow, end, box, accessory, side, collided: false }, cost };
          }
        }
      }
    }
  });
  return best;
}

/** The points of `a` that are not in line with a mark's axis; what is no wider than that line keeps its own if it has to be named. */
function offMarks(a: CalloutAnchor, marks: CalloutAnchor["points"]): CalloutAnchor {
  if (a.aside === true) return a;
  const points = a.points.filter((p) => !marks.some((m) => Math.abs(m[0] - p[0]) < APART / 2));
  return points.length === 0 && a.keep === true ? a : { ...a, points };
}

/**
 * One label per anchor that has a place. Each takes the best place that the
 * ones before it left, so every anchor is tried as the first once; the order
 * with the names to `keep` wins, then the one with the most names, then the one
 * with the shortest lines.
 */
export function layoutCallouts(anchors: readonly CalloutAnchor[], opts: CalloutOptions): PlacedLabel[] {
  const marks = anchors.filter((a) => a.aside === true).flatMap((a) => a.points);
  const all = anchors.map((a) => offMarks(a, marks)).filter((a) => a.points.length > 0);
  const wanted = all.filter((a) => a.keep === true).length;
  const arrange = (over: boolean) => {
    let best: { labels: PlacedLabel[]; kept: number; cost: number } = { labels: [], kept: 0, cost: Infinity };
    for (const first of all) {
      const labels: PlacedLabel[] = [];
      let [kept, cost] = [0, 0];
      for (const a of [first, ...all.filter((o) => o !== first)]) {
        const got = place(a, labels, opts) ?? (over && a.keep === true ? place(a, labels, { ...opts, obstacles: [] }) : null);
        if (got === null) continue;
        labels.push(got.label);
        if (a.keep === true) kept++;
        cost += got.cost;
      }
      if ((kept - best.kept || labels.length - best.labels.length || best.cost - cost) > 0) best = { labels, kept, cost };
    }
    return best;
  };
  const beside = arrange(false);
  const { labels } = beside.kept < wanted ? arrange(true) : beside;
  const rank = new Map(anchors.map((a, i) => [a.id, i]));
  return labels.sort((a, b) => rank.get(a.id)! - rank.get(b.id)!);
}
