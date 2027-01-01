/**
 * The open sketch over the part, square on: what is drawn in the colours of how
 * it stands, its dimensions and constraints, and the pointer and the keys that
 * draw. Everything is worked out on the sketch's plane (`Sheet`); only the
 * reach of the pointer is in pixels.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import { Icon } from "../../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../../state/store.ts";
import type { DragFrame, SketchMode, Units } from "../../../state/types.ts";
import { overlayOpen } from "../../assembly/partOps.ts";
import type { PreviewView } from "../../fabricate/previewView.ts";
import { pageKey } from "../PartPicking.tsx";
import { applyForm, confirm, constrain, construction, drawing as fieldsNow, drawOptions, geometryNow, plainWhy, projectIn, remove, takeTool, type Deck } from "./commands.ts";
import { constraintWords, fitting, kindOfConstraint, thingWords } from "./constrain.ts";
import { dimensionOf, kindOf, linesOf, measure, middleOf, sizeOf, takesMore, type DimensionLines } from "./dims.ts";
import { aimed, begin, clicked, ended, followed, onWhatIs, sketched, stepOf, type Drawing, type Finished } from "./draw.ts";
import { DimensionField, PlacedSizes } from "./fields.tsx";
import { sheetOf, SHEET, type Sheet, type SketchFrame } from "./frame.ts";
import { add, boxed, extent, geometryOf, hits, nearestOn, runsOf, sub, type Geo, type Geometry } from "./geom.ts";
import type { Snap } from "./infer.ts";
import { isShut, standing, type Dimension, type P2, type SketchFields } from "./model.ts";
import { refTo, traceOf, underOf, type Base } from "./onBase.ts";
import { besideIt, dimensionPaths, drawOver, labelAt, labelText, layOut, pathOf, type Layout, type Plan } from "./paint.ts";
import { ImportPanel, ProjectPanel, TextPanel, WordingPanel } from "./panels.tsx";
import { SketchStatus } from "./SketchStatus.tsx";
import { useSketchUi, type SketchUi } from "./sketchUi.ts";
import { ToolPanel } from "./ToolPanel.tsx";
import { FORMS, sideOf, TOOLS, twoCurves, type SketchTool } from "./tools.ts";
import { measured, sizeLabel, sizeWords } from "./values.ts";

/** How near the pointer has to be (CSS pixels). */
const REACH_PX = 7;
/** A press that moves less than this is a click. */
const CLICK_PX = 4;
/** The marks of what the pointer was on stay while it is on its way to them. */
const MARKS_PX = 52;
/** A step of the arrow keys; Alt takes the small one. */
const KEY_PX = 8;

/** Right and down by a step, as an arrow key says. */
const arrow = (key: string, step: number): [number, number] => [key === "ArrowRight" ? step : key === "ArrowLeft" ? -step : 0, key === "ArrowDown" ? step : key === "ArrowUp" ? -step : 0];

export interface SketchViewProps {
  store: AppStore;
  ui: SketchUi;
  sketch: SketchMode & { fields: SketchFields };
  view: RefObject<PreviewView | null>;
  host: RefObject<HTMLDivElement | null>;
  /** Null while its place on the part is not known. */
  at: SketchFrame | null;
  /** The part before the sketch, for what of it is projected; null where nothing is drawn of it. */
  base: Base | null;
  /** The straight edges that are seen behind it. */
  behind: Plan["behind"];
  /** Frames the drawing anew. */
  onFit: () => void;
  /** A new object with each frame drawn, so the drawing follows the camera. */
  frame: unknown;
}

interface Pointer {
  x: number;
  y: number;
  /** Shift: what is under it is taken for nothing but the place. */
  free: boolean;
  /** The arrow keys put it here, so the place is shown: no cursor is there. */
  keyed?: true;
}

