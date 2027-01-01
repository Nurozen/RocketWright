/**
 * `parts`, the sketch that is open for drawing. The drawing is kept here and
 * the session is asked how it solves; nothing is written until it is confirmed,
 * and then as one step. A tool of the worker's is a dry run whose answer becomes
 * the drawing.
 */
import type { schema } from "@rw/contracts";
import type { Ref } from "../../pages/parts/featureForm.ts";
import { refusalText } from "../../pages/parts/featureText.ts";
import type { PartDoc } from "../../pages/parts/model.ts";
import { add, dist, sub } from "../../pages/parts/sketch/geom.ts";
import { fighting } from "../../pages/parts/sketch/fights.ts";
import { Draft, emptySketch, isDrawn, pointsOf, rebased, settled, sketchFields, solves, startable, withItem, type P2, type SketchFields, type Solved } from "../../pages/parts/sketch/model.ts";
import type { DragFrame, PartSketching, PartsSlice, SketchMode, SliceCtx } from "../types.ts";
import { barIndex, freeName, placeAtBar, type Broken, type ShapeAfter } from "./partFeatures.ts";

export const EMPTY_SKETCHING = { sketch: null, sketches: {}, cancelled: null } as const;

/** It holds something the person would miss. */
export const isTouched = (s: SketchMode): boolean => s.fields !== null && (s.feature === null ? isDrawn(s.fields) : s.past.length > 0);

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const NOTHING: Solved = { status: "full", freedom: 0, points: {} };
/** The pointer rests when it has not moved for this long. */
const REST_MS = 60;
/** No sketch is this far out. */
const FAR = 1e6;

interface Deps {
  read: () => Promise<void>;
  wrote: (part: string, out: schema.PartEditOut) => void;
  /** The part is as this window last wrote it. */
  isOwn: (doc: PartDoc) => boolean;
  shapeAfter: ShapeAfter;
  broken: Broken;
}

