/**
 * The drawing tools: which places each takes, what it shows between them, and
 * what it puts in the sketch. The things are the ones the worker's own `draw`
 * makes, so a shape drawn here and one drawn by the agent are alike; they are
 * made here because the pointer cannot wait for an answer.
 */
import { add, arcPoints, angleAt, dist, dot, ellipsePoints, footOn, onCircle, sub, sweep, unit, type Geometry } from "./geom.ts";
import { arcBy, bowAt, lineEnd, placeAt, plain, rimAt, type Reach, type Snap } from "./infer.ts";
import { Draft, type Lettering, type P2, type SketchFields } from "./model.ts";
import { splineRun } from "./spline.ts";
import type { NewDimension } from "./dims.ts";
import type { SizeKind } from "./values.ts";

export type DrawTool = "line" | "rectangle" | "center_rectangle" | "circle" | "arc" | "center_arc" | "slot" | "polygon" | "ellipse" | "spline" | "text" | "point";

/** What a tool's form says of what it draws. */
export interface DrawOptions {
  /** Of a polygon. */
  sides: number;
  lettering: Lettering;
}

export interface Drawing {
  tool: DrawTool;
  places: readonly Snap[];
  chain: Chain | null;
}

/** A line goes on from the last one: the point they share, and the one the first began at. */
interface Chain {
  first: string;
  last: string;
  line: string;
  /** As it was before that line, to go back to when the line is undone. */
  before: Chain | null;
}

export const begin = (tool: DrawTool): Drawing => ({ tool, places: [], chain: null });

/**
 * The same on the sketch as it is now: what it goes on from can be undone, or
 * deleted, and a new thing gets the id of one that is gone. A run of lines goes
 * on from its last end that is left, where the solver has put it.
 */
export function followed(d: Drawing, all: Geometry): Drawing {
  let { chain } = d;
  while (chain !== null && ![chain.first, chain.last, chain.line].every((id) => all.has(id))) chain = chain.before;
  if (chain === null && d.chain !== null) return begin(d.tool);
  const last = chain === null ? undefined : all.get(chain.last);
  if (last?.kind === "point") return { ...d, chain, places: [plain(last.at)] };
  return { ...d, places: d.places.map((s) => onWhatIs(s, all)) };
}

/** A place that was put on something that is gone is only a place. */
export const onWhatIs = (s: Snap, all: Geometry): Snap => ({ at: s.at, on: s.on !== null && all.has(s.on.of) ? s.on : null, way: s.way?.of === undefined || all.has(s.way.of) ? s.way : null });

/** What the next click is for. */
export const STEPS: Readonly<Record<DrawTool, readonly string[]>> = {
  line: ["Click where the line starts", "Click where it ends"],
  rectangle: ["Click one corner", "Click the corner across"],
  center_rectangle: ["Click the middle", "Click a corner"],
  circle: ["Click the centre", "Click on the rim"],
  arc: ["Click where the arc starts", "Click where it ends", "Click a point it goes through"],
  center_arc: ["Click the centre", "Click where the arc starts", "Click where it ends, counter-clockwise"],
  slot: ["Click the middle of one end", "Click the middle of the other end", "Click how wide it is"],
  polygon: ["Click the middle", "Click a corner"],
  ellipse: ["Click the centre", "Click an end of the first axis", "Click how far the other axis goes"],
  spline: ["Click where the curve starts", "Click the next point", "Click the next point; Enter ends it, a click on the first point closes it"],
  text: ["Click where the text goes"],
  point: ["Click where the point goes"],
};
/** A curve through as many points as are clicked: it is done when it is ended. */
const goesOn = (d: Drawing): boolean => d.tool === "spline";
export const stepOf = (d: Drawing): string => (goesOn(d) ? STEPS[d.tool][Math.min(2, d.places.length)]! : d.chain !== null ? "Click where the next line ends; Escape stops" : STEPS[d.tool][d.places.length]!);

const onIds = (s: Snap): string[] => (s.on === null ? [] : [s.on.of]);

/** Where the next click would go. `free` leaves everything out but the pointer. */
export function aimed(d: Drawing, p: P2, r: Reach, free: boolean): Snap {
  if (free) return plain(p);
  const [a, b] = d.places;
  if (d.tool === "line" && a !== undefined) return lineEnd(p, a.at, [...onIds(a), ...(d.chain === null ? [] : [d.chain.line])], r);
  // Straight along an axis; what an axis would be square to says nothing of it.
  if (d.tool === "ellipse" && a !== undefined) {
    if (b !== undefined) return plain(p);
    const end = lineEnd(p, a.at, [], r);
    return end.way === null || end.way.of === undefined ? end : placeAt(p, r);
  }
  if (goesOn(d) && d.places.length > 2 && dist(p, a!.at) <= r.reach * 1.4) return plain(a!.at);
  if (d.tool === "circle" && a !== undefined) return rimAt(p, a.at, r);
  if (d.tool === "arc" && a !== undefined && b !== undefined) return bowAt(p, a.at, b.at, onIds(a), onIds(b), r);
  if (d.tool === "slot" && a !== undefined) return b === undefined ? lineEnd(p, a.at, onIds(a), r) : plain(p);
  if (d.tool === "center_arc" && b !== undefined) return placeAt(p, r).on?.type === "coincident" ? placeAt(p, r) : plain(p);
  return placeAt(p, r);
}