export function SketchView({ store, ui, sketch, view, host, at, base, behind, onFit, frame }: SketchViewProps) {
  void frame;
  const state = useSketchUi(ui);
  const units = useAppState(store, (s) => s.ui.units);
  const deck = useMemo((): Deck => ({ store, ui }), [store, ui]);
  const [pointer, setPointer] = useState<Pointer | null>(null);
  const [box, setBox] = useState<{ from: Pointer; to: Pointer } | null>(null);
  const [near, setNear] = useState<string | null>(null);
  const [covered, setCovered] = useState<Plan["covered"]>([]);
  /** What the keys have taken hold of, and where. */
  const [grip, setGrip] = useState<{ of: string; from: P2 } | null>(null);
  const camera = view.current?.pickCamera() ?? null;
  const sheet = camera === null ? null : sheetOf(at ?? SHEET, camera);
  const all = useMemo(() => geometryNow(deck), [deck, sketch.fields, sketch.solved, sketch.drawn]);
  const stand = useMemo(() => standing(sketch.fields, sketch.solved), [sketch.fields, sketch.solved]);

  const place = useCallback((p: Pointer): P2 | null => {
    const c = view.current?.pickCamera();
    return c === undefined ? null : sheetOf(at ?? SHEET, c).from(p.x, p.y);
  }, [view, at]);

  // A line that goes on starts where the solver has put the end of the last one.
  const d = state.drawing === null ? null : followed(state.drawing, all);
  const p = pointer === null || sheet === null ? null : sheet.from(pointer.x, pointer.y);
  const reach = sheet === null ? 1 : REACH_PX / sheet.scale;
  const snap = d === null || p === null ? null : aimed(d, p, { all, reach, ...skipOf(d) }, pointer!.free);
  const projecting = state.tool === "project" && base !== null;
  const under = !projecting || pointer === null || camera === null ? null : underOf(base, camera, pointer.x, pointer.y, at);
  const over = d !== null || projecting || p === null || box !== null ? null : overOf(all, p, reach, state.tool, ui);

  const latest = useRef({ all, d, place, state, over, sketch, reach, base, at });
  latest.current = { all, d, place, state, over, sketch, reach, base, at };

  useEffect(() => {
    ui.reset();
    // The next one begins with nothing in hand, while its plane is chosen too.
    return () => ui.reset();
  }, [ui, sketch.part, sketch.feature === null]);

  // What the keys hold is let go with the sketch as it was.
  const shut = isShut(sketch);
  useEffect(() => {
    if (shut) setGrip(null);
  }, [shut]);

  /** The pointer is here, by hand or by the arrow keys. */
  const goTo = useCallback(
    (to: Pointer | null): void => {
      setPointer(to);
      const { all: g, place: on, reach: r } = latest.current;
      const q = to === null ? null : on(to);
      if (q === null) return setNear(null);
      const [first] = hits(g, q, r);
      setNear((was) => {
        if (first !== undefined && first.builtIn !== true) return first.id;
        const old = was === null ? undefined : g.get(was);
        const away = old === undefined ? null : sub(nearestOn(old, q), q);
        return away !== null && Math.hypot(...away) * (REACH_PX / r) < MARKS_PX ? was : null;
      });
    },
    [],
  );

  const finish = useCallback(
    (f: Finished): void => {
      ui.set({ drawing: f.next, sizes: f.sizes.length === 0 ? null : { made: f.made, list: f.sizes }, picks: [], wordingWhy: null });
      void store.getState().parts.draw(f.fields, f.inferred);
    },
    [store, ui],
  );

  const click = useCallback(
    (to: Pointer, more: boolean): void => {
      const { all: g, d: drawn, state: s, place: on, reach: r, sketch: m } = latest.current;
      const fields = fieldsNow(deck);
      const q = on(to);
      if (q === null || fields === null || isShut(m)) return;
      store.getState().parts.clearSketchError();
      if (drawn !== null) {
        const where = aimed(drawn, q, { all: g, reach: r, ...skipOf(drawn) }, to.free);
        const options = drawOptions(deck, drawn.tool, s.wording);
        if ("why" in options) return ui.set({ wordingWhy: options.why });
        const got = clicked(fields, drawn, where, s.construction, options);
        // Twice on one spot ends a run of lines.
        if (got === null) return ui.set({ drawing: begin(drawn.tool) });
        if ("drawing" in got) return ui.set({ drawing: got.drawing, sizes: null });
        if (drawn.tool === "text") {
          // Letters the font does not have would leave a text that nobody sees.
          void store
            .getState()
            .parts.tryDraw(got.finished.fields)
            .then((solved) => {
              if ("why" in solved) return ui.set({ wordingWhy: plainWhy(solved.why) });
              // What was drawn meanwhile stays.
              const now = fieldsNow(deck);
              const all = geometryNow(deck);
              const again = now === null ? null : clicked(now, followed(drawn, all), onWhatIs(where, all), s.construction, options);
              if (again !== null && "finished" in again) finish(again.finished);
            });
          return;
        }
        return finish(got.finished);
      }
      if (s.tool === "project") {
        const { base: part, at: lies } = latest.current;
        const c = view.current?.pickCamera();
        const t = part === null || c === undefined ? null : underOf(part, c, to.x, to.y, lies);
        const ref = t === null ? null : refTo(t);
        if (t !== null) void (ref === null ? Promise.resolve("It has no lasting name, so nothing can follow it.") : projectIn(deck, ref)).then((why) => ui.set({ wordingWhy: why }));
        return;
      }
      const hit = overOf(g, q, r, s.tool, ui);
      const { tool } = s;
      if (tool === "trim" || tool === "extend" || tool === "split") {
        if (hit !== null) void store.getState().parts.applyTool({ do: tool, of: hit.id, at: tool === "split" ? [nearestOn(hit, q)] : nearestOn(hit, q) });
        return;
      }
      if (tool === "dimension") return dimensionClick(deck, g, hit, q, units);
      if (tool.startsWith("constrain:")) {
        if (hit === null) return;
        const picks = s.picks.includes(hit.id) ? s.picks.filter((x) => x !== hit.id) : [...s.picks, hit.id];
        const kind = kindOfConstraint(tool.slice("constrain:".length));
        const fit = fitting(kind, picks.flatMap((id) => g.get(id) ?? []));
        if (fit !== null && "of" in fit) {
          ui.set({ picks: [] });
          void constrain(deck, kind.type, fit.of);
        } else ui.set({ picks: fit === null ? [hit.id] : picks });
        return;
      }
      if (s.form !== null) return formClick(deck, g, hit, q);
      if (hit === null) {
        if (!more) ui.set({ picks: [], field: null, sizes: null });
        return;
      }
      ui.set({ picks: s.picks.includes(hit.id) ? s.picks.filter((x) => x !== hit.id) : [...s.picks, hit.id], field: null, sizes: null });
    },
    [deck, store, ui, units, view, finish],
  );

  // The host hears the pointer before the camera does: the left button draws, and never turns the view.
  useEffect(() => {
    const el = host.current;
    if (el === null) return;
    let press: { from: Pointer; at: P2; of: string | null; moved: boolean } | null = null;
    const here = (e: PointerEvent): Pointer => {
      const r = el.getBoundingClientRect();
      return { x: e.clientX - r.left, y: e.clientY - r.top, free: e.shiftKey };
    };
    const own = (e: Event): boolean => e.target instanceof Element && e.target.closest("[data-sketch-ui]") !== null;
    const down = (e: PointerEvent): void => {
      if (own(e) || e.button !== 0) return;
      e.stopPropagation();
      e.preventDefault();
      // What was being typed is taken before the click is.
      el.querySelector<HTMLElement>("canvas")?.focus({ preventScroll: true });
      const from = here(e);
      const { place: on, all: g, reach: r, state: s, sketch: m } = latest.current;
      const q = on(from);
      if (q === null || isShut(m)) return;
      el.setPointerCapture?.(e.pointerId);
      const hit = s.tool === "select" ? overOf(g, q, r, "select", ui) : null;
      press = { from, at: q, of: hit === null || hit.builtIn === true ? null : hit.id, moved: false };
    };
    const move = (e: PointerEvent): void => {
      if (press === null && own(e)) return;
      const to = here(e);
      if (press === null) return goTo(to);
      if (Math.hypot(to.x - press.from.x, to.y - press.from.y) >= CLICK_PX) press.moved = true;
      if (!press.moved || latest.current.state.tool !== "select") return goTo(to);
      const q = latest.current.place(to);
      if (q === null) return;
      if (press.of === null) setBox({ from: press.from, to });
      else void store.getState().parts.drag({ of: press.of, from: press.at, to: q });
    };
    // The browser holds a move back until the page's next frame. What is dragged is asked for before that, or it is a frame late.
    const raw = (e: Event): void => {
      if (press?.of != null && press.moved) move(e as PointerEvent);
    };
    const up = (e: PointerEvent): void => {
      const was = press;
      press = null;
      if (was === null) return;
      const to = here(e);
      setBox(null);
      goTo(to);
      if (!was.moved || latest.current.state.tool !== "select") return click(to, e.shiftKey);
      if (was.of !== null) return void store.getState().parts.drag(null);
      const q = latest.current.place(to);
      if (q === null) return;
      const found = boxed(latest.current.all, was.at, q, to.x >= was.from.x ? "inside" : "touch");
      ui.set({ picks: [...new Set([...(e.shiftKey ? ui.get().picks : []), ...found])], field: null });
    };
    const cancel = (): void => {
      if (press?.of != null && press.moved) void store.getState().parts.drag(null);
      press = null;
      setBox(null);
    };
    const leave = (): void => {
      if (press === null) goTo(null);
    };
    const quiet = (e: Event): void => e.preventDefault();
    el.addEventListener("pointerdown", down, true);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerrawupdate", raw);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", cancel);
    el.addEventListener("pointerleave", leave);
    el.addEventListener("contextmenu", quiet);
    return () => {
      cancel();
      el.removeEventListener("pointerdown", down, true);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerrawupdate", raw);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", cancel);
      el.removeEventListener("pointerleave", leave);
      el.removeEventListener("contextmenu", quiet);
    };
  }, [host, store, ui, goTo, click]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      // Shift is watched while it is held, wherever the pointer rests.
      if (e.key === "Shift" && pointer !== null && pointer.free !== (e.type === "keydown")) setPointer({ ...pointer, free: e.type === "keydown" });
      if (e.type !== "keydown" || e.defaultPrevented || !pageKey(e) || overlayOpen(document)) return;
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        e.preventDefault();
        void confirm(deck);
        return;
      }
      if (e.metaKey || e.ctrlKey) return;
      const s = ui.get();
      const canvas = host.current?.querySelector("canvas") ?? null;
      const atView = e.target === canvas || e.target === document.body;
      const take = (): void => e.preventDefault();
      const letGo = (): void => {
        setGrip(null);
        void store.getState().parts.drag(null);
      };
      if (grip !== null && (e.key === "Escape" || e.key === "Enter" || e.code === "KeyG")) {
        take();
        letGo();
        return;
      }
      if (e.key === "Escape") {
        take();
        // A curve that goes on is done when it is left, as a run of lines is.
        const options = s.drawing === null ? null : drawOptions(deck, s.tool, s.wording);
        const fields = fieldsNow(deck);
        const done = d === null || options === null || "why" in options || fields === null || isShut(sketch) ? null : ended(fields, d, s.construction, options);
        if (done !== null) finish(done.finished);
        else back(deck);
        return;
      }
      if (e.key.startsWith("Arrow") && atView && canvas !== null) {
        // Both slide the view.
        if (e.altKey && e.shiftKey) return;
        take();
        const step = e.altKey ? 1 : KEY_PX;
        const from = pointer ?? { x: canvas.clientWidth / 2 || (sheet?.w ?? 0) / 2, y: canvas.clientHeight / 2 || (sheet?.h ?? 0) / 2, free: false };
        const [dx, dy] = arrow(e.key, step);
        const to = { x: from.x + dx, y: from.y + dy, free: e.shiftKey, keyed: true as const };
        goTo(to);
        const q = grip === null ? null : place(to);
        if (q !== null) void store.getState().parts.drag({ of: grip!.of, from: grip!.from, to: q });
        return;
      }
      if (e.altKey) return;
      if (e.key === "Enter" && atView) {
        take();
        if (s.form !== null && pointer === null) void applyForm(deck);
        else if (pointer !== null) click(pointer, false);
        return;
      }
      if (e.key === "Delete" || e.key === "Backspace") {
        take();
        remove(deck, s.picks);
        return;
      }
      if (e.key === " " && atView) {
        take();
        ui.set({ picks: [] });
        return;
      }
      const first = host.current?.querySelector<HTMLInputElement>("[data-sketch-size]") ?? null;
      if (first !== null && atView && ((e.key === "Tab" && !e.shiftKey) || /^[\d.=]$/.test(e.key))) {
        // What is typed goes into the first size of what was just drawn.
        if (e.key === "Tab") take();
        first.focus();
        return;
      }
      if (e.shiftKey) return;
      if (e.code === "KeyG" && atView) {
        take();
        const q = pointer === null ? null : place(pointer);
        if (q !== null && s.tool === "select" && over !== null && over.builtIn !== true && !isShut(sketch)) setGrip({ of: over.id, from: q });
        return;
      }
      if (e.code === "KeyQ") {
        take();
        construction(deck);
        return;
      }
      const tool = Object.entries(TOOLS).find(([, t]) => t.key !== undefined && e.code === `Key${t.key}`)?.[0];
      if (tool !== undefined) {
        take();
        takeTool(deck, tool as SketchTool);
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
    };
  });

  const picked = new Set(state.form === null ? state.picks : [...state.form.picks.of, ...state.form.picks.by]);
  const plan: Plan | null = sheet === null ? null : { fields: sketch.fields, sheet, units, labels: state.labels, field: state.field, shown: sketch.fields.constraints.filter((c) => state.marks || picked.has(c.id) || c.of.some((id) => id === near || picked.has(id))), near, covered, behind };
  const laid = plan === null ? null : layOut(plan, all);
  // What the page lays over the sheet: a number or a mark under it could not be read.
  useLayoutEffect(() => {
    const stage = host.current;
    if (stage === null) return;
    const from = stage.getBoundingClientRect();
    const now = [...(stage.closest(".rw-part-view")?.querySelectorAll(".rw-view-cube, .rw-sketch__legend, .rw-sketch__pills, .rw-sketch__form") ?? [])].map((e) => e.getBoundingClientRect()).filter((b) => b.width > 0).map((b) => ({ x: b.left - from.left, y: b.top - from.top, w: b.width, h: b.height }));
    setCovered((was) => (was.length === now.length && was.every((a, i) => (["x", "y", "w", "h"] as const).every((k) => Math.abs(a[k] - now[i]![k]) < 1)) ? was : now));
  });

  // A frame of a drag is drawn into what is drawn already, as soon as it comes. React has the drawing from before
  // the drag until it is over, so what it draws then, or meanwhile, is drawn over again.
  const dragged = useRef<{ frame: DragFrame | null; kept: Layout["kept"] | undefined }>({ frame: null, kept: undefined });
  const repaint = useRef(false);
  const whole = useRef<HTMLDivElement>(null);
  const plans = useRef(plan);
  plans.current = plan;
  const stood = useRef(laid?.kept);
  stood.current = laid?.kept;
  const paint = useCallback((): void => {
    const { frame: f } = dragged.current;
    if (whole.current === null || plans.current === null || f === null) return;
    repaint.current = true;
    dragged.current.kept = drawOver(whole.current, plans.current, geometryOf(f.fields, f.solved), f.solved.driven, true, dragged.current.kept ?? stood.current);
  }, []);
  useEffect(
    () =>
      store.getState().parts.watchDrag((f) => {
        dragged.current.frame = f;
        if (f === null) dragged.current.kept = undefined;
        paint();
      }),
    [store, paint],
  );
  useLayoutEffect(() => {
    if (dragged.current.frame !== null) return paint();
    if (!repaint.current || whole.current === null || plan === null) return;
    repaint.current = false;
    drawOver(whole.current, plan, all, sketch.solved?.driven, isAnswered(sketch));
    delete whole.current.dataset["dragging"];
  });

  if (sheet === null || laid === null) return null;
  const { gap, marks, spots, ties, typed, offsetOf, linesFor } = laid;
  const lit = new Set(sketch.fields.constraints.filter((c) => picked.has(c.id)).flatMap((c) => c.of).concat(sketch.fields.dimensions.filter((x) => picked.has(x.id)).flatMap((x) => x.of)));
  const target = snap === null ? null : [snap.on?.of, snap.way?.of].filter((x) => x !== undefined);
  const live = d === null || snap === null ? null : sketched(d, snap, { sides: Math.min(64, Math.max(3, Math.round(Number(state.wording.sides)) || 3)) });
  // Where a new dimension goes: with the pointer until it is put down.
  const pending = state.tool === "dimension" && state.field === null && p !== null ? pendingOf(all, state.picks, p) : null;
  const curves = [...all.values()].filter((g) => g.builtIn !== true && g.kind !== "point");
  const points = [...all.values()].filter((g): g is Geo & { kind: "point" } => g.builtIn !== true && g.kind === "point");
  const faults = state.faults ? (sketch.solved?.regions?.faults ?? []) : [];
  const trace = under === null || camera === null ? null : traceOf(base!, under, camera);
  /** A text that is there says what it says in the same form it was made with. */
  const text = state.tool === "select" && state.picks.length === 1 ? sketch.fields.entities.find((e) => e.id === state.picks[0] && e.type === "text") : undefined;
  const cls = (g: Geo): Record<string, string | undefined> => ({
    "data-state": stand.of(g.id),
    "data-over": over?.id === g.id || target?.includes(g.id) === true ? "true" : undefined,
    "data-picked": picked.has(g.id) ? "true" : lit.has(g.id) ? "lit" : undefined,
    "data-construction": g.construction ? "true" : undefined,
  });
  const said = (id: string): { "aria-label": string; title: string } => {
    const w = constraintWords(sketch.fields, sketch.fields.constraints.find((c) => c.id === id)!);
    return { "aria-label": w, title: `${w}. Delete removes it.` };
  };
  const words = snap?.way?.type ?? snap?.on?.type ?? null;

  return (
    <div ref={whole} className="rw-sketch" data-testid="sketch" data-tool={state.tool} data-status={sketch.solved?.status ?? "none"} data-asking={sketch.asking || sketch.working ? "true" : undefined} data-stale={sketch.stale ? "true" : undefined} data-saving={sketch.saving ? "true" : undefined}>
      <svg className="rw-sketch__sheet" width="100%" height="100%" aria-hidden>
        <Grid sheet={sheet} units={units} />
        {trace !== null && ("d" in trace ? <path className="rw-sketch__under" data-testid="sketch.under" data-filled={trace.filled ? "true" : undefined} data-nameless={under!.name === "" ? "true" : undefined} d={trace.d} /> : <circle className="rw-sketch__under" data-testid="sketch.under" cx={trace.x} cy={trace.y} r={6} />)}
        <Axes sheet={sheet} over={over?.id ?? null} target={target} picked={picked} />
        {curves.map((g) => (
          <g key={g.id} className="rw-sketch__curve" data-testid="sketch.curve" data-id={g.id} data-kind={g.kind} {...cls(g)}>
            {runsOf(g).map((r, i) => (
              <path key={i} d={pathOf(sheet, r)} />
            ))}
          </g>
        ))}
        {points.map((g) => {
          const s = sheet.to(g.at);
          return s === null ? null : <circle key={g.id} className="rw-sketch__point" data-testid="sketch.point" data-id={g.id} {...cls(g)} cx={s.x} cy={s.y} r={over?.id === g.id || picked.has(g.id) || target?.includes(g.id) === true ? 4.5 : 2.6} />;
        })}
        {faults.flatMap((f) => (f.at ?? []).map((q, i) => ({ q, key: `${f.message}${i}` }))).map(({ q, key }) => {
          const s = sheet.to(q);
          return s === null ? null : <circle key={key} className="rw-sketch__fault" data-testid="sketch.fault" cx={s.x} cy={s.y} r={8} />;
        })}
        {sketch.fields.dimensions.map((x) => (state.field?.id === x.id ? null : <DimensionShape key={x.id} id={x.id} sheet={sheet} lines={linesFor(x)} driven={x.driven === true} conflict={stand.conflicts.includes(x.id)} picked={picked.has(x.id)} />))}
        {state.field !== null && <DimensionShape sheet={sheet} lines={linesOf(state.field.dimension, all, state.field.offset, gap)} driven={false} conflict={false} picked />}
        {pending !== null && <DimensionShape sheet={sheet} lines={linesOf(pending.dimension, all, pending.offset, gap)} driven={false} conflict={false} picked />}
        {marks.map((m, i) => (
          <path key={`${m.id}${m.of}`} className="rw-sketch__tie" d={ties[i]} />
        ))}
        {state.ghost !== null && <path className="rw-sketch__live" data-testid="sketch.ghost" d={state.ghost.map((r) => pathOf(sheet, r)).join("")} />}
        {live?.runs.map((r, i) => (
          <path key={i} className="rw-sketch__live" data-testid="sketch.live" data-construction={state.construction ? "true" : undefined} d={pathOf(sheet, r)} />
        ))}
        {d?.places.map((s, i) => {
          const c = sheet.to(s.at);
          return c === null ? null : <circle key={i} className="rw-sketch__placed" cx={c.x} cy={c.y} r={3} />;
        })}
        {snap !== null && <SnapMark sheet={sheet} snap={snap} />}
        {/* A click that draws is where the cross is, and the arrow keys have no cursor. For the rest the cursor says it. */}
        {pointer !== null && (d !== null || pointer.keyed === true) && <Cross at={snap === null ? pointer : (sheet.to(snap.at) ?? pointer)} />}
        {box !== null && <rect className="rw-sketch__box" data-testid="sketch.box" data-mode={box.to.x >= box.from.x ? "inside" : "touch"} x={Math.min(box.from.x, box.to.x)} y={Math.min(box.from.y, box.to.y)} width={Math.abs(box.to.x - box.from.x)} height={Math.abs(box.to.y - box.from.y)} />}
      </svg>
      <div className="rw-sketch__labels">
        {marks.map((m, i) => (
          <button
            key={`${m.id}${m.of}`}
            type="button"
            data-sketch-ui
            className="rw-sketch__mark"
            data-testid="sketch.mark"
            data-id={m.id}
            data-type={m.type}
            data-of={m.of}
            data-conflict={stand.conflicts.includes(m.id) ? "true" : undefined}
            data-lit={m.of === near || m.of === over?.id || picked.has(m.of) ? "true" : undefined}
            aria-pressed={state.picks.includes(m.id)}
            {...said(m.id)}
            style={{ left: spots[i]!.x, top: spots[i]!.y }}
            onClick={() => ui.set({ picks: state.picks.includes(m.id) ? [] : [m.id] })}
          >
            <Icon name={kindOfConstraint(m.type).icon} size={15} />
          </button>
        ))}
        {sketch.fields.dimensions.map((x) => (state.field?.id === x.id ? null : <DimensionLabel key={x.id} deck={deck} sheet={sheet} dimension={x} all={all} offset={offsetOf(x.id)} lines={linesFor(x)} sketch={sketch} units={units} conflict={stand.conflicts.includes(x.id)} picked={picked.has(x.id)} />))}
        {pending !== null && <PendingLabel sheet={sheet} lines={linesOf(pending.dimension, all, pending.offset, gap)} text={sizeLabel(measure(pending.dimension, all) ?? 0, kindOf(pending.dimension), units)} />}
        {live !== null && live.sizes.length > 0 && pointer !== null && (
          <span className="rw-sketch__live-size" data-testid="sketch.live-size" style={{ left: pointer.x + 20, top: pointer.y + 18 }}>
            {live.sizes.map((s) => (
              <span key={s.title}>
                {live.sizes.length > 1 && <i>{s.title}</i>}
                {sizeWords(s.size, s.kind, units)}
              </span>
            ))}
          </span>
        )}
        {words !== null && pointer !== null && snap !== null && !(state.sizes !== null && d?.places.length === 0) && (
          <span className="rw-sketch__inferred" data-testid="sketch.inferred" data-type={words} data-with={snap.way !== null && snap.on !== null ? snap.on.type : undefined} style={{ left: pointer.x + 20, top: pointer.y - 30 }}>
            {[snap.way?.type, snap.on?.type].filter((x) => x !== undefined).map((t) => (
              <Icon key={t} name={kindOfConstraint(t).icon} size={15} />
            ))}
            {kindOfConstraint(words).title}
          </span>
        )}
        {state.sizes !== null && <PlacedSizes deck={deck} sizes={state.sizes} all={all} at={placeOfSizes(sheet, all, state.sizes.made)} />}
        {state.field !== null && <DimensionField deck={deck} field={state.field} is={sizeWords(measure(state.field.dimension, all) ?? 0, kindOf(state.field.dimension), units)} at={typed} />}
      </div>
      <ToolPanel deck={deck} sketch={sketch} all={all} />
      {(state.tool === "polygon" || state.tool === "text") && <WordingPanel deck={deck} />}
      {text !== undefined && <TextPanel key={text.id} deck={deck} id={text.id} sketch={sketch} />}
      {state.tool === "project" && <ProjectPanel deck={deck} why={state.wordingWhy} />}
      {state.tool === "import" && <ImportPanel deck={deck} onDone={onFit} />}
      <SketchStatus deck={deck} sketch={sketch} hint={state.field !== null ? (state.field.twice ? "" : "Type a size or an expression; Enter accepts, Escape leaves it") : under !== null ? `${base!.words.full(under)}${under.name === "" ? ": it has no lasting name, so nothing can follow it" : ""}` : grip !== null ? `The arrows move ${thingWords(sketch.fields, grip.of).toLowerCase()}; G lets go` : hintOf(d, state.tool, state.picks.length, over === null ? null : thingWords(sketch.fields, over.id))} />
    </div>
  );
}