export function createPartSketch(ctx: SliceCtx, { read, wrote, isOwn, shapeAfter, broken }: Deps): Omit<PartSketching, "editPlane"> & { sketchRebuilt(): void; parkSketch(): void } {
  const slice = (): PartsSlice => ctx.get().parts;
  /** Which sketch is open, and which of its drawings was asked about last: an answer for another is dropped. */
  let opened = 0;
  let asks = 0;
  /** The drawing is on its way to be written. */
  let confirming = false;

  const patch = (partial: Partial<SketchMode>): void => ctx.patch("parts", (p) => (p.sketch === null ? {} : { sketch: { ...p.sketch, ...partial } }));

  const edit = (doc: PartDoc, ops: readonly Record<string, unknown>[], more: object): Promise<schema.PartEditOut> => {
    const { client, projectId } = ctx.conn();
    return client.call("part.edit", { projectId, part: doc.part, ops: ops as unknown as schema.PartOp[], ...more });
  };
  const saved = (doc: PartDoc, s: SketchMode): boolean => s.feature !== null && doc.features.some((f) => f.id === s.feature);
  /** The op that puts the drawing in the part. */
  const whole = (doc: PartDoc, s: SketchMode, fields: SketchFields): Record<string, unknown> => (saved(doc, s) ? { op: "change_feature", feature: s.feature, set: fields } : { op: "add_feature", name: s.name, ...placeAtBar(doc.features, slice().bar), feature: { kind: "sketch", ...fields } });

  // ---- solving --------------------------------------------------------------------

  /** The sketch the session is asked by: it solves the drawing it is given, for any sketch the part has. */
  const host = (doc: PartDoc, s: SketchMode): string | null => (saved(doc, s) ? s.feature : (doc.features.findLast((f) => f.kind === "sketch")?.id ?? null));

  const solve = async (doc: PartDoc, s: SketchMode, drawn: SketchFields, drag?: schema.PartSketchDrag): Promise<Solved> => {
    if (drawn.entities.length === 0) return NOTHING;
    const fields = startable(drawn);
    const by = host(doc, s);
    if (by !== null) {
      const { client, projectId } = ctx.conn();
      try {
        return (await client.call("part.sketch", { projectId, part: doc.part, feature: by, sketch: fields, ...(drag === undefined ? {} : { drag }) })).solved;
      } catch (e) {
        // What the drawing looks at may come after the sketch that stands in for it.
        if (saved(doc, s) || drag !== undefined || !fields.entities.some((x) => x.type === "projected")) throw e;
      }
    }
    return first(doc, s, fields);
  };

  /**
   * The same for the first sketch of a part, which `part.sketch` does not know:
   * a tool answers with the whole sketch solved, so a circle that is held where
   * nothing else is, and says nothing of the drawing, is drawn with one.
   */
  const first = async (doc: PartDoc, s: SketchMode, fields: SketchFields): Promise<Solved> => {
    const draft = new Draft(fields);
    const far = draft.point([FAR, FAR]);
    draft.constrain("fix", far);
    const out = await edit(doc, [whole(doc, s, draft.fields), { op: "sketch_tool", feature: s.name, tool: { do: "draw", shape: "circle", center: far, radius: 1, diameter: "2 mm" } }], { dry_run: true, allow_errors: true });
    const solved = out.sketches?.[0]?.solved;
    if (out.refused != null || solved == null) throw new Error(out.refused?.messages.join(" ") ?? out.summary);
    // The session numbers what it was given; its answer goes by those numbers.
    const own = new Map(Object.entries(out.ids ?? {}).map(([mine, theirs]) => [String(theirs), mine.split("/").at(-1)!]));
    const back = (id: string): string => own.get(id) ?? id;
    const ours = new Set(draft.fields.entities.map((e) => e.id).concat("origin", ...draft.fields.constraints.map((c) => c.id), ...draft.fields.dimensions.map((d) => d.id)));
    ours.delete(far);
    const keep = <T>(of: Readonly<Record<string, T>> | undefined): Record<string, T> => Object.fromEntries(Object.entries(of ?? {}).flatMap(([id, v]) => (ours.has(back(id)) ? [[back(id), v]] : [])));
    const all = JSON.parse(JSON.stringify(solved.regions ?? null), (_, v: unknown) => (typeof v === "string" ? v.replace(/\b[a-z]\d+\b/g, back) : v)) as Solved["regions"];
    const regions = all == null ? all : { ...all, closed: all.closed.filter((r) => r.outer.every((id) => ours.has(id))) };
    return { ...solved, free: (solved.free ?? []).map(back).filter((id) => ours.has(id)), points: keep(solved.points as Record<string, [number, number]>), radii: keep(solved.radii as Record<string, number>), drawn: keep(solved.drawn as Record<string, never>), driven: keep(solved.driven as Record<string, number>), rules: keep(solved.rules as Record<string, "satisfied">), turned: (solved.turned ?? []).map(back), ...(regions === undefined ? {} : { regions }) };
  };

  /** Adds what the ones the solver names fight with. The drawing can be worked on meanwhile. */
  const blame = async (doc: PartDoc, s: SketchMode, fields: SketchFields, solved: Solved, wanted: () => boolean): Promise<void> => {
    const named = Object.entries(solved.rules ?? {}).flatMap(([id, rule]) => (rule === "conflicting" ? [id] : []));
    const all = await fighting(fields, named, async (less) => {
      const got = wanted() ? await solve(doc, s, less) : null;
      return got === null || !wanted() ? null : !solves(got);
    }).catch(() => null);
    if (all !== null && wanted()) patch({ solved: { ...solved, rules: { ...solved.rules, ...Object.fromEntries(all.map((id) => [id, "conflicting" as const])) } } });
  };

  /** Asks how the drawing stands, and moves it to where the solver puts it. */
  const ask = async (inferred: readonly string[] = []): Promise<void> => {
    const n = ++asks;
    const { sketch: s, doc } = slice();
    if (s?.fields == null || doc === null || s.stale) return;
    patch({ asking: true });
    let fields = s.fields;
    try {
      let solved = await solve(doc, s, fields);
      const idle = inferred.filter((id) => solved.rules?.[id] !== undefined && solved.rules[id] !== "satisfied");
      if (idle.length > 0 && n === asks) {
        fields = { ...fields, constraints: fields.constraints.filter((c) => !idle.includes(c.id)) };
        solved = await solve(doc, s, fields);
      }
      if (n !== asks) return;
      const good = solves(solved);
      patch({ asking: false, solved, fields: good ? settled(fields, solved) : fields, ...(good ? { drawn: solved.drawn } : {}) });
      if (solved.status === "conflict" && host(doc, s) !== null) await blame(doc, s, fields, solved, () => n === asks);
    } catch (e) {
      if (n === asks) patch({ asking: false, error: { text: message(e), hint: null } });
    }
  };

  const take = (fields: SketchFields, inferred: readonly string[] = []): Promise<void> => {
    const s = slice().sketch;
    if (s === null || s.fields === null || s.stale || s.working) return Promise.resolve();
    patch({ fields, past: [...s.past, s.fields], future: [], error: null, notes: [], refused: null });
    return ask(inferred);
  };

  const goTo = (way: "past" | "future"): boolean => {
    const s = slice().sketch;
    const to = s?.[way].at(-1);
    if (s?.fields == null || to === undefined || s.stale || s.working) return false;
    const other = way === "past" ? "future" : "past";
    patch({ fields: to, [way]: s[way].slice(0, -1), [other]: [...s[other], s.fields], error: null, notes: [], refused: null });
    void ask();
    return true;
  };

  // ---- opening and closing ----------------------------------------------------------

  const readBase = async (): Promise<void> => {
    const n = opened;
    const { sketch: s, doc, bar } = slice();
    if (s === null || doc === null) return;
    const at = saved(doc, s) ? doc.features.findIndex((f) => f.id === s.feature) - 1 : barIndex(doc.features, bar);
    try {
      const base = await shapeAfter(doc, doc.features[at]?.id ?? "");
      if (n === opened) patch({ base });
    } catch {
      // The drawing does without the part behind it.
    }
  };

  const open = (doc: PartDoc, s: Pick<SketchMode, "feature" | "name" | "fields" | "was">): void => {
    opened++;
    ctx.patch("parts", {
      problem: null,
      picks: [],
      feature: s.feature,
      cancelled: null,
      sketch: { part: doc.part, on: doc.revision, stale: false, solved: null, drawn: undefined, asking: false, working: false, error: null, notes: [], past: [], future: [], base: null, refused: null, ...s },
    });
    void readBase();
    void ask();
  };

  const free = (): PartDoc | null => {
    const { doc, dialog, sketch, open: id } = slice();
    return dialog === null && sketch === null && doc?.part === id ? doc : null;
  };

  const close = (): void => {
    letGo();
    opened++;
    asks++;
    ctx.patch("parts", (p) => ({ sketch: null, picks: [], feature: p.sketch?.feature ?? null }));
  };

  /** The drawing on the part as it is now. */
  const follow = (s: SketchMode, doc: PartDoc): void => {
    opened++;
    const now = doc.features.find((f) => f.id === s.feature);
    const theirs = now === undefined ? null : sketchFields(now.fields ?? {});
    // The sketch it changed is gone: what was drawn becomes a new one.
    const fields = s.fields === null || theirs === null || s.was === null ? s.fields : rebased(s.was, s.fields, theirs);
    patch({ on: doc.revision, stale: false, base: null, error: null, refused: null, fields, was: theirs, ...(now === undefined ? { feature: null, ...(s.feature === null ? {} : { name: freeName(doc.features, "Sketch") }) } : { name: now.name }), ...(theirs === null ? {} : { past: isTouched(s) ? [theirs] : [] }), future: [] });
    void readBase();
    void ask();
  };

  const meet = (doc: PartDoc): void => {
    const s = slice().sketch;
    if (s === null || confirming || s.part !== doc.part || s.on === doc.revision) return;
    if (!isTouched(s) || slice().busy || isOwn(doc)) {
      if (s.feature === null || saved(doc, s)) follow(s, doc);
      else close();
    } else if (!s.stale) {
      asks++;
      letGo();
      patch({ stale: true, asking: false });
    }
  };

  // ---- dragging ----------------------------------------------------------------------

  /** `base` is the drawing before the drag; the store keeps that one until the pointer lets go. */
  interface Held {
    readonly base: SketchFields;
    readonly of: string;
    readonly from: P2;
    to: P2;
    /** Where the last frame has things. */
    last: DragFrame | null;
    asked: P2 | null;
    busy: Promise<void> | null;
    /** Ends a wait for the pointer to rest. */
    wake: (() => void) | null;
    done: boolean;
  }
  let held: Held | null = null;
  const watchers = new Set<(frame: DragFrame | null) => void>();
  const show = (frame: DragFrame | null): void => watchers.forEach((fn) => fn(frame));
  const letGo = (): void => {
    if (held === null) return;
    held = null;
    show(null);
  };
  const moved = (h: Held, last: DragFrame): void => {
    h.last = last;
    if (held === h) show(last);
  };
  /** Until the pointer is elsewhere, is let go, or has been where it is for a moment. */
  const rest = (h: Held): Promise<void> =>
    h.done
      ? Promise.resolve()
      : new Promise((done) => {
          const end = (): void => {
            clearTimeout(timer);
            h.wake = null;
            done();
          };
          const timer = setTimeout(end, REST_MS);
          h.wake = end;
        });

  /** Without a solver at hand it moves as if nothing held it. */
  const carried = (fields: SketchFields, of: string, from: P2, to: P2): SketchFields => {
    const e = fields.entities.find((x) => x.id === of);
    if (e === undefined) return fields;
    if (e.type === "circle") {
      const c = fields.entities.find((x) => x.id === e.center)?.at as P2;
      return withItem(fields, "entities", of, { radius: Math.hypot(to[0] - c[0], to[1] - c[1]) });
    }
    const points = e.type === "point" ? [of] : pointsOf(e);
    return { ...fields, entities: fields.entities.map((x) => (points.includes(x.id) && typeof x.at === "object" ? { ...x, at: add(x.at, sub(to, from)) } : x)) };
  };

  /** One frame after another, each for where the pointer is by then. */
  const frames = async (h: Held, doc: PartDoc, s: SketchMode): Promise<void> => {
    const point = h.base.entities.find((e) => e.id === h.of)?.type === "point";
    /** The place asked for last, and how far from it that left what is held. */
    let was: { to: P2; away: number } | null = null;
    for (;;) {
      if (held !== h || h.asked === h.to) return;
      const to = h.to;
      h.asked = to;
      try {
        const solved = await solve(doc, s, h.base, { of: h.of, ...(point ? {} : { from: [h.from[0], h.from[1]] }), to: [to[0], to[1]] });
        moved(h, { fields: h.base, solved });
        // It had no time to get there. The same again goes on from where it is and looks further, which takes
        // longer than a frame may: only for a pointer that rests, and for as long as it gets nearer.
        const away = solved.drag == null ? 0 : dist(solved.drag.at, to);
        const nearer = was?.to !== to || away < was.away - 1e-3;
        was = { to, away };
        if (solved.drag?.more === true && nearer && h.to === to) {
          await rest(h);
          if (h.to === to) h.asked = null;
        }
      } catch {
        // A frame that a newer one overtook.
      }
    }
  };

  const sketchOn = (on: Ref): void => {
    const s = slice().sketch;
    if (s === null || s.stale) return;
    if (s.fields === null) patch({ fields: emptySketch(on) });
    else patch({ fields: { ...s.fields, on }, past: [...s.past, s.fields], future: [] });
    ctx.patch("parts", { picks: [], feature: s.feature });
    void ask();
  };

  return {
    ...EMPTY_SKETCHING,
    newSketch(on): void {
      const doc = free();
      if (doc === null) return;
      const { picks, feature } = slice();
      const chosen = doc.features.find((f) => f.id === feature);
      const from: Ref | undefined = on ?? (chosen?.kind === "plane" ? { plane: chosen.id } : chosen?.kind === "mate_frame" ? { frame: chosen.id } : undefined);
      open(doc, { feature: null, name: freeName(doc.features, "Sketch"), fields: from === undefined ? null : emptySketch(from), was: null });
      // The view says whether it is flat.
      const face = picks.findLast((p) => p.kind === "face" && p.name !== "");
      if (from === undefined && face !== undefined) ctx.patch("parts", { picks: [face] });
    },
    editSketch(id): void {
      const doc = free();
      const f = doc?.features.find((x) => x.id === id);
      if (doc === null || f?.kind !== "sketch") return;
      const fields = sketchFields(f.fields ?? {});
      open(doc, { feature: id, name: f.name, fields, was: fields });
    },
    sketchOn,
    pickPlane(id): void {
      const f = slice().doc?.features.find((x) => x.id === id);
      if (f?.kind === "plane") sketchOn({ plane: f.id });
      else if (f?.kind === "mate_frame") sketchOn({ frame: f.id });
    },
    draw: take,
    async tryDraw(fields): Promise<Solved | { why: string }> {
      const { sketch: s, doc } = slice();
      if (s === null || doc === null) return { why: "The sketch was closed." };
      try {
        return await solve(doc, s, fields);
      } catch (e) {
        return { why: message(e) };
      }
    },
    async outlineOf(from): Promise<Solved | { why: string }> {
      const { sketch: s, doc } = slice();
      if (s?.fields == null || doc === null) return { why: "The sketch was closed." };
      const alone: SketchFields = { ...s.fields, entities: [{ id: "j1", type: "projected", from }], constraints: [], dimensions: [], shapes: [] };
      const by = host(doc, s);
      try {
        if (by === null || from["component"] === undefined) return await solve(doc, s, alone);
        // The rocket is the same for whichever sketch asks, so there is nothing to ask twice.
        const { client, projectId } = ctx.conn();
        return (await client.call("part.sketch", { projectId, part: doc.part, feature: by, sketch: alone })).solved;
      } catch (e) {
        return { why: message(e) };
      }
    },
    async solvedSketch(id): Promise<Solved | null> {
      const { doc } = slice();
      if (doc === null) return null;
      try {
        const { client, projectId } = ctx.conn();
        return (await client.call("part.sketch", { projectId, part: doc.part, feature: id })).solved;
      } catch {
        return null;
      }
    },
    async applyTool(tool): Promise<boolean> {
      const { sketch: s, doc } = slice();
      if (s?.fields == null || doc === null || s.stale || s.working) return false;
      const n = opened;
      patch({ working: true, error: null, notes: [] });
      try {
        const out = await edit(doc, [whole(doc, s, s.fields), { op: "sketch_tool", feature: s.feature ?? s.name, tool }], { dry_run: true, allow_errors: true });
        if (n !== opened) return false;
        const made = out.sketches?.[0];
        if (out.refused != null || made?.sketch == null) {
          const text = refusalText(out.refused ?? { messages: [out.summary] }, doc);
          // Its hints are for whoever writes the call, which is this page.
          patch({ working: false, error: { text: text.messages.join(" "), hint: null } });
          return false;
        }
        asks++;
        const fields = sketchFields(made.sketch);
        patch({ working: false, asking: false, fields, solved: made.solved ?? null, drawn: made.solved?.drawn, notes: made.notes ?? [], past: [...s.past, s.fields], future: [], refused: null });
        if (made.solved == null) await ask();
        return true;
      } catch (e) {
        if (n === opened) patch({ working: false, error: { text: message(e), hint: null } });
        return false;
      }
    },
    watchDrag(fn): () => void {
      watchers.add(fn);
      return () => void watchers.delete(fn);
    },
    async drag(next): Promise<void> {
      const { sketch: s, doc } = slice();
      if (s?.fields == null || doc === null || s.stale || s.working) return letGo();
      if (next !== null) {
        held ??= { base: s.fields, of: next.of, from: next.from, to: next.to, last: null, asked: null, busy: null, wake: null, done: false };
        const h = held;
        // The same place again is no move: the pointer rests.
        if (dist(h.to, next.to) > 0) {
          h.to = next.to;
          h.wake?.();
        }
        if (host(doc, s) === null) return moved(h, { fields: carried(h.base, h.of, h.from, h.to), solved: { points: {}, ...(s.drawn === undefined ? {} : { drawn: s.drawn }) } });
        h.busy ??= frames(h, doc, s).finally(() => {
          h.busy = null;
        });
        return h.busy;
      }
      const h = held;
      if (h === null) return;
      h.done = true;
      h.wake?.();
      await h.busy;
      if (held !== h) return;
      const at = h.last;
      const fields = at === null ? h.base : host(doc, s) === null ? at.fields : solves(at.solved as Solved) ? settled(h.base, at.solved as Solved) : h.base;
      letGo();
      const now = slice().sketch;
      if (now?.fields == null) return;
      patch({ fields, past: [...now.past, h.base], future: [], error: null });
      await ask();
    },
    undoDraw: () => goTo("past"),
    redoDraw: () => goTo("future"),
    async confirmSketch(force = false): Promise<boolean> {
      const { sketch: s, doc, busy } = slice();
      if (s === null || doc === null || busy || s.stale || s.working) return false;
      if (s.fields === null || (!isTouched(s) && s.feature !== null)) {
        close();
        return true;
      }
      const n = opened;
      ctx.patch("parts", { busy: true });
      patch({ error: null });
      confirming = true;
      try {
        const op = whole(doc, s, s.fields);
        const set = Object.fromEntries(Object.entries(s.fields).filter(([key, v]) => JSON.stringify(v) !== JSON.stringify(s.was?.[key])));
        const out = await edit(doc, [op["op"] === "change_feature" ? { ...op, set } : op], { label: `${op["op"] === "change_feature" ? "Change" : "Draw"} ${s.name}`, ...(force ? { allow_errors: true } : {}) });
        if (n !== opened) return false;
        const made = saved(doc, s) ? s.feature : (out.features?.find((f) => f.change === "added")?.id ?? null);
        if (!out.applied) {
          const only = out.refused?.reason === "feature_errors";
          patch({ refused: { would: only ? broken(out, doc, made) : [], force: only }, error: { text: only ? "It would leave part of the part broken." : refusalText(out.refused ?? { messages: [out.summary] }, doc).messages.join(" "), hint: null } });
          return false;
        }
        opened++;
        asks++;
        ctx.patch("parts", (p) => ({ sketch: null, picks: [], feature: made, ...(p.bar !== null && !saved(doc, s) && made !== null ? { bar: made } : {}) }));
        wrote(doc.part, out);
        await read();
        return true;
      } catch (e) {
        if (n === opened) patch({ error: { text: message(e), hint: null } });
        return false;
      } finally {
        confirming = false;
        ctx.patch("parts", { busy: false });
        const now = slice();
        if (now.sketch !== null && now.doc !== null) meet(now.doc);
      }
    },
    cancelSketch(): void {
      const s = slice().sketch;
      if (s === null) return;
      close();
      if (isTouched(s)) ctx.patch("parts", { cancelled: { ...s, asking: false, working: false, error: null, refused: null } });
    },
    restoreSketch(): void {
      const { cancelled: s } = slice();
      const doc = free();
      if (s === null || doc === null || s.part !== doc.part) return;
      opened++;
      ctx.patch("parts", { sketch: s, cancelled: null, picks: [], feature: s.feature });
      if (s.on === doc.revision) void ask();
      else meet(doc);
    },
    dismissCancelled(): void {
      ctx.patch("parts", { cancelled: null });
    },
    reapplySketch(): void {
      const { sketch: s, doc } = slice();
      if (s !== null && doc !== null && s.stale && s.part === doc.part) follow(s, doc);
    },
    clearSketchError(): void {
      patch({ error: null, notes: [], refused: null });
    },
    sketchRebuilt(): void {
      const { doc, sketch, sketches, dialog } = slice();
      if (doc === null) return;
      const left = sketch === null && dialog === null ? sketches[doc.part] : undefined;
      if (left !== undefined) {
        opened++;
        ctx.patch("parts", ({ sketches: { [doc.part]: _, ...rest } }) => ({ sketches: rest, sketch: left, feature: left.feature }));
        if (left.on === doc.revision) void ask();
      }
      meet(doc);
    },
    parkSketch(): void {
      const { sketch: s } = slice();
      if (s === null) return;
      close();
      if (isTouched(s)) ctx.patch("parts", (p) => ({ sketches: { ...p.sketches, [s.part]: { ...s, base: null, asking: false, working: false, error: null } } }));
    },
  };
}