export interface LiveSize {
  title: string;
  kind: SizeKind;
  size: number;
}
export interface Sketched {
  runs: readonly (readonly P2[])[];
  sizes: readonly LiveSize[];
}

const slotRuns = (a: P2, b: P2, r: number): P2[][] => {
  const n: P2 = [-unit(sub(b, a))[1], unit(sub(b, a))[0]];
  const from = Math.atan2(n[1], n[0]);
  return [[...arcPoints(a, r, from, Math.PI), ...arcPoints(b, r, from + Math.PI, Math.PI), add(a, n, r)]];
};
const cornersOf = (centre: P2, corner: P2, n: number): P2[] => Array.from({ length: n }, (_, i) => onCircle(centre, dist(centre, corner), angleAt(centre, corner) + (2 * Math.PI * i) / n));
/** Half of the other axis, square to the one from `a` to `b`. */
const minorOf = (a: P2, b: P2, p: P2): number => {
  const u = unit(sub(b, a));
  return Math.abs(dot(sub(p, a), [-u[1], u[0]]));
};
const slotHalf = (a: P2, b: P2, p: P2): number => dist(p, footOn(p, a, b));

/** What is on the canvas while the pointer is at `to`. */
export function sketched(d: Drawing, to: Snap, { sides }: Pick<DrawOptions, "sides">): Sketched {
  const [a, b] = d.places.map((s) => s.at);
  const p = to.at;
  if (a === undefined) return { runs: [], sizes: [] };
  switch (d.tool) {
    case "point":
    case "text":
      return { runs: [], sizes: [] };
    case "polygon": {
      const corners = cornersOf(a, p, sides);
      return { runs: [[...corners, corners[0]!], [a, p]], sizes: [{ title: "Across corners", kind: "length", size: 2 * dist(a, p) }] };
    }
    case "ellipse": {
      if (b === undefined) return { runs: [[a, p]], sizes: [{ title: "Half this axis", kind: "length", size: dist(a, p) }] };
      const minor = minorOf(a, b, p);
      return { runs: [ellipsePoints(a, b, minor)], sizes: [{ title: "Half the other axis", kind: "length", size: minor }] };
    }
    case "spline": {
      const through = d.places.map((s) => s.at);
      const closes = through.length > 2 && dist(p, a) < SMALL;
      return { runs: [splineRun(closes ? through : dist(p, through.at(-1)!) < SMALL ? through : [...through, p], closes)], sizes: [] };
    }
    case "line":
      return { runs: [[a, p]], sizes: [{ title: "Length", kind: "length", size: dist(a, p) }] };
    case "rectangle":
    case "center_rectangle": {
      const q: P2 = d.tool === "rectangle" ? a : add(a, sub(a, p));
      return {
        runs: [[q, [p[0], q[1]], p, [q[0], p[1]], q]],
        sizes: [
          { title: "Width", kind: "length", size: Math.abs(p[0] - q[0]) },
          { title: "Height", kind: "length", size: Math.abs(p[1] - q[1]) },
        ],
      };
    }
    case "circle":
      return { runs: [arcPoints(a, dist(a, p), 0, 2 * Math.PI)], sizes: [{ title: "Diameter", kind: "length", size: 2 * dist(a, p) }] };
    case "arc": {
      if (b === undefined) return { runs: [[a, p]], sizes: [] };
      const c = arcBy(a, b, p);
      if (c === null) return { runs: [[a, b]], sizes: [] };
      const [s, e] = c.flipped ? [b, a] : [a, b];
      const from = angleAt(c.center, s);
      return { runs: [arcPoints(c.center, c.radius, from, sweep(from, angleAt(c.center, e)))], sizes: [{ title: "Radius", kind: "length", size: c.radius }] };
    }
    case "center_arc": {
      if (b === undefined) return { runs: [[a, p]], sizes: [{ title: "Radius", kind: "length", size: dist(a, p) }] };
      const from = angleAt(a, b);
      return { runs: [arcPoints(a, dist(a, b), from, sweep(from, angleAt(a, p)))], sizes: [{ title: "Radius", kind: "length", size: dist(a, b) }] };
    }
    case "slot": {
      if (b === undefined) return { runs: [[a, p]], sizes: [{ title: "Length", kind: "length", size: dist(a, p) }] };
      const r = slotHalf(a, b, p);
      return {
        runs: slotRuns(a, b, r),
        sizes: [
          { title: "Length", kind: "length", size: dist(a, b) },
          { title: "Width", kind: "length", size: 2 * r },
        ],
      };
    }
  }
}