/** Its own last point is nothing to end on. */
const skipOf = (d: Drawing): { skip?: ReadonlySet<string> } => (d.chain === null ? {} : { skip: new Set([d.chain.last, d.chain.line]) });

/** What a click with this tool would take. */
function overOf(all: Geometry, p: P2, reach: number, tool: SketchTool, ui: SketchUi): Geo | null {
  const found = hits(all, p, reach);
  const { form, picks } = ui.get();
  if (tool === "trim" || tool === "extend" || tool === "split") return found.find((g) => g.kind !== "point" && g.builtIn !== true) ?? null;
  if (form !== null) {
    const role = FORMS[tool]?.roles.find((r) => r.key === form.active);
    return found.find((g) => role?.takes(g) === true) ?? null;
  }
  if (tool.startsWith("constrain:")) {
    const kind = kindOfConstraint(tool.slice("constrain:".length));
    const held = picks.flatMap((id) => all.get(id) ?? []);
    return found.find((g) => fitting(kind, [...held, g]) !== null) ?? found.find((g) => fitting(kind, [g]) !== null) ?? null;
  }
  if (tool === "dimension") {
    const held = picks.flatMap((id) => all.get(id) ?? []);
    return found.find((g) => !picks.includes(g.id) && (held.length === 0 ? g.builtIn !== true || takesMore([g]) : takesMore(held) && dimensionOf([...held, g], null) !== null)) ?? null;
  }
  return found.find((g) => g.builtIn !== true) ?? found[0] ?? null;
}

