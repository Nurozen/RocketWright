/**
 * `parts`, the sketch that is open for drawing. The drawing is kept here and
 * the session is asked how it solves; nothing is written until it is confirmed,
 * and then as one step. A tool of the worker's answers with a sketch, which
 * becomes the drawing.
 */
import type { schema } from "@rw/contracts";
import type { Ref } from "../../pages/parts/featureForm.ts";
import { refusalText } from "../../pages/parts/featureText.ts";
import type { PartDoc } from "../../pages/parts/model.ts";
import { dist } from "../../pages/parts/sketch/geom.ts";
import { emptySketch, isDrawn, rebased, settled, sketchFields, solves, type P2, type SketchFields, type Solved } from "../../pages/parts/sketch/model.ts";
import { RpcCallError } from "../rpc.ts";
import type { DragFrame, PartSketching, PartsSlice, SketchMode, SliceCtx } from "../types.ts";
import { failureText, isNotKept, NOT_KEPT } from "../writeWords.ts";
import { barIndex, freeName, placeAtBar, type Broken, type ShapeAfter } from "./partFeatures.ts";

export const EMPTY_SKETCHING = { sketch: null, sketches: {}, cancelled: null } as const;

/** It holds something the person would miss. */
export const isTouched = (s: SketchMode): boolean => s.fields !== null && (s.feature === null ? isDrawn(s.fields) : s.past.length > 0);

