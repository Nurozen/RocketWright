/**
 * Pointing at the open part: what is under the pointer lights up and is named
 * in words, a click picks it, a box picks many, and a right click offers what
 * can be done with it. The keyboard does the same from the focused view.
 *
 * Nothing here is about pixels of the picture: `topoPick` works on the mesh,
 * and this keeps the hover, the picks and the overlay in step with it.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { FeatureDialog } from "../../state/types.ts";
import { topoKey, type Topo, type TopoKind } from "../../viewport/topo.ts";
import { anchorOf, farFrom, type Hit, pickAt, pickBox, project, topoOf, type PickCamera, type PickOptions, type TopoBody, type TopoIndex } from "../../viewport/topoPick.ts";
import { Menu } from "../../ui/Menu.tsx";
import { overlayOpen } from "../assembly/partOps.ts";
import type { PreviewView } from "../fabricate/previewView.ts";
import { refKey, refsOf, shownFields } from "./featureForm.ts";
import type { PartDoc, PartEntry } from "./model.ts";
import { inUnits } from "./partUnits.ts";
import { sectionPlane, type PartScene } from "./partScene.ts";
import { usePartsUi, useHover, type Hover, type PartsUi } from "./partsUi.ts";
import { pickMenu, type MenuActions } from "./pickMenu.tsx";
import { grown, hullOf, leadTo, tipAt } from "./tipAt.ts";
import type { Words } from "./topoWords.ts";
import { edgesTurnedAway } from "./turnedAway.ts";

/** The person's change is ringed while it is no wider or higher on the canvas than this (CSS pixels). */
const RINGED_PX = 90;
/** A press that moves less than this is a click (CSS pixels). */
const CLICK_PX = 4;
/** The kinds that work along edges. */
const EDGED = ["fillet", "chamfer", "variable_fillet"];
/** The pointer has not moved, for a second look at what lies under it. */
const SAME_PX = 3;

/** The shape on the canvas, ready to be pointed at. */
export interface PickModel {
  part: string;
  scene: PartScene;
  index: TopoIndex;
  bodies: readonly TopoBody[];
  words: Words;
  /** What is drawn, when that is not what is picked on: the result of the change on show. */
  drawn: { index: TopoIndex; bodies: readonly TopoBody[]; words: Words } | null;
  /** It is the part as it is saved, so the session can measure it. */
  whole: boolean;
}

/** The things of a mesh that a dialog's references name. */
function referred(dialog: FeatureDialog, index: TopoIndex): Topo[] {
  const wanted = new Set(shownFields(dialog.form, dialog.values).flatMap((f) => (f.type === "refs" ? refsOf(dialog.values[f.key]).map(refKey) : [])));
  return wanted.size === 0 ? [] : KINDS.flatMap((k) => topoOf(index, k)).filter((t) => t.name !== "" && wanted.has(`${t.kind} ${t.name}`));
}

const KINDS = ["face", "edge", "vertex", "body"] as const;