function pendingOf(all: Geometry, picks: readonly string[], p: P2): { dimension: NonNullable<ReturnType<typeof dimensionOf>>; offset: P2 } | null {
  const dimension = dimensionOf(picks.flatMap((id) => all.get(id) ?? []), p);
  const from = dimension === null ? null : middleOf(dimension, all);
  return dimension === null || from === null ? null : { dimension, offset: sub(p, from) };
}

/** Another thing to measure, or where the size goes. */
function dimensionClick(deck: Deck, all: Geometry, hit: Geo | null, p: P2, units: Units): void {
  const { ui, store } = deck;
  const { picks } = ui.get();
  if (hit !== null) return ui.set({ picks: [...picks, hit.id].slice(0, 2), field: null });
  const put = pendingOf(all, picks, p);
  const size = put === null ? null : measure(put.dimension, all);
  if (put === null || size === null) return ui.set({ picks: [], field: null });
  const { dimension, offset } = put;
  const text = measured(size, kindOf(dimension), units);
  ui.set({ picks: [], field: { id: null, dimension, offset, text, why: null, twice: false } });
  // Whether the rest already sets it is known before anything is typed.
  const fields = fieldsNow(deck);
  if (fields === null) return;
  const probe = { ...fields, dimensions: [...fields.dimensions, { id: "d999999", ...dimension, value: text }] };
  void store
    .getState()
    .parts.tryDraw(probe)
    .then((s) => {
      const f = ui.get().field;
      if (f !== null && f.id === null && f.dimension === dimension && f.text === text && !("why" in s) && s.rules?.["d999999"] !== undefined && s.rules["d999999"] !== "satisfied") ui.set({ field: { ...f, twice: true } });
    });
}