/** A size of what was just drawn, that can now be typed. */
export interface PlacedSize {
  title: string;
  dimension: NewDimension;
}
export interface Finished {
  fields: SketchFields;
  /** Constraints that were only inferred: one that says what is already so goes again. */
  inferred: readonly string[];
  sizes: readonly PlacedSize[];
  /** The last thing drawn. */
  made: readonly string[];
  next: Drawing;
}

/** Too small to be meant: a double click, or a slip. */
const SMALL = 1e-6;

/** Ends what goes on for as long as it is clicked. Null when there is not enough of it. */
export function ended(fields: SketchFields, d: Drawing, construction: boolean, options: DrawOptions): { finished: Finished } | null {
  return goesOn(d) && d.places.length > 1 ? put(fields, d, d.places, false, construction, options) : null;
}

/** Takes a click. Null when it ends in nothing: two places on one spot. */
export function clicked(fields: SketchFields, d: Drawing, to: Snap, construction: boolean, options: DrawOptions): { drawing: Drawing } | { finished: Finished } | null {
  const last = d.places.at(-1);
  if (last !== undefined && dist(last.at, to.at) < SMALL) return ended(fields, d, construction, options);
  const places = [...d.places, to];
  if (goesOn(d)) return d.places.length > 2 && dist(d.places[0]!.at, to.at) < SMALL ? put(fields, d, d.places, true, construction, options) : { drawing: { ...d, places } };
  if (places.length < STEPS[d.tool].length) return { drawing: { ...d, places } };
  return put(fields, d, places, false, construction, options);
}