interface Drag {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

export interface PartPickingProps {
  store: AppStore;
  ui: PartsUi;
  entry: PartEntry;
  doc: PartDoc | null;
  model: PickModel | null;
  view: RefObject<PreviewView | null>;
  host: RefObject<HTMLDivElement | null>;
  /** A new object with each frame drawn, so the overlay follows the camera. */
  frame: unknown;
  /** What the agent has made or changed since a person last changed the part. */
  agent: readonly string[];
  /** The features of the person's change that the agent went on from, and its name. */
  yours: { name: string; size: string | null; ids: readonly string[] } | null;
  actions: MenuActions;
}

/** The room the view's name takes in its corner, from the view's own corner. */
function chipOf(host: HTMLElement | null): { right: number; bottom: number } {
  const chip = host?.closest(".rw-part-view")?.querySelector<HTMLElement>(".rw-part-view__name") ?? null;
  return chip === null ? { right: 0, bottom: 0 } : { right: chip.offsetLeft + chip.offsetWidth, bottom: chip.offsetTop + chip.offsetHeight };
}

/** Where a mark's words hang from: up and to the right of it, to the left near the edge, and past the view's name rather than over it. */
export function tagAt(mark: { x: number; y: number }, width: number, chip: { right: number; bottom: number }, words = 230): { x: number; y: number } {
  const HEIGHT = 28;
  const y = Math.max(HEIGHT + 4, mark.y - 38);
  const x = y - HEIGHT < chip.bottom + 6 ? Math.max(mark.x + 30, chip.right + 20) : mark.x + 30;
  return { x: x + words > width && mark.x - 30 > words ? mark.x - 30 : x, y };
}

export function PartPicking({ store, ui, entry, doc, model, view, host, frame, agent, yours, actions }: PartPickingProps) {
  const hover = useHover(ui);
  const { section, filter, box } = usePartsUi(ui);
  const chosen = useAppState(store, (s) => s.parts.picks);
  const dialog = useAppState(store, (s) => s.parts.dialog);
  const selected = useAppState(store, (s) => s.parts.feature);
  /** A new sketch wants a face to lie on. */
  const placing = useAppState(store, (s) => s.parts.sketch !== null);
  const feature = dialog === null ? selected : dialog.made;
  // A dialog's references are its picks.
  const picks = useMemo(() => (dialog === null || model === null ? chosen : referred(dialog, model.index)), [dialog, model, chosen]);
  /** What the dialog's field takes; null when anything can be picked. */
  const takes = useMemo((): readonly TopoKind[] | null => {
    if (dialog === null) return placing ? ["face"] : null;
    if (dialog.stale) return [];
    const field = dialog.form.fields.find((f) => f.key === dialog.active);
    return field?.type === "refs" ? KINDS.filter((k) => field.takes.includes(k)) : [];
  }, [dialog?.form, dialog?.active, dialog?.stale, placing]);
  const units = useAppState(store, (s) => s.ui.units);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; hover: Hover | null } | null>(null);
  const [spoken, setSpoken] = useState("");
  const live = useRef({ model, section, filter, box, takes });
  live.current = { model, section, filter, box, takes };

  const camera = useCallback((): PickCamera | null => view.current?.pickCamera() ?? null, [view]);
  const options = useCallback((): PickOptions => {
    const { model: m, section: s, filter: f, takes: t } = live.current;
    const cut = s.on && m !== null ? sectionPlane(m.scene.box, s) : null;
    if (t === null) return { filter: f, section: cut };
    // The person's own filter still narrows what the field takes, unless that would leave nothing.
    const one = t.length === 1 ? t[0]! : f !== "any" && t.includes(f) ? f : "any";
    return { filter: one, kinds: t, section: cut };
  }, []);
  const look = useCallback(
    (x: number, y: number): Hover | null => {
      const c = camera();
      const m = live.current.model;
      if (c === null || m === null) return null;
      const stack = pickAt(m.index, c, x, y, options());
      return stack.length === 0 ? null : { stack, at: 0, x, y };
    },
    [camera, options],
  );
  const say = useCallback((h: Hover | null) => {
    const m = live.current.model;
    const hit = h?.stack[h.at];
    if (m !== null && hit !== undefined) setSpoken(m.words.full(hit.topo));
  }, []);