function formClick(deck: Deck, all: Geometry, hit: Geo | null, p: P2): void {
  const { ui } = deck;
  const { form, tool } = ui.get();
  const spec = FORMS[tool];
  if (form === null || spec === undefined) return;
  const role = spec.roles.find((r) => r.key === form.active)!;
  if (hit === null) {
    // Beside the curve: the copy goes there.
    const of = form.picks.of[0] === undefined ? undefined : all.get(form.picks.of[0]);
    if (tool !== "offset" || of === undefined) return;
    ui.set({ form: { ...form, values: { ...form.values, other: sideOf(of, p) } } });
    void applyForm(deck);
    return;
  }
  const held = form.picks[role.key];
  const next = held.includes(hit.id) ? held.filter((x) => x !== hit.id) : [...held, hit.id].slice(-role.max);
  const picks = { ...form.picks, [role.key]: next };
  const other = spec.roles.find((r) => r.key !== role.key);
  // One thing is all it takes: on to what is still missing.
  const active = role.max === 1 && other !== undefined && form.picks[other.key].length < other.min ? other.key : role.key;
  ui.set({ form: { ...form, why: null, picks, active } });
  const fields = fieldsNow(deck);
  if ((tool === "fillet" || tool === "chamfer") && fields !== null && twoCurves(fields, all, next) !== null) document.querySelector<HTMLInputElement>("[data-sketch-form] input")?.focus();
}