function put(fields: SketchFields, d: Drawing, places: readonly Snap[], closed: boolean, construction: boolean, options: DrawOptions): { finished: Finished } | null {
  const draft = new Draft(fields);
  const inferred: string[] = [];
  const say = (type: string, ...of: string[]): void => void inferred.push(draft.constrain(type, ...of));
  /** A point there, on what it was put on. */
  const pin = (s: Snap): string => {
    const id = draft.point(s.at);
    if (s.on !== null) say(s.on.type, id, s.on.of);
    return id;
  };
  const way = (line: string, s: Snap): void => {
    if (s.way !== null) say(s.way.type, ...(s.way.of === undefined ? [line] : [line, s.way.of]));
  };
  const done = (sizes: PlacedSize[], next: Drawing = begin(d.tool)): { finished: Finished } => ({ finished: { fields: draft.fields, inferred, sizes, made: draft.added.filter((id) => !/^[kds]/.test(id)), next } });
  const [a, b, c] = places as [Snap, Snap, Snap];
  switch (d.tool) {
    case "point":
      pin(a);
      return done([]);
    case "text":
      draft.text(pin(a), options.lettering, construction);
      return done([]);
    case "spline":
      draft.spline(places.map(pin), closed, construction);
      return done([]);
    case "ellipse": {
      const minor = minorOf(a.at, b.at, c.at);
      if (minor < SMALL) return null;
      const [centre, major] = [pin(a), pin(b)];
      if (b.way !== null) say(b.way.type, centre, major);
      const ellipse = draft.ellipse(centre, major, minor, construction);
      return done([
        { title: "Half the first axis", dimension: { type: "distance", of: [centre, major] } },
        { title: "Half the other", dimension: { type: "radius", of: [ellipse] } },
      ]);
    }
    case "polygon": {
      const corners = cornersOf(a.at, b.at, options.sides);
      const round = draft.circle(pin(a), dist(a.at, b.at), true);
      const ids = corners.map((p, i) => (i === 0 ? pin(b) : draft.point(p)));
      const lines = ids.map((p, i) => draft.line(p, ids[(i + 1) % ids.length]!, construction));
      for (const p of ids) draft.constrain("coincident", p, round);
      for (let i = 1; i < lines.length; i++) draft.constrain("equal", lines[i - 1]!, lines[i]!);
      draft.shape("polygon", "Polygon", lines);
      return done([{ title: "Across corners", dimension: { type: "diameter", of: [round] } }]);
    }
    case "line": {
      const start = d.chain?.last ?? pin(a);
      const closes = d.chain !== null && b.on?.of === d.chain.first;
      const end = closes ? d.chain!.first : pin(b);
      const line = draft.line(start, end, construction);
      way(line, b);
      const sizes: PlacedSize[] = [{ title: "Length", dimension: { type: "length", of: [line] } }];
      // Ended on something that was there, the outline is done.
      const ends = closes || (b.on !== null && b.on.type === "coincident" && fields.entities.some((e) => e.id === b.on!.of && e.type === "point"));
      return done(sizes, ends ? begin("line") : { tool: "line", places: [{ at: b.at, on: null, way: null }], chain: { first: d.chain?.first ?? start, last: end, line, before: d.chain } });
    }
    case "rectangle":
    case "center_rectangle": {
      const from: P2 = d.tool === "rectangle" ? a.at : add(a.at, sub(a.at, b.at));
      if (Math.abs(b.at[0] - from[0]) < SMALL || Math.abs(b.at[1] - from[1]) < SMALL) return null;
      const centre = d.tool === "center_rectangle" ? pin(a) : null;
      // Counter-clockwise from the lower left, whichever corners were clicked.
      const [x0, x1] = [Math.min(from[0], b.at[0]), Math.max(from[0], b.at[0])];
      const [y0, y1] = [Math.min(from[1], b.at[1]), Math.max(from[1], b.at[1])];
      const corners: P2[] = [
        [x0, y0],
        [x1, y0],
        [x1, y1],
        [x0, y1],
      ];
      const ids = corners.map((p) => draft.point(p));
      const lines = ids.map((p, i) => draft.line(p, ids[(i + 1) % 4]!, construction));
      lines.forEach((l, i) => draft.constrain(i % 2 === 0 ? "horizontal" : "vertical", l));
      if (centre !== null) draft.constrain("midpoint", centre, draft.line(ids[0]!, ids[2]!, true));
      for (const s of centre === null ? [a, b] : [b]) {
        const i = corners.findIndex((p) => dist(p, s.at) < SMALL);
        if (s.on !== null) say(s.on.type, ids[i]!, s.on.of);
      }
      draft.shape(d.tool, d.tool === "rectangle" ? "Rectangle" : "Center rectangle", lines);
      return done([
        { title: "Width", dimension: { type: "length", of: [lines[0]!] } },
        { title: "Height", dimension: { type: "length", of: [lines[1]!] } },
      ]);
    }
    case "circle": {
      const circle = draft.circle(pin(a), dist(a.at, b.at), construction);
      if (b.on !== null) say("coincident", b.on.of, circle);
      way(circle, b);
      return done([{ title: "Diameter", dimension: { type: "diameter", of: [circle] } }]);
    }
    case "arc": {
      const by = arcBy(a.at, b.at, c.at);
      if (by === null) return null;
      const [start, end] = [pin(a), pin(b)];
      const centre = draft.point(by.center);
      const arc = by.flipped ? draft.arc(centre, end, start, construction) : draft.arc(centre, start, end, construction);
      if (c.way?.of !== undefined) say("tangent", c.way.of, arc);
      return done([{ title: "Radius", dimension: { type: "radius", of: [arc] } }]);
    }
    case "center_arc": {
      const [centre, start] = [pin(a), pin(b)];
      const at = onCircle(a.at, dist(a.at, b.at), angleAt(a.at, c.at));
      if (dist(at, b.at) < SMALL) return null;
      const end = pin(dist(at, c.at) < SMALL ? c : plain(at));
      const arc = draft.arc(centre, start, end, construction);
      return done([{ title: "Radius", dimension: { type: "radius", of: [arc] } }]);
    }
    case "slot": {
      const r = slotHalf(a.at, b.at, c.at);
      if (r < SMALL) return null;
      const [from, to] = [pin(a), pin(b)];
      const u = unit(sub(b.at, a.at));
      const n: P2 = [-u[1], u[0]];
      const [p, q, s, t] = [add(a.at, n, r), add(a.at, n, -r), add(b.at, n, -r), add(b.at, n, r)].map((x) => draft.point(x)) as [string, string, string, string];
      const [one, two] = [draft.arc(from, p, q, construction), draft.arc(to, s, t, construction)];
      const [below, above] = [draft.line(q, s, construction), draft.line(t, p, construction)];
      for (const l of [below, above]) for (const e of [one, two]) draft.constrain("tangent", l, e);
      draft.constrain("equal", one, two);
      if (b.way !== null) say(b.way.type, ...(b.way.of === undefined ? [below] : [below, b.way.of]));
      draft.shape("slot", "Slot", [one, below, two, above]);
      return done([
        { title: "Length", dimension: { type: "distance", of: [from, to] } },
        { title: "Width", dimension: { type: "diameter", of: [one] } },
      ]);
    }
  }
}