  // The pointer. The host hears it before the camera's own controls do, so a box is never also a turn.
  useEffect(() => {
    const el = host.current;
    if (el === null) return;
    let press: { x: number; y: number; button: number; box: boolean; moved: boolean } | null = null;
    const at = (e: PointerEvent): [number, number] => {
      const r = el.getBoundingClientRect();
      return [e.clientX - r.left, e.clientY - r.top];
    };
    const down = (e: PointerEvent): void => {
      // The handle over the view has its own drag, and what is drawn over it its own click.
      if (press !== null || (e.target instanceof Element && e.target.closest("button, [data-own-pick]") !== null)) return;
      const [x, y] = at(e);
      press = { x, y, button: e.button, box: e.button === 0 && (e.shiftKey || live.current.box), moved: false };
      if (!press.box) return;
      e.stopPropagation();
      el.setPointerCapture?.(e.pointerId);
      // The press would otherwise start a text selection, and take the focus with it.
      e.preventDefault();
      el.querySelector<HTMLElement>("canvas")?.focus({ preventScroll: true });
    };
    const move = (e: PointerEvent): void => {
      const [x, y] = at(e);
      if (press === null) {
        const h = ui.hover.get();
        // Stepping to what lies behind holds until the pointer really moves.
        if (h !== null && h.at > 0 && Math.hypot(h.x - x, h.y - y) < SAME_PX) return;
        ui.hover.set(look(x, y));
        return;
      }
      if (Math.hypot(x - press.x, y - press.y) >= CLICK_PX) press.moved = true;
      if (!press.moved) return;
      ui.hover.set(null);
      if (press.box) setDrag({ x0: press.x, y0: press.y, x1: x, y1: y });
    };
    const up = (e: PointerEvent): void => {
      const p = press;
      press = null;
      if (p === null) return;
      const [x, y] = at(e);
      setDrag(null);
      const parts = store.getState().parts;
      if (p.box && p.moved) {
        const c = camera();
        const m = live.current.model;
        if (c === null || m === null) return;
        const found = pickBox(m.index, c, { x0: p.x, y0: p.y, x1: x, y1: y }, x >= p.x ? "inside" : "touch", options());
        const held = new Set(parts.picks.map(topoKey));
        const more = found.filter((t) => !held.has(topoKey(t)));
        if (more.length > 0) parts.setPicks([...parts.picks, ...more]);
        return;
      }
      if (p.moved) return;
      const h = ui.hover.get();
      const now = h !== null && Math.hypot(h.x - x, h.y - y) < SAME_PX ? h : look(x, y);
      if (p.button === 2) {
        const r = el.getBoundingClientRect();
        setMenu({ x: r.left + x, y: r.top + y, hover: now });
      } else if (p.button === 0) {
        if (now === null) parts.clearSelection();
        else parts.pick(now.stack[now.at]!.topo);
      }
    };
    const cancel = (): void => {
      press = null;
      setDrag(null);
    };
    const leave = (): void => {
      if (press === null) ui.hover.set(null);
    };
    const quiet = (e: Event): void => e.preventDefault();
    el.addEventListener("pointerdown", down, true);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", cancel);
    el.addEventListener("pointerleave", leave);
    el.addEventListener("contextmenu", quiet);
    return () => {
      el.removeEventListener("pointerdown", down, true);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", cancel);
      el.removeEventListener("pointerleave", leave);
      el.removeEventListener("contextmenu", quiet);
      ui.hover.set(null);
    };
  }, [host, ui, store, look, camera, options]);

  // What the pointer was over is another thing once the shape, the filter or the cut changes.
  useEffect(() => ui.hover.set(null), [ui, model?.index, filter, section, takes]);

  /** Everything the filter leaves, for the arrow keys: faces, then edges, then corners. */
  const all = useMemo((): readonly Topo[] => {
    if (model === null) return [];
    const kinds = takes ?? (filter === "any" ? (["face", "edge", "vertex"] as const) : [filter]);
    return kinds.flatMap((k) => topoOf(model.index, k));
  }, [model, filter, takes]);