/** One step back: what is being typed, drawn or picked, then the tool, then the sketch itself. */
function back({ store, ui }: Deck): void {
  const s = ui.get();
  if (s.field !== null) return ui.set({ field: null });
  if (s.sizes !== null && s.drawing?.chain == null) return ui.set({ sizes: null });
  if (s.drawing !== null && s.drawing.places.length > 0) return ui.set({ drawing: begin(s.drawing.tool), sizes: null });
  if (s.tool !== "select") return ui.set({ tool: "select", drawing: null, form: null, sizes: null, picks: [], wordingWhy: null, ghost: null });
  if (s.picks.length > 0) return ui.set({ picks: [] });
  store.getState().parts.cancelSketch();
}

function hintOf(d: Drawing | null, tool: SketchTool, picks: number, over: string | null): string {
  if (d !== null) return stepOf(d);
  if (tool === "dimension" && picks > 0) return picks === 1 ? "Click where the size goes, or pick another thing to measure to" : "Click where the size goes";
  if (tool === "select" && over !== null) return over;
  return TOOLS[tool]?.hint ?? "";
}

// ---- what is drawn --------------------------------------------------------------------

function edges(sheet: Sheet): { min: P2; max: P2 } | null {
  const c = [sheet.from(0, 0), sheet.from(sheet.w, 0), sheet.from(sheet.w, sheet.h), sheet.from(0, sheet.h)];
  if (c.some((x) => x === null)) return null;
  const by = (k: 0 | 1) => (c as P2[]).map((x) => x[k]);
  return { min: [Math.min(...by(0)), Math.min(...by(1))], max: [Math.max(...by(0)), Math.max(...by(1))] };
}