const message = (e: unknown): string => (e instanceof Error ? e.message : String(e));
/** The session's reason, with what of the part it names called as the page calls it. */
const inWords = (e: unknown, doc: PartDoc): string => refusalText({ messages: [message(e)] }, doc).messages.join(" ") || message(e);
const NOTHING: Solved = { status: "full", freedom: 0, points: {} };
/** The pointer rests when it has not moved for this long. */
const REST_MS = 60;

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
  /** A drawing is on its way to be written: the answer says whether a change of the part that is seen meanwhile was this one. */
  let confirming = false;
  /** It takes no change now: it waits for the person, for a tool, or to be written. */
  const isShut = (s: SketchMode): boolean => s.stale || s.working || s.saving;

  /** What the session is still asked of the drawing until now is for another one, and nothing of it is held any more. */
  const renew = (): void => {
    opened++;
    letGo();
  };

  const patch = (partial: Partial<SketchMode>): void => ctx.patch("parts", (p) => (p.sketch === null ? {} : { sketch: { ...p.sketch, ...partial } }));

  const edit = (doc: PartDoc, ops: readonly Record<string, unknown>[], more: object): Promise<schema.PartEditOut> => {
    const { client, projectId } = ctx.conn();
    return client.call("part.edit", { projectId, part: doc.part, ops: ops as unknown as schema.PartOp[], ...more });
  };
  const saved = (doc: PartDoc, s: SketchMode): boolean => s.feature !== null && doc.features.some((f) => f.id === s.feature);
  /** The op that puts the drawing in the part. */
  const whole = (doc: PartDoc, s: SketchMode, fields: SketchFields): Record<string, unknown> => (saved(doc, s) ? { op: "change_feature", feature: s.feature, set: fields } : { op: "add_feature", name: s.name, ...placeAtBar(doc.features, slice().bar), feature: { kind: "sketch", ...fields } });

  // ---- solving --------------------------------------------------------------------

  const which = (doc: PartDoc, s: SketchMode): Pick<schema.PartSketchIn, "feature" | "after" | "before"> => (saved(doc, s) ? { feature: s.feature } : placeAtBar(doc.features, slice().bar));
  /** Its plane, with nothing drawn on it. */
  const bare = (fields: SketchFields): SketchFields => ({ ...fields, entities: [], constraints: [], dimensions: [], shapes: [] });

  /** `part.sketch` about the drawing, which the part need not have: a new one goes where it would be saved. */
  const ask = (doc: PartDoc, s: SketchMode, fields: SketchFields, more: Pick<schema.PartSketchIn, "tool" | "drag" | "place"> = {}): Promise<schema.PartSketchOut> => {
    const { client, projectId } = ctx.conn();
    return client.call("part.sketch", { projectId, part: doc.part, ...which(doc, s), sketch: fields, ...more });
  };
  const solve = async (doc: PartDoc, s: SketchMode, fields: SketchFields): Promise<Solved> => (fields.entities.length === 0 ? NOTHING : (await ask(doc, s, fields)).solved);
  /** The drawing the session can be asked about by name, as it stands here once it is solved. */
  let named: { fields: SketchFields; name: string } | null = null;

  /** What `frame` is of, or is being asked for: the opening, the part as it is, and the plane. */
  let lies = { opened: -1, on: "", plane: "" };
  /**
   * Has the axes worked out where they are not those of what is open now. That
   * can take as long as a build, so solving does not wait for it. The ones there
   * are stay for as long as the plane is the same one. How it is turned on that
   * plane only changes with the part, and a tool's answer spells it out where
   * nothing was said of it.
   */
  const place = async (doc: PartDoc, s: SketchMode, fields: SketchFields): Promise<void> => {
    const now = { opened, on: doc.revision, plane: JSON.stringify(Object.entries(fields.on).toSorted(([a], [b]) => (a < b ? -1 : 1))) };
    const was = lies;
    if (now.opened === was.opened && now.on === was.on && now.plane === was.plane) return;
    lies = now;
    if (now.opened === was.opened && now.plane !== was.plane) patch({ frame: null });
    if (s.apart !== null) patch({ apart: null });
    const said = (frame: schema.PartSketchFrame | null, apart: string | null): void => (lies === now && opened === now.opened ? patch({ frame, apart }) : undefined);
    try {
      const { frame } = await ask(doc, s, bare(fields), { place: true });
      said(frame ?? null, frame == null ? "Where its plane lies is not known." : null);
    } catch (e) {
      said(null, inWords(e, doc));
    }
  };

  /** Asks how the drawing stands, and moves it to where the solver puts it. */
  const settle = async (inferred: readonly string[] = []): Promise<void> => {
    const n = ++asks;
    const { sketch: s, doc } = slice();
    if (s?.fields == null || doc === null || s.stale) return;
    void place(doc, s, s.fields);
    patch({ asking: true });
    let fields = s.fields;
    try {
      const asked = async (): Promise<{ solved: Solved; name?: string | null | undefined }> => {
        if (fields.entities.length === 0) return { solved: NOTHING };
        const { solved, drawing } = await ask(doc, s, fields);
        return { solved, name: drawing };
      };
      let { solved, name } = await asked();
      const idle = inferred.filter((id) => solved.rules?.[id] !== undefined && solved.rules[id] !== "satisfied");
      if (idle.length > 0 && n === asks) {
        fields = { ...fields, constraints: fields.constraints.filter((c) => !idle.includes(c.id)) };
        ({ solved, name } = await asked());
      }
      if (n !== asks) return;
      const good = solves(solved);
      if (good) fields = settled(fields, solved);
      named = name == null ? null : { fields, name };
      patch({ asking: false, solved, fields, ...(good ? { drawn: solved.drawn } : {}) });
    } catch (e) {
      if (n === asks) patch({ asking: false, error: { text: message(e), hint: null } });
    }
  };

  const take = (fields: SketchFields, inferred: readonly string[] = []): Promise<void> => {
    const s = slice().sketch;
    if (s === null || s.fields === null || isShut(s)) return Promise.resolve();
    patch({ fields, past: [...s.past, s.fields], future: [], error: null, notes: [], refused: null });
    return settle(inferred);
  };

  const goTo = (way: "past" | "future"): boolean => {
    const s = slice().sketch;
    const to = s?.[way].at(-1);
    if (s?.fields == null || to === undefined || isShut(s)) return false;
    const other = way === "past" ? "future" : "past";
    patch({ fields: to, [way]: s[way].slice(0, -1), [other]: [...s[other], s.fields], error: null, notes: [], refused: null });
    void settle();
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

  const open = (doc: PartDoc, s: Pick<SketchMode, "feature" | "name" | "fields" | "was" | "frame">): void => {
    renew();
    ctx.patch("parts", {
      problem: null,
      picks: [],
      feature: s.feature,
      cancelled: null,
      sketch: { part: doc.part, on: doc.revision, stale: false, solved: null, drawn: undefined, asking: false, working: false, saving: false, error: null, notes: [], past: [], future: [], base: null, apart: null, refused: null, ...s },
    });
    void readBase();
    void settle();
  };

  const free = (): PartDoc | null => {
    const { doc, dialog, sketch, open: id } = slice();
    return dialog === null && sketch === null && doc?.part === id ? doc : null;
  };

  const close = (): void => {
    renew();
    asks++;
    ctx.patch("parts", (p) => ({ sketch: null, picks: [], feature: p.sketch?.feature ?? null }));
  };

  /** The drawing on the part as it is now. */
  const follow = (s: SketchMode, doc: PartDoc): void => {
    // A drag goes on with the next move, on what the sketch is now.
    renew();
    const now = doc.features.find((f) => f.id === s.feature);
    const theirs = now === undefined ? null : sketchFields(now.fields ?? {});
    // The sketch it changed is gone: what was drawn becomes a new one.
    const fields = s.fields === null || theirs === null || s.was === null ? s.fields : rebased(s.was, s.fields, theirs);
    patch({ on: doc.revision, stale: false, base: null, working: false, error: s.working ? { text: "The part changed while that was worked out, so it was not done. Do it again on the sketch as it is now.", hint: null } : null, refused: null, fields, was: theirs, ...(now === undefined ? { feature: null, ...(s.feature === null ? {} : { name: freeName(doc.features, "Sketch") }) } : { name: now.name }), ...(theirs === null ? {} : { past: isTouched(s) ? [theirs] : [] }), future: [] });
    void readBase();
    void settle();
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

  /** The sketch that is being written. It can be left meanwhile for another part, and come back. */
  const written = (part: string): SketchMode | null => [slice().sketch, slice().sketches[part]].find((s) => s?.part === part && s.saving) ?? null;
  /** Changes that one wherever it is by now; null takes it away. */
  const onWritten = (part: string, change: Partial<SketchMode> | null): void => {
    const s = written(part);
    if (s === null) return;
    const now = change === null ? null : { ...s, ...change };
    ctx.patch("parts", (p) => {
      if (p.sketch === s) return { sketch: now };
      const { [part]: _, ...rest } = p.sketches;
      return { sketches: now === null ? rest : { ...rest, [part]: now } };
    });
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
  /** Lets go of it where it is by then, which is a change of the drawing. False where nothing came of it. */
  const putDown = async (): Promise<boolean> => {
    const h = held;
    if (h === null) return false;
    h.done = true;
    h.wake?.();
    await h.busy;
    if (held !== h) return false;
    const solved = h.last?.solved as Solved | undefined;
    letGo();
    const now = slice().sketch;
    if (now?.fields == null || solved === undefined || !solves(solved)) return false;
    patch({ fields: settled(h.base, solved), past: [...now.past, h.base], future: [], error: null });
    return true;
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

  /** One frame: by the name of the drawing where the session has it, which is a fraction of the work, and else the whole of it, which has a name from then on. */
  const frame = async (doc: PartDoc, s: SketchMode, base: SketchFields, drag: schema.PartSketchDrag): Promise<Solved> => {
    if (named?.fields === base) {
      const { client, projectId } = ctx.conn();
      try {
        return (await client.call("part.sketch", { projectId, part: doc.part, drawing: named.name, drag })).solved;
      } catch (e) {
        // It keeps the last few only.
        if (!(e instanceof RpcCallError) || (e.code !== "not_found" && e.api?.code !== "not_found")) throw e;
      }
    }
    const { solved, drawing } = await ask(doc, s, base, { drag });
    named = drawing == null ? null : { fields: base, name: drawing };
    return solved;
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
        const solved = await frame(doc, s, h.base, { of: h.of, ...(point ? {} : { from: [h.from[0], h.from[1]] }), to: [to[0], to[1]] });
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
    if (s === null || isShut(s)) return;
    if (s.fields === null) patch({ fields: emptySketch(on) });
    else patch({ fields: { ...s.fields, on }, past: [...s.past, s.fields], future: [] });
    ctx.patch("parts", { picks: [], feature: s.feature });
    void settle();
  };

  return {
    ...EMPTY_SKETCHING,
    newSketch(on): void {
      const doc = free();
      if (doc === null) return;
      const { picks, feature } = slice();
      const chosen = doc.features.find((f) => f.id === feature);
      const from: Ref | undefined = on ?? (chosen?.kind === "plane" ? { plane: chosen.id } : chosen?.kind === "mate_frame" ? { frame: chosen.id } : undefined);
      open(doc, { feature: null, name: freeName(doc.features, "Sketch"), fields: from === undefined ? null : emptySketch(from), was: null, frame: null });
      // The view says whether it is flat.
      const face = picks.findLast((p) => p.kind === "face" && p.name !== "");
      if (from === undefined && face !== undefined) ctx.patch("parts", { picks: [face] });
    },
    editSketch(id): void {
      const doc = free();
      const f = doc?.features.find((x) => x.id === id);
      if (doc === null || f?.kind !== "sketch") return;
      const fields = sketchFields(f.fields ?? {});
      open(doc, { feature: id, name: f.name, fields, was: fields, frame: f.frame ?? null });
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
      const alone: SketchFields = { ...bare(s.fields), entities: [{ id: "j1", type: "projected", from }] };
      try {
        return await solve(doc, s, alone);
      } catch (e) {
        return { why: message(e) };
      }
    },
    async outlinesOf(component): Promise<schema.ComponentOutlinesOut | { why: string }> {
      const { sketch: s, doc } = slice();
      if (s?.fields == null || doc === null) return { why: "The sketch was closed." };
      try {
        const { client, projectId } = ctx.conn();
        return await client.call("component.outlines", { projectId, component, part: doc.part, ...which(doc, s), sketch: bare(s.fields) });
      } catch (e) {
        return { why: inWords(e, doc) };
      }
    },
    async solvedSketch(id): Promise<schema.PartSketchOut | null> {
      const { doc } = slice();
      if (doc === null) return null;
      try {
        const { client, projectId } = ctx.conn();
        return await client.call("part.sketch", { projectId, part: doc.part, feature: id, place: true });
      } catch {
        return null;
      }
    },
    async applyTool(tool): Promise<boolean> {
      const { sketch: s, doc } = slice();
      if (s?.fields == null || doc === null || isShut(s)) return false;
      const n = opened;
      patch({ working: true, error: null, notes: [] });
      try {
        const { change, solved } = await ask(doc, s, s.fields, { tool });
        if (n !== opened) return false;
        if (change?.sketch == null) throw new Error("The tool answered without a sketch.");
        asks++;
        patch({ working: false, asking: false, fields: sketchFields(change.sketch), solved, drawn: solved.drawn, notes: change.notes ?? [], past: [...s.past, s.fields], future: [], refused: null });
        return true;
      } catch (e) {
        // Why it cannot, in the session's words.
        if (n === opened) patch({ working: false, error: { text: inWords(e, doc), hint: null } });
        return false;
      }
    },
    watchDrag(fn): () => void {
      watchers.add(fn);
      return () => void watchers.delete(fn);
    },
    async drag(next): Promise<void> {
      const { sketch: s, doc } = slice();
      // One that is being written takes what is held along.
      if (s?.saving === true) return;
      if (s?.fields == null || doc === null || isShut(s)) return letGo();
      if (next !== null) {
        held ??= { base: s.fields, of: next.of, from: next.from, to: next.to, last: null, asked: null, busy: null, wake: null, done: false };
        const h = held;
        // The same place again is no move: the pointer rests.
        if (dist(h.to, next.to) > 0) {
          h.to = next.to;
          h.wake?.();
        }
        h.busy ??= frames(h, doc, s).finally(() => {
          h.busy = null;
        });
        return h.busy;
      }
      if (await putDown()) await settle();
    },
    undoDraw: () => goTo("past"),
    redoDraw: () => goTo("future"),
    async confirmSketch(force = false): Promise<boolean> {
      const { sketch: open, doc, busy } = slice();
      if (open === null || doc === null || busy || isShut(open)) return false;
      ctx.patch("parts", { busy: true });
      patch({ error: null, saving: true });
      confirming = true;
      try {
        if (held !== null) await putDown();
        const s = written(doc.part);
        // The part is another by now, or is closed.
        if (s === null || slice().doc !== doc) return false;
        if (s.fields === null || (!isTouched(s) && s.feature !== null)) {
          close();
          return true;
        }
        const op = whole(doc, s, s.fields);
        const set = Object.fromEntries(Object.entries(s.fields).filter(([key, v]) => JSON.stringify(v) !== JSON.stringify(s.was?.[key])));
        const out = await edit(doc, [op["op"] === "change_feature" ? { ...op, set } : op], { label: `${op["op"] === "change_feature" ? "Change" : "Draw"} ${s.name}`, ...(force ? { allow_errors: true } : {}) });
        if (isNotKept(out)) {
          // The drawing stays, to be made again on the part as it is by then.
          ctx.patch("parts", { problem: { title: `${s.name} was not saved`, ...NOT_KEPT } });
          await read();
          return false;
        }
        const made = saved(doc, s) ? s.feature : (out.features?.find((f) => f.change === "added")?.id ?? null);
        if (!out.applied) {
          const only = out.refused?.reason === "feature_errors";
          onWritten(doc.part, { refused: { would: only ? broken(out, doc, made) : [], force: only }, error: { text: only ? "It would leave part of the part broken." : refusalText(out.refused ?? { messages: [out.summary] }, doc).messages.join(" "), hint: null } });
          return false;
        }
        if (slice().sketch?.saving === true) {
          renew();
          asks++;
          ctx.patch("parts", (p) => ({ sketch: null, picks: [], feature: made, ...(p.bar !== null && !saved(doc, s) && made !== null ? { bar: made } : {}) }));
        } else onWritten(doc.part, null);
        wrote(doc.part, out);
        await read();
        return true;
      } catch (e) {
        onWritten(doc.part, { error: { text: failureText(e), hint: null } });
        return false;
      } finally {
        confirming = false;
        ctx.patch("parts", { busy: false });
        onWritten(doc.part, { saving: false });
        const now = slice();
        if (now.sketch !== null && now.doc !== null) meet(now.doc);
      }
    },
    cancelSketch(): void {
      const s = slice().sketch;
      // What is being written cannot be taken back here: it is in the part, or it is refused and can be cancelled then.
      if (s === null || s.saving) return;
      close();
      if (isTouched(s)) ctx.patch("parts", { cancelled: { ...s, asking: false, working: false, error: null, refused: null } });
    },
    restoreSketch(): void {
      const { cancelled: s } = slice();
      const doc = free();
      if (s === null || doc === null || s.part !== doc.part) return;
      renew();
      ctx.patch("parts", { sketch: s, cancelled: null, picks: [], feature: s.feature });
      if (s.on === doc.revision) void settle();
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
        renew();
        ctx.patch("parts", ({ sketches: { [doc.part]: _, ...rest } }) => ({ sketches: rest, sketch: left, feature: left.feature }));
        if (left.on === doc.revision) void settle();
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