  // Keys of the focused view.
  useEffect(() => {
    const canvas = host.current?.querySelector("canvas");
    if (canvas == null) return;
    const onKey = (e: KeyboardEvent): void => {
      // Shift and the arrows turn the view (PartView).
      if (e.metaKey || e.ctrlKey || e.altKey || (e.shiftKey && e.key.startsWith("Arrow"))) return;
      const h = ui.hover.get();
      const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
      if (step !== 0 && all.length > 0) {
        e.preventDefault();
        const c = camera();
        const now = h === null ? -1 : all.findIndex((t) => topoKey(t) === topoKey(h.stack[h.at]!.topo));
        const next = all[now === -1 ? (step > 0 ? 0 : all.length - 1) : (now + step + all.length) % all.length]!;
        const mesh = live.current.model?.bodies.find((b) => b.body === next.body)?.mesh;
        const anchor = mesh === undefined ? null : anchorOf(mesh, next);
        if (c === null || anchor === null) return;
        const p = project(c, anchor.point) ?? { x: c.w / 2, y: c.h / 2 };
        const to: Hover = { stack: [{ topo: next, point: anchor.point, depth: 0, visible: true }], at: 0, ...p, keyed: true };
        ui.hover.set(to);
        say(to);
      } else if (e.key === "Enter" && h !== null && (h.keyed === true || live.current.takes === null)) {
        e.preventDefault();
        store.getState().parts.pick(h.stack[h.at]!.topo);
      } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
        e.preventDefault();
        const r = canvas.getBoundingClientRect();
        setMenu({ x: r.left + (h?.x ?? r.width / 2), y: r.top + (h?.y ?? r.height / 2), hover: h });
      }
    };
    canvas.addEventListener("keydown", onKey);
    return () => canvas.removeEventListener("keydown", onKey);
  }, [host, ui, store, all, camera, say]);

  // Keys of the page: they work wherever the focus is, except in a field or under a menu.
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.defaultPrevented || !pageKey(e) || overlayOpen(document)) return;
      if (e.code === "KeyO" && !e.metaKey && !e.ctrlKey && !e.altKey) {
        const h = ui.hover.get();
        if (h === null || h.stack.length < 2) return;
        e.preventDefault();
        const next = { ...h, at: (h.at + (e.shiftKey ? h.stack.length - 1 : 1)) % h.stack.length };
        ui.hover.set(next);
        say(next);
      } else if (e.key === " " && !pressable(e.target)) {
        e.preventDefault();
        store.getState().parts.clearSelection();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ui, store, say]);

  const over = hover?.stack[hover.at] ?? null;
  /** The faces on show are what would build, not what was asked for. */
  const instead = dialog !== null && dialog.preview && dialog.result === null && dialog.would !== null;
  /** What is being tried runs along edges, and is as narrow as its size. */
  const narrow = dialog !== null && dialog.preview && (dialog.result ?? dialog.would) !== null && EDGED.includes(dialog.kind);
  const made = useMemo((): readonly Topo[] => {
    if (model === null || feature === null) return [];
    const { index, words } = model.drawn ?? model;
    return topoOf(index, "face").filter((t) => words.of(t).maker === feature);
  }, [model, feature]);

  // A feature that is chosen says more than whose it is.
  const lit = agent.length === 0 || dialog !== null || (feature !== null && !agent.includes(feature)) ? "" : agent.join();
  useEffect(() => {
    if (model === null) return;
    const mine = new Set(lit === "" ? [] : lit.split(","));
    model.scene.made.set("agent", mine.size === 0 ? [] : topoOf(model.index, "face").filter((t) => mine.has(model.words.of(t).maker ?? "")));
    view.current?.invalidate();
  }, [model, lit, view]);

  // The person's change, until something else is asked of the view.
  const quiet = dialog !== null || feature !== null || picks.length > 0;
  const mine = useMemo((): readonly Topo[] => {
    if (model === null || yours === null || quiet) return [];
    const ids = new Set(yours.ids);
    return (["face", "edge"] as const).flatMap((k) => topoOf(model.index, k)).filter((t) => ids.has(model.words.of(t).maker ?? ""));
  }, [model, yours, quiet]);
  // The colours on the part itself.
  useEffect(() => {
    if (model === null) return;
    model.scene.made.set("made", instead ? [] : made);
    // With their outline: they are narrow, and only they tell where it is.
    const { index, words } = model.drawn ?? model;
    model.scene.made.set("would", instead ? [...made, ...topoOf(index, "edge").filter((t) => words.of(t).maker === feature)] : []);
    view.current?.invalidate();
  }, [model, made, instead, feature, view]);
  // A round on the far side of a wall shows as a hairline, so its edges are drawn wider while it is tried.
  const eye = model === null || !narrow ? null : camera();
  const away = eye === null ? [] : edgesTurnedAway((model!.drawn ?? model!).bodies, made, eye);
  const awayKeys = away.map(topoKey).join("|");
  useEffect(() => {
    if (model === null) return;
    model.scene.made.set("away", away);
    view.current?.invalidate();
  }, [model, awayKeys, view]);
  useEffect(() => {
    if (model === null) return;
    // The edges it is made on are gone from the shape on show, and would lie over what took their place.
    model.scene.marks.set("pick", instead ? [] : picks);
    view.current?.invalidate();
  }, [model, picks, instead, view]);
  useEffect(() => {
    if (model === null) return;
    model.scene.marks.set("hover", over === null ? [] : [over.topo]);
    view.current?.invalidate();
  }, [model, over, view]);

  useEffect(() => {
    ui.setMadeBy(model === null ? [] : [...new Set(picks.flatMap((t) => model.words.of(t).maker ?? []))]);
  }, [ui, model, picks]);
  const overBy = model === null || over === null ? null : (model.words.of(over.topo).maker ?? null);
  useEffect(() => {
    ui.setOverBy(overBy);
    return () => ui.setOverBy(null);
  }, [ui, overBy]);

  // A rebuilt part keeps the picks it still has.
  useEffect(() => {
    if (model === null || model.part !== entry.id) return;
    const { picks: held, setPicks, dialog: open } = store.getState().parts;
    if (held.length === 0 || open !== null) return;
    const now = new Map(KINDS.flatMap((k) => topoOf(model.index, k)).map((t) => [topoKey(t), t]));
    const left = held.flatMap((t) => (t.name === "" ? [] : (now.get(topoKey(t)) ?? [])));
    setPicks(left);
  }, [model, entry.id, store]);

  void frame;
  const c = model === null || view.current === null ? null : camera();
  const dot = (t: Topo): { x: number; y: number } | null => {
    const v = t.kind === "vertex" ? model?.bodies.find((b) => b.body === t.body)?.mesh.vertices[t.index] : undefined;
    return v === undefined || c === null ? null : project(c, v.position);
  };
  const text = (t: Topo): string => inUnits(model!.words.of(t).text, units);
  /** Where the person's change is: the middle of its nearest edge, and of a small thing such as a hole the ring round it. */
  const mark = ((): { x: number; y: number; ring: readonly { x: number; y: number }[] | null; behind: boolean } | null => {
    if (c === null || model === null) return null;
    let best: { at: Hit["point"]; d: number; rim: ArrayLike<number> } | null = null;
    const seen: { x: number; y: number }[] = [];
    for (const t of mine) {
      const e = t.kind === "edge" ? model.bodies.find((b) => b.body === t.body)?.mesh.edges[t.index] : undefined;
      if (e === undefined) continue;
      for (let i = 0; i < e.points.length; i += 3) seen.push(...[project(c, [e.points[i]!, e.points[i + 1]!, e.points[i + 2]!]) ?? []].flat());
      const at = c.eye.clone().set(0, 0, 0);
      for (let i = 0; i < e.points.length; i += 3) at.add({ x: e.points[i]!, y: e.points[i + 1]!, z: e.points[i + 2]! } as typeof at);
      at.multiplyScalar(3 / e.points.length);
      const d = farFrom(c, at);
      if (d < (best?.d ?? Infinity)) best = { at, d, rim: e.points };
    }
    const at = best === null ? null : project(c, best.at);
    if (best === null || at === null) return null;
    const across = (k: "x" | "y"): number => Math.max(...seen.map((p) => p[k])) - Math.min(...seen.map((p) => p[k]));
    if (Math.max(across("x"), across("y")) > RINGED_PX) return { ...at, ring: null, behind: false };
    // A rim that the part stands before is drawn broken, as what is hidden is in a drawing.
    const places = [0, 1, 2, 3].map((k) => 3 * Math.floor((k * (best.rim.length / 3 - 1)) / 4));
    const behind = places.every((i) => {
      const p: [number, number, number] = [best.rim[i]!, best.rim[i + 1]!, best.rim[i + 2]!];
      const on = project(c, p);
      const first = on === null ? undefined : pickAt(model.index, c, on.x, on.y, {})[0];
      return first !== undefined && farFrom(c, first.point) < 0.99 * farFrom(c, c.eye.clone().fromArray(p));
    });
    return { ...at, ring: grown(hullOf(seen), 4), behind };
  })();
  // What is too large to ring has its edges drawn. Nothing of it is filled: a hole would look stopped up.
  const edged = mark !== null && mark.ring === null;
  useEffect(() => {
    if (model === null) return;
    model.scene.made.set("yours", edged ? mine.filter((t) => t.kind === "edge") : []);
    view.current?.invalidate();
  }, [model, mine, edged, view]);
  const width = host.current?.clientWidth ?? 0;
  const callout = useRef<HTMLSpanElement>(null);
  const [words, setWords] = useState(230);
  useLayoutEffect(() => {
    const w = callout.current?.offsetWidth ?? 0;
    if (w > 0) setWords(w);
  });
  const tag = mark === null ? { x: 0, y: 0 } : tagAt(mark, width, chipOf(host.current), words);
  /** The line to its words starts at the ring, where that is nearest to them. */
  const lead = mark === null ? tag : (mark.ring?.reduce((a, b) => (Math.hypot(b.x - tag.x, b.y - tag.y) < Math.hypot(a.x - tag.x, a.y - tag.y) ? b : a)) ?? { x: mark.x + Math.sign(tag.x - mark.x) * 5, y: mark.y - 6 });
  const height = host.current?.clientHeight ?? 0;
  /** The face under the pointer as it is seen, for its words to stand off it. */
  const outline = useMemo(() => {
    const mesh = over?.topo.kind === "face" ? model?.bodies.find((b) => b.body === over.topo.body)?.mesh : undefined;
    const f = mesh?.faces[over!.topo.index];
    if (c === null || mesh === undefined || f === undefined) return [];
    const corners = [...new Set(mesh.triangles.subarray(3 * f.firstTriangle, 3 * (f.firstTriangle + f.triangleCount)))];
    return hullOf(corners.flatMap((i) => project(c, [mesh.positions[3 * i]!, mesh.positions[3 * i + 1]!, mesh.positions[3 * i + 2]!]) ?? []));
  }, [model, over, frame, width, height]);
  const tip = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 34 });
  useLayoutEffect(() => {
    const { offsetWidth: w = 0, offsetHeight: h = 0 } = tip.current ?? {};
    if (w > 0 && (w !== size.w || h !== size.h)) setSize({ w, h });
  });
  const tipped = hover === null ? null : tipAt(hover, size, outline, { w: width, h: height });
  const tied = hover === null || tipped === null || menu !== null ? null : leadTo(hover, tipped, size, outline);

  return (
    <>
      <div className="rw-part-picking" data-testid="parts.picking" data-picked={picks.length} data-hover={over === null ? undefined : over.topo.kind} aria-hidden>
        <svg className="rw-part-picking__dots" width="100%" height="100%">
          {picks.map((t) => {
            const p = dot(t);
            return p === null ? null : <circle key={topoKey(t)} className="rw-part-picking__dot" data-testid="parts.picked-corner" cx={p.x} cy={p.y} r={5} />;
          })}
          {over !== null && over.topo.kind === "vertex" && dot(over.topo) !== null && <circle className="rw-part-picking__dot" data-hover="true" cx={dot(over.topo)!.x} cy={dot(over.topo)!.y} r={6} />}
          {tied !== null && (
            <g className="rw-part-picking__tie" data-testid="parts.tip.tie">
              {/* A dark one under a light one: it goes over the part and over the colour of the face. */}
              <line data-under="true" x1={tied.x} y1={tied.y} x2={hover!.x} y2={hover!.y} />
              <line x1={tied.x} y1={tied.y} x2={hover!.x} y2={hover!.y} />
              <circle cx={hover!.x} cy={hover!.y} r={3} />
            </g>
          )}
        </svg>
        {mark !== null && yours !== null && (
          <>
            <svg className="rw-part-picking__dots" width="100%" height="100%">
              {mark.ring !== null && <path className="rw-part-picking__ring" data-testid="parts.yours.ring" data-behind={mark.behind ? "true" : undefined} d={`M${mark.ring.map((p) => `${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join("L")}Z`} />}
              <line className="rw-part-picking__lead" x1={lead.x} y1={lead.y} x2={tag.x} y2={tag.y} />
            </svg>
            <span ref={callout} className="rw-part-picking__yours" data-testid="parts.yours" data-flip-x={tag.x < mark.x ? "true" : undefined} style={{ left: tag.x, top: tag.y }}>
              {yours.size === null ? `${yours.name} · changed by you` : `${yours.name}, ${yours.size} · by you`}
            </span>
          </>
        )}
        {drag !== null && (
          <div
            className="rw-part-picking__box"
            data-testid="parts.box"
            data-mode={drag.x1 >= drag.x0 ? "inside" : "touch"}
            style={{ left: Math.min(drag.x0, drag.x1), top: Math.min(drag.y0, drag.y1), width: Math.abs(drag.x1 - drag.x0), height: Math.abs(drag.y1 - drag.y0) }}
          />
        )}
        {over !== null && hover !== null && menu === null && (
          <div ref={tip} className="rw-part-picking__tip" data-testid="parts.tip" style={{ left: tipped!.x, top: tipped!.y }}>
            <span className="rw-part-picking__words">{text(over.topo)}</span>
            {takes !== null && over.topo.name === "" && (
              <span className="rw-part-picking__nameless" data-testid="parts.tip.nameless">
                Has no lasting name, so nothing can be made on it
              </span>
            )}
            {hover.at > 0 && (
              <span className="rw-part-picking__depth" data-testid="parts.tip.depth">
                {hover.at + 1} of {hover.stack.length} here
              </span>
            )}
            {picks.length > 0 && <span className="rw-part-picking__count">{picks.length}</span>}
          </div>
        )}
      </div>
      <p className="rw-visually-hidden" role="status" data-testid="parts.spoken">
        {spoken === "" ? "" : inUnits(spoken, units)}
      </p>
      {model !== null && (
        <Menu
          open={menu !== null}
          anchor={menu}
          onClose={() => setMenu(null)}
          label={menu?.hover == null ? entry.name : text(menu.hover.stack[menu.hover.at]!.topo)}
          testId="parts.pick-menu"
          items={
            menu === null
              ? []
              : pickMenu({ store, ui, entry, doc, model, hover: menu.hover, picks, text, actions })
          }
        />
      )}
    </>
  );
}

/** The key is the page's: not typed into a field, nor a browser's shortcut. */
export function pageKey(e: KeyboardEvent): boolean {
  const el = e.target as HTMLElement | null;
  if (el?.isContentEditable === true || /^(INPUT|TEXTAREA|SELECT)$/.test(el?.tagName ?? "")) return false;
  return !e.isComposing;
}

/** Space presses what has the focus. */
const pressable = (el: EventTarget | null): boolean => el instanceof Element && el.closest('button, a, [role="option"], [role^="menuitem"], [role="switch"], [role="radio"], [role="checkbox"], summary') !== null;