/** Lines at a round distance, about 40 pixels apart at the least. */
function Grid({ sheet, units }: { sheet: Sheet; units: Units }) {
  const e = edges(sheet);
  if (e === null) return null;
  const unit = units === "in" ? 25.4 : 1;
  const least = 40 / sheet.scale / unit;
  const ten = 10 ** Math.floor(Math.log10(least));
  const step = [1, 2, 5, 10].map((k) => k * ten).find((k) => k >= least)! * unit;
  const lines: string[] = [];
  for (const k of [0, 1] as const)
    for (let v = Math.ceil(e.min[k] / step) * step; v <= e.max[k] && lines.length < 400; v += step) lines.push(pathOf(sheet, k === 0 ? [[v, e.min[1]], [v, e.max[1]]] : [[e.min[0], v], [e.max[0], v]]));
  return <path className="rw-sketch__grid" d={lines.join("")} />;
}

function Axes({ sheet, over, target, picked }: { sheet: Sheet; over: string | null; target: readonly (string | undefined)[] | null; picked: ReadonlySet<string> }) {
  const e = edges(sheet);
  if (e === null) return null;
  const on = (id: string) => ({ "data-over": over === id || target?.includes(id) === true ? "true" : undefined, "data-picked": picked.has(id) ? "true" : undefined });
  const o = sheet.to([0, 0]);
  return (
    <>
      <path className="rw-sketch__axis" {...on("x_axis")} d={pathOf(sheet, [[e.min[0], 0], [e.max[0], 0]])} />
      <path className="rw-sketch__axis" {...on("y_axis")} d={pathOf(sheet, [[0, e.min[1]], [0, e.max[1]]])} />
      {o !== null && <circle className="rw-sketch__origin" data-testid="sketch.origin" {...on("origin")} cx={o.x} cy={o.y} r={4.5} />}
    </>
  );
}

const Cross = ({ at }: { at: { x: number; y: number } }) => <path className="rw-sketch__cross" d={`M${at.x - 9} ${at.y}h6M${at.x + 3} ${at.y}h6M${at.x} ${at.y - 9}v6M${at.x} ${at.y + 3}v6`} />;

function SnapMark({ sheet, snap }: { sheet: Sheet; snap: Snap }) {
  const s = snap.on === null ? null : sheet.to(snap.at);
  return s === null ? null : <rect className="rw-sketch__snap" x={s.x - 6} y={s.y - 6} width={12} height={12} rx={2} transform={snap.on!.type === "midpoint" ? `rotate(45 ${s.x} ${s.y})` : undefined} />;
}

function DimensionShape({ id, sheet, lines, driven, conflict, picked }: { id?: string; sheet: Sheet; lines: DimensionLines | null; driven: boolean; conflict: boolean; picked: boolean }) {
  if (lines === null) return null;
  const d = dimensionPaths(sheet, lines);
  return (
    <g className="rw-sketch__dimension" data-id={id} data-driven={driven ? "true" : undefined} data-conflict={conflict ? "true" : undefined} data-picked={picked ? "true" : undefined}>
      <path className="rw-sketch__witness" d={d.witness} />
      <path d={d.line} />
      <path className="rw-sketch__arrow" d={d.arrows} />
    </g>
  );
}

/** Under what was drawn, or over it where there is no room. */
function placeOfSizes(sheet: Sheet, all: Geometry, made: readonly string[]): { x: number; y: number } | null {
  const box = extent(new Map(made.flatMap((id) => (all.has(id) ? [[id, all.get(id)!] as const] : []))));
  const [a, b] = box === null ? [null, null] : [sheet.to(box.min), sheet.to(box.max)];
  if (a === null || b === null) return null;
  const [top, bottom] = [Math.min(a.y, b.y), Math.max(a.y, b.y)];
  return { x: Math.max(150, Math.min(sheet.w - 150, (a.x + b.x) / 2)), y: Math.max(60, bottom + 34 < sheet.h - 110 ? bottom + 34 : top - 34) };
}

function PendingLabel({ sheet, lines, text }: { sheet: Sheet; lines: DimensionLines | null; text: string }) {
  const at = labelAt(sheet, lines);
  return at === null ? null : (
    <span className="rw-sketch__size" data-testid="sketch.pending" data-pending="true" style={{ left: at.x, top: at.y }}>
      {text}
    </span>
  );
}

/** The session has solved the sketch as it is now. */
const isAnswered = (s: SketchMode): boolean => !s.asking && !s.working && s.solved !== null && s.solved.status !== "conflict" && s.solved.status !== "failed";

function DimensionLabel({ deck, sheet, dimension: x, all, offset, lines, sketch, units, conflict, picked }: { deck: Deck; sheet: Sheet; dimension: Dimension; all: Geometry; offset: P2; lines: DimensionLines | null; sketch: SketchMode; units: Units; conflict: boolean; picked: boolean }) {
  const { ui } = deck;
  const pull = useRef<{ x: number; y: number; from: P2; moved: boolean } | null>(null);
  const at = labelAt(sheet, lines) ?? besideIt(sheet, x, all);
  const size = sizeOf(x, all, sketch.solved?.driven, isAnswered(sketch));
  if (at === null || (size === null && x.driven !== true)) return null;
  const by = x.value?.trimStart().startsWith("=") === true ? x.value.replace(/^\s*=\s*/, "") : null;
  const open = (): void => ui.set({ field: { id: x.id, dimension: x, offset, text: x.value ?? (size === null ? "" : measured(size, kindOf(x), units)), why: null, twice: false }, picks: [], sizes: null });
  const what = x.name ?? `${x.type.charAt(0).toUpperCase()}${x.type.slice(1)} · ${x.of.map((id) => thingWords(sketch.fields!, id)).join(" to ")}`;
  const style: CSSProperties = { left: at.x, top: at.y };
  return (
    <button
      type="button"
      data-sketch-ui
      className="rw-sketch__size"
      data-testid="sketch.dimension"
      data-id={x.id}
      data-driven={x.driven === true ? "true" : undefined}
      data-conflict={conflict ? "true" : undefined}
      aria-pressed={picked}
      aria-label={`${what}, ${size === null ? "not measurable" : sizeWords(size, kindOf(x), units)}${x.driven === true ? ", driven" : by === null ? "" : `, set by ${by}`}`}
      title={`${what}${by === null ? "" : ` = ${by}`}${x.driven === true ? size === null ? " · has nothing to measure: a line it is on has no length" : " · shows only what it measures" : ". Double-click to change it."}`}
      style={style}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.currentTarget.setPointerCapture?.(e.pointerId);
        pull.current = { x: e.clientX, y: e.clientY, from: offset, moved: false };
      }}
      onPointerMove={(e) => {
        const from = pull.current;
        if (from === null) return;
        const [dx, dy] = [e.clientX - from.x, e.clientY - from.y];
        if (Math.hypot(dx, dy) >= CLICK_PX) from.moved = true;
        const [a, b] = [sheet.from(0, 0), sheet.from(dx, dy)];
        if (from.moved && a !== null && b !== null) ui.set({ labels: { ...ui.get().labels, [x.id]: add(from.from, sub(b, a)) } });
      }}
      onPointerUp={() => void setTimeout(() => (pull.current = null))}
      onClick={() => {
        if (pull.current?.moved !== true) ui.set({ picks: picked ? [] : [x.id], field: null });
      }}
      onDoubleClick={open}
      onKeyDown={(e) => {
        if (e.key.startsWith("Arrow")) {
          e.preventDefault();
          e.stopPropagation();
          const [a, b] = [sheet.from(0, 0), sheet.from(...arrow(e.key, e.altKey ? 1 : KEY_PX))];
          if (a !== null && b !== null) ui.set({ labels: { ...ui.get().labels, [x.id]: add(offset, sub(b, a)) } });
          return;
        }
        if (e.key !== "Enter" && e.key !== "F2") return;
        e.preventDefault();
        e.stopPropagation();
        open();
      }}
    >
      {labelText(x, size, units)}
      {by !== null && <i className="rw-sketch__by" aria-hidden>ƒ</i>}
    </button>
  );
}
