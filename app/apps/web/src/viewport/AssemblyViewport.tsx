/**
 * Page 01 viewport (M1.50): the assembly GLB in the render engine with leader
 * labels, the axis gizmo, click picking, and the presentation state from the
 * store. Store-agnostic: the page passes `state` and gets `onPick`.
 *
 * The region element carries the applied state as data attributes and
 * publishes a read-only probe on `window.__rwViewport` (pick, part screen
 * points, part offsets) so the e2e can drive real clicks on parts. The probe
 * reads state; it never seeds it (seeding is the I12 broker hooks).
 */
import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import * as THREE from "three/webgpu";
import type { EvaluatedModel } from "@rw/contracts";
import { type DetailReportRow } from "../detail/registry.ts";
import { ViewportEngine, type EngineState, type ExplodeAnimState, type FitMargin, type PoolScreen, type RenderBackend } from "./engine.ts";
import { poolCss } from "./stage.ts";
import type { OutputProbe } from "./outputProbe.ts";
import { AXIS_COLORS, gizmoAxes, type GizmoAxis } from "./gizmo.ts";
import { loadAssembly, PART_PATIENCE_MS, type UndrawnPart } from "./assembly-model.ts";
import { cutAttrs } from "./cuts.ts";
import { type GlbDeps, type GlbSource } from "./glb-source.ts";
import { bridged, layoutCallouts, type CalloutAnchor } from "./callouts.ts";
import { layoutLabels, layoutUntangled, type LabelAnchor, type LabelLayoutOptions, type PlacedLabel, type Rect } from "./labels.ts";
import { textWidth } from "./textWidth.ts";
import { WholeRocket, wholeRocketHeight } from "./WholeRocket.tsx";
import { clearActiveViewport, setActiveViewport, type ViewportController } from "./registry.ts";
import { UndrawnParts, undrawnAttrs } from "./UndrawnParts.tsx";
import { SECTION_AT_MAX, type AssemblyModel } from "./scene.ts";
import { ASSEMBLY_SPACING } from "./explode.ts";
import { StillPanel } from "./StillPanel.tsx";
import { SECTION_BAR_HEIGHT, SECTION_BAR_WIDTH, SECTION_NOTE_WIDTH, SectionBar, shownWhole } from "./SectionBar.tsx";
import { BrightnessBar, LOOK_SWITCH, LookSwitch } from "./LookControls.tsx";
import { NIGHT_BACKDROP, NIGHT_BRIGHTNESS, type Look } from "./look.ts";
import { isLit } from "./night.ts";
import { mateUnder, type MateFrame, type MateTarget } from "./mates.ts";
import { mateFrame, MateMark, mateOnScreen, StationMark, stationsOnScreen, type MateOnScreen, type MatePick, type Station, type StationOnScreen } from "./PlacementMarks.tsx";
import type { StencilCapStats } from "../render/section.ts";
import type { ViewPose } from "./views.ts";

export interface AssemblyViewportProps {
  state: EngineState;
  evaluated: EvaluatedModel | null;
  glbDeps: GlbDeps;
  /** A click on a part (or a label); `null` for empty space. */
  onPick?: (id: string | null) => void;
  /** Width of overlays on the right edge (the inspector strip). */
  insetRight?: number;
  /**
   * Bottom edge (px from the viewport top) of the right-edge overlay, read
   * when the camera frames; the model may pass under it. Default: full height.
   */
  measureInsetHeight?: () => number | undefined;
  /** Calls back each time that overlay has another height, until what it returns is called. Only while a part is placed: that panel grows with what is said in it, over the very part it is about. */
  watchInset?: ((changed: () => void) => () => void) | undefined;
  /** Whether anything stands there now (default yes). The camera frames for `insetRight` either way: opening the panel does not move the rocket. */
  insetOpen?: boolean;
  /** The `@` affordance on the selected part: send it to the chat composer. */
  onMention?: (id: string, label: string) => void;
  /**
   * Extra reload key for the GLB (the Compare view meshes a merged Old+New
   * model whose New hash alone does not change when Old does).
   */
  modelKey?: string;
  /** Label only these parts (Compare: the marked ones); default all. */
  labelOnly?: ReadonlySet<string> | null;
  /** Accessible name of the canvas. */
  ariaLabel?: string;
  /**
   * Builds the scene instead of meshing `evaluated` (page 05's procedural
   * module); rebuilt when `modelKey` changes.
   */
  buildModel?: () => AssemblyModel | Promise<AssemblyModel>;
  /** Label text per part (default: the component names). */
  labelNames?: ReadonlyMap<string, string>;
  /** The page's camera presets (default: the assembly presets). */
  pose?: (view: string, width: number, height: number) => ViewPose;
  /** The model on screen (after each rebuild). */
  onModel?: (model: AssemblyModel | null) => void;
  /** Contact-shadow floor (world y) from the visible bounds; default under the body. */
  floor?: (all: THREE.Box3, model: AssemblyModel) => number;
  /** Contact-shadow strength (default the studio's). */
  shadowOpacity?: number;
  /** Body radius (m) the contact shadow's softness scales with (default the assembly's body radius). */
  shadowRadius?: (model: AssemblyModel) => number;
  /** Moves the section plane; with it the plane's controls show while the section is on. */
  onSectionAt?: ((at: number) => void) | undefined;
  /** Changes the look, or how bright the rocket's lights are drawn; with it a rocket with lights has the controls for both. */
  onLook?: ((v: { look?: Look; brightness?: number }) => void) | undefined;
  /** How far the plane is from the centre line, in the page's units (default mm). */
  formatLength?: ((metres: number) => string) | undefined;
  /** The page's fit margins (default the assembly's, with label room on the right). */
  fitMargin?: FitMargin;
  /** Draw the studio light pool under the model (default: the meshed assembly only). */
  lightPool?: boolean;
  /** Where a custom part is being placed: its mark, and while `armed` the next click names what it goes on. */
  mate?: MatePick | null | undefined;
  /** Points along the rocket marked under it (centre of gravity, centre of pressure). */
  stations?: readonly Station[] | undefined;
  /** The part being placed. With it the view has the whole rocket in small at its corner, where `state.focus` shows only some of it. */
  placing?: string | null;
  /** The person asks for all of the rocket, or for the part again. Without it the view decides. */
  onWhole?: ((whole: boolean) => void) | undefined;
}

export interface ViewportProbeApi {
  /** Component id under a client point. */
  pickAt(clientX: number, clientY: number): string | null;
  /** A client point whose pick returns `id`, or null when the part is not pickable. */
  pointFor(id: string): { x: number; y: number } | null;
  /** What a click here would place a part on, while the Placement panel waits for one. */
  mateAt(clientX: number, clientY: number): MateTarget | null;
  /** World offset of a part's node (explode), or null. */
  partOffset(id: string): [number, number, number] | null;
  /** Assembled bounds of a part in the body frame (m, x aft), or null when it is not drawn. */
  bodyBox(id: string): { min: [number, number, number]; max: [number, number, number] } | null;
  /** Unit vector from the orbit target to the camera. */
  cameraDir(): [number, number, number];
  visibleParts(): string[];
  /** Material opacity of a part (x-ray ghosting under Show internals). */
  opacity(id: string): number | null;
  /** Material colour of a part (`#rrggbb`), or null. */
  color(id: string): string | null;
  /** Compare marks in force (id → removed/changed/added); empty when not comparing. */
  marks(): Record<string, string>;
  /** Parts drawn with the teal selection outline. */
  outlined(): string[];
  shadowsOn(): boolean;
  /** The look on screen, and how many lights the rocket has in it. */
  look(): { look: Look; lamps: number };
  /** Whether the section clipping group is active. */
  sectionOn(): boolean;
  backend(): RenderBackend;
  /** Visual-only detail builders applied per part (M3.0). */
  detail(): DetailReportRow[];
  /** Shadow and outline statistics on the final output (M3.1); null without a GPU pipeline. */
  probeOutput(): Promise<OutputProbe | null>;
  /** The broker's `viewport_render` capture (PNG base64 of the tone-mapped canvas over the vignette). */
  capture(width?: number, height?: number): { png_base64: string; width: number; height: number };
  /** `capture` in a frame of its own, so what changed since the last frame is in the picture. */
  captureFresh(width?: number, height?: number): Promise<{ png_base64: string; width: number; height: number }>;
  /** The exploded-view tween (M3.2): shown factor, target, running, pinned, normalised time. */
  explodeAnim(): ExplodeAnimState;
  /**
   * Capture clock (M3.2): pins the explode tween at normalised time `t`
   * (deterministic clip frames), or releases it (`null`). It moves no app
   * state: the tween's end is the store's explode either way.
   */
  seekExplode(t: number | null): void;
  /** The room between the drawn rocket and the nearest edge of the view (px); less than 0 where some of it is out of the view. */
  room(): number;
  /** Screen centres of the visible parts (canvas px), for motion checks on captured clips. */
  screenCentres(): Record<string, [number, number]>;
  /** Unit screen direction (px, y down) of the body axis. */
  axisOnScreen(): [number, number];
  /** Each visible sequenced part's (with its followers') screen extent along the axis, in explode order (px). */
  axisIntervals(): { id: string; lo: number; hi: number }[];
  /** The dotted shared-axis segments drawn in the explode gaps (canvas px). */
  axisGaps(): [number, number, number, number][];
  /** GTAO on the final output (M3.1): pixels the AO term darkens; null without the pipeline. */
  probeAO(): Promise<{ darkened: number; meanDelta: number; maxDelta: number } | null>;
  /** Live section caps (M3.3): stencil writers and the cap quad. */
  sectionCaps(): StencilCapStats | null;
  /** Pixels the section cap draws on the final output (M3.3). */
  capPixels(): Promise<number | null>;
  /**
   * Still section cut (M3.3, manifold-3d) of each visible part's base
   * (engineering) meshes at the current explode: method and closed volumes
   * before/after the cut (m^3). Visual tier: a cut check, never mass (I13).
   */
  sectionStill(): Promise<Record<string, { method: string[]; bodyVolume: number; volume: number; capArea: number }>>;
}

declare global {
  interface Window {
    __rwViewport?: ViewportProbeApi;
  }
}

/** Explode factor from which internal parts are far enough out to label. */
const INTERNAL_LABEL_EXPLODE = 0.15;
const GIZMO_SIZE = 64;
/** Gap between the gizmo and the inspector strip. */
const GIZMO_GAP = 32;
const CLICK_SLOP_PX = 5;

/** The light pool's gradient (`stage.ts`). */
const POOL_BACKGROUND = poolCss();

/** Width reserved at the selected label's far end for the `@` button. */
const MENTION_SLOT = 26;
/** Average advance of the label font: the text fills its slot and stops short of the `@` chip. */
const LABEL_CHAR_WIDTH = 7.6;

interface Overlay {
  labels: PlacedLabel[];
  gizmo: GizmoAxis[];
  /** Dotted shared-axis segments in the explode gaps (x1, y1, x2, y2). */
  axis: [number, number, number, number][];
  anim: ExplodeAnimState | null;
  /** The studio light pool under the model (backdrop layer), or null. */
  pool: PoolScreen | null;
  mate: MateOnScreen | null;
  stations: StationOnScreen[];
  /** What of the rocket's length is in the view. */
  span: [number, number] | null;
}

/** The label of the frame a part is being placed on; no component can have this id. */
const MATE_LABEL = ":mate";


const NO_STATIONS: readonly Station[] = [];

interface Insets {
  right: number;
  height: number | undefined;
  /** The switch between Studio and Night is shown. */
  look: boolean;
  /** Nothing stands at the right edge: the switch has the corner, and the gizmo is under it. */
  corner: boolean;
  /** The whole rocket in small, in the corner; `under`: the gizmo is below it, not beside it. */
  whole: { w: number; h: number; under: boolean } | null;
}

/** Of the view's corner, from its edges (px). */
const WHOLE_AT = 10;
const WHOLE_WIDTH = 330;
/** Narrower than this its rocket is a few pixels high and its marks run together: it takes the gizmo's place too. */
const WHOLE_READABLE = 260;

/** How far from the right edge the bars at the view's foot stay: a panel that ends above them leaves them the whole width. */
const barRight = (h: number, { right, height }: Pick<Insets, "right" | "height">): number => (height !== undefined && height <= h - SECTION_BAR_HEIGHT ? 0 : right);

/** What the whole rocket in small takes: up to the gizmo, or in a small window up to the panel, with the gizmo under it. */
export function wholeSize(w: number, insetRight: number, model: AssemblyModel | null): Insets["whole"] {
  const room = w - insetRight - WHOLE_AT;
  const beside = Math.min(WHOLE_WIDTH, room - GIZMO_GAP - GIZMO_SIZE - 8);
  const under = beside < WHOLE_READABLE;
  const width = under ? Math.min(WHOLE_WIDTH, room - WHOLE_AT) : beside;
  const h = model === null || width < 140 ? null : wholeRocketHeight(model, width);
  return h === null ? null : { w: width, h, under };
}

/** From where to where a part lies along the rocket as drawn (m); the world's x is the rocket's. */
function alongOf(model: AssemblyModel, id: string): readonly [number, number] | null {
  const box = model.partBounds(id);
  return box === null || box.isEmpty() ? null : [box.min.x, box.max.x];
}

/** Where the plane is, in words: on the rocket's centre line, or how far in front of it or behind it. */
export function sectionText(at: number, depth: number, format: (m: number) => string = (m) => `${(m * 1000).toFixed(1)} mm`): string {
  if (Math.abs(at) < 0.005) return "On the centre line";
  return `${format(Math.abs(at) * depth)} ${at > 0 ? "in front" : "behind"}`;
}

/** Where the switch of looks ends, from the view's right edge: beside the gizmo, or in the free corner with the gizmo under it. */
const CORNER = 16;
const GIZMO_UNDER = LOOK_SWITCH.h + 20;
const lookRight = (insetRight: number, corner: boolean): number => (corner ? CORNER : insetRight + GIZMO_GAP + GIZMO_SIZE + 14);

/** How much lower the gizmo and the button under it are for the whole rocket in small. */
const belowWhole = (whole: Insets["whole"]): number => (whole?.under === true ? WHOLE_AT + whole.h + 4 : 0);

/** Screen keep-outs (viewport px): the inspector strip and the gizmo beside it. */
function occludersFor(w: number, h: number, inset: Insets, sectionBar = false): Rect[] {
  // The gizmo and the Render still button under it (M3.4).
  const out: Rect[] = inset.corner
    ? [{ x: w - CORNER - GIZMO_SIZE - 8, y: 0, w: CORNER + GIZMO_SIZE + 8, h: GIZMO_UNDER + GIZMO_SIZE + 8 }]
    : [{ x: w - inset.right - GIZMO_GAP - GIZMO_SIZE - 8, y: 0, w: GIZMO_GAP + GIZMO_SIZE + 8, h: belowWhole(inset.whole) + GIZMO_SIZE + 56 }];
  if (inset.look) out.push({ x: w - lookRight(inset.right, inset.corner) - LOOK_SWITCH.w, y: 0, w: LOOK_SWITCH.w, h: LOOK_SWITCH.h + 12 });
  if (inset.whole !== null) out.push({ x: 0, y: 0, w: WHOLE_AT + inset.whole.w, h: WHOLE_AT + inset.whole.h });
  if (sectionBar) {
    const right = barRight(h, inset);
    const bar = Math.min(w - right - 24, SECTION_BAR_WIDTH + (inset.whole === null ? 0 : SECTION_NOTE_WIDTH));
    out.push({ x: (w - right - bar) / 2, y: h - SECTION_BAR_HEIGHT, w: bar, h: SECTION_BAR_HEIGHT });
  }
  if (inset.right > 0) out.push({ x: w - inset.right - 8, y: 0, w: inset.right + 8, h: Math.min(h, inset.height ?? h) });
  return out;
}

/** While a part is placed the rocket lies low, under the panel, and must stay clear of the section's controls below it. */
const barInTheWay = ({ mate, state }: { mate: MatePick | null | undefined; state: EngineState }): boolean => mate != null && state.section;

export function AssemblyViewport({
  state,
  evaluated,
  glbDeps,
  onPick,
  onMention,
  insetRight = 0,
  insetOpen = true,
  measureInsetHeight,
  watchInset,
  modelKey = "",
  labelOnly = null,
  ariaLabel = "Assembly view",
  buildModel,
  labelNames,
  pose,
  onModel,
  floor,
  shadowOpacity,
  fitMargin,
  lightPool,
  shadowRadius,
  onSectionAt,
  onLook,
  formatLength,
  mate = null,
  stations = NO_STATIONS,
  placing = null,
  onWhole,
}: AssemblyViewportProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const engineRef = useRef<ViewportEngine | null>(null);
  const [backend, setBackend] = useState<RenderBackend>("pending");
  const [model, setModel] = useState<AssemblyModel | null>(null);
  const [source, setSource] = useState<GlbSource | null>(null);
  /** `modelKey` of the GLB on screen (Compare: Old>New hashes). */
  const [loadedKey, setLoadedKey] = useState("");
  const [loadError, setLoadError] = useState<string | null>(null);
  const [overlay, setOverlay] = useState<Overlay>({ labels: [], gizmo: [], axis: [], anim: null, pool: null, mate: null, stations: [], span: null });
  const [over, setOver] = useState<{ target: MateTarget; x: number; y: number } | null>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [stillOpen, setStillOpen] = useState(false);
  const [undrawn, setUndrawn] = useState<UndrawnPart[]>([]);
  const [reload, setReload] = useState(0);
  const pool = lightPool ?? buildModel === undefined;
  const lit = useMemo(() => isLit(model), [model]);
  const night = lit && state.look === "night";
  // The Placement panel takes the room, and is about where a part is.
  const looks = lit && onLook !== undefined && mate == null;
  const live = useRef({ state, evaluated, onPick, onMention, insetRight, insetOpen, measureInsetHeight, labelOnly, buildModel, onModel, pool, mate, stations, looks, placing, night });
  /** The part under the pointer at Night, which is the only one but the selected to have its name. */
  const hovered = useRef<string | null>(null);
  live.current = { state, evaluated, onPick, onMention, insetRight, insetOpen, measureInsetHeight, labelOnly, buildModel, onModel, pool, mate, stations, looks, placing, night };
  const insets = (): Insets => {
    const { insetRight: strip, insetOpen: open, measureInsetHeight: measure, looks: look, placing: part } = live.current;
    const right = open ? strip : 0;
    const e = engineRef.current;
    return { right, height: measure?.(), look, corner: !open, whole: part === null || e === null ? null : wholeSize(e.viewSize().w, right, e.model) };
  };

  const componentNames = useMemo(() => new Map((evaluated?.components ?? []).map((c) => [c.id, c.name])), [evaluated]);
  const names = labelNames ?? componentNames;
  const namesRef = useRef(names);
  namesRef.current = names;

  // Engine lifetime: one per mounted canvas.
  useEffect(() => {
    const canvas = canvasRef.current;
    const wrap = wrapRef.current;
    if (!canvas || !wrap) return;
    const engine = new ViewportEngine(canvas);
    engineRef.current = engine;
    if (pose) engine.poseFor = pose;
    if (floor) engine.floorFor = floor;
    if (shadowOpacity !== undefined) engine.setShadowOpacity(shadowOpacity);
    if (fitMargin) engine.fitMargin = fitMargin;
    if (shadowRadius) engine.shadowRadiusFor = shadowRadius;
    let alive = true;
    const relayout = () => {
      if (!alive) return;
      setOverlay(computeOverlay(engine, live.current.state, namesRef.current, insets(), live.current.labelOnly, live.current.pool, live.current.buildModel === undefined, mateFrame(live.current.mate, live.current.evaluated), live.current.stations, live.current.placing, live.current.night && live.current.mate == null ? new Set([...live.current.state.selected, ...(hovered.current === null ? [] : [hovered.current])]) : null));
    };
    const fit = (w: number, h: number) => {
      engine.setOccluders(occludersFor(w, h, insets(), barInTheWay(live.current)));
      engine.resize(w, h, live.current.insetRight);
      setSize({ w, h });
    };
    const off = engine.onFrame(relayout);
    const ro = new ResizeObserver(() => {
      const r = wrap.getBoundingClientRect();
      fit(r.width, r.height);
    });
    ro.observe(wrap);
    const r0 = wrap.getBoundingClientRect();
    fit(r0.width, r0.height);
    void engine.init().then((b) => alive && setBackend(b));
    window.__rwViewport = probeApi(engine, canvas, (x, y) => mateUnder(engine, x, y, live.current.evaluated?.components ?? [], live.current.mate?.skip ?? new Set(), live.current.mate?.faceOf));
    // The broker host (agent viewport_render / set_camera) drives this engine.
    const ctrl: ViewportController = {
      ready: () => engine.model !== null && engine.backend !== "pending",
      backend: () => engine.backend,
      adapter: () => engine.adapterLabel(),
      capture: (w, h) => engine.captureFresh(w, h),
      setCamera: (position, target) => engine.setCamera(position, target),
      seekExplode: (t) => engine.seekExplode(t),
    };
    setActiveViewport(ctrl);
    return () => {
      alive = false;
      clearActiveViewport(ctrl);
      off();
      ro.disconnect();
      engine.dispose();
      engineRef.current = null;
      if (window.__rwViewport) delete window.__rwViewport;
    };
  }, []);

  // GLB: rw-wasm when available, else the contract fixture; reloads per model hash.
  const modelHash = evaluated?.model_hash ?? null;
  useEffect(() => {
    let alive = true;
    const key = modelKey;
    void (async () => {
      try {
        const build = live.current.buildModel;
        if (build) {
          const m = await build();
          if (!alive) {
            m.dispose();
            return;
          }
          setModel(m);
          setSource(null);
          setUndrawn([]);
          setLoadedKey(key);
          setLoadError(null);
          return;
        }
        // Every page here is live: wait for the first evaluation rather than show the fixture rocket (R0.3a).
        if (live.current.evaluated === null) return;
        const { model: m, source: from, undrawn: rest, late } = await loadAssembly(live.current.evaluated, glbDeps, { spacing: ASSEMBLY_SPACING, patience: PART_PATIENCE_MS });
        if (!alive) {
          m.dispose();
          return;
        }
        void late?.then(() => alive && setReload((n) => n + 1));
        setUndrawn(rest);
        setModel(m);
        setSource(from);
        setLoadedKey(key);
        setLoadError(null);
      } catch (e) {
        if (alive) setLoadError(e instanceof Error ? e.message : String(e));
      }
    })();
    return () => {
      alive = false;
    };
  }, [modelHash, glbDeps, modelKey, reload]);

  useEffect(() => {
    engineRef.current?.setModel(model);
    live.current.onModel?.(model);
  }, [model]);

  // The fit keeps clear of the inspector as it is when the camera frames (explode, view, resize); it does not chase its height.
  useEffect(() => {
    const e = engineRef.current;
    if (!e) return;
    const { w, h } = e.viewSize();
    e.setOccluders(occludersFor(w, h, insets(), barInTheWay(live.current)));
    e.setState(state);
  }, [state, model, looks, placing, insetOpen]);

  useEffect(() => {
    const e = engineRef.current;
    const wrap = wrapRef.current;
    if (!e || !wrap) return;
    const r = wrap.getBoundingClientRect();
    e.setOccluders(occludersFor(r.width, r.height, insets(), barInTheWay(live.current)));
    e.resize(r.width, r.height, insetRight);
  }, [insetRight]);

  useEffect(() => {
    if (placing === null) return;
    return watchInset?.(() => {
      const e = engineRef.current;
      if (!e) return;
      const { w, h } = e.viewSize();
      e.makeWay(occludersFor(w, h, insets(), barInTheWay(live.current)));
    });
  }, [placing, watchInset]);

  // The marks are drawn with a frame of the scene, and a change of theirs moves nothing in it.
  const markKey = `${mate?.on?.component ?? ""}.${mate?.on?.frame ?? ""}${mate?.faceAt == null ? "" : ":face"}|${stations.map((s) => `${s.id}:${s.x}:${s.was ?? ""}`).join()}`;
  useEffect(() => engineRef.current?.invalidate(), [markKey]);
  const armed = mate?.armed === true;
  useEffect(() => setOver(null), [armed]);
  // What is known of the faces came in while the pointer rested: what it says is what a click takes.
  const faceOf = mate?.faceOf;
  useEffect(() => {
    const { mate: m, evaluated: e } = live.current;
    const engine = engineRef.current;
    if (engine === null || m == null || e === null) return;
    setOver((was) => {
      if (was === null) return null;
      const target = mateUnder(engine, was.x, was.y, e.components, m.skip, m.faceOf);
      return target === null ? null : { ...was, target };
    });
  }, [faceOf]);
  // Which face of a part it is that a click would take.
  const overFace = armed && over?.target.face !== undefined ? over.target : null;
  useEffect(() => {
    const engine = engineRef.current;
    const m = engine?.model;
    const corners = overFace === null ? null : (live.current.mate?.corners?.(overFace) ?? null);
    if (engine == null || m == null || corners === null) return;
    m.markFace(overFace!.component, corners);
    engine.invalidate();
    return () => {
      m.markFace(overFace!.component, null);
      engine.invalidate();
    };
    // By what it is and not by the object: it is made anew with each move of the pointer.
  }, [overFace?.component, overFace?.frame]);

  const under = (ev: ReactPointerEvent<HTMLCanvasElement>): { target: MateTarget; x: number; y: number } | null => {
    const { mate: m, evaluated: e } = live.current;
    const engine = engineRef.current;
    if (engine === null || m == null || e === null) return null;
    const r = ev.currentTarget.getBoundingClientRect();
    const [x, y] = [ev.clientX - r.left, ev.clientY - r.top];
    const target = mateUnder(engine, x, y, e.components, m.skip, m.faceOf);
    return target === null ? null : { target, x, y };
  };

  const hover = (id: string | null) => {
    if (hovered.current === id) return;
    hovered.current = id;
    engineRef.current?.invalidate();
  };
  const hoverAt = (clientX: number, clientY: number) => {
    const r = canvasRef.current?.getBoundingClientRect();
    if (r) hover(engineRef.current?.pickAt(clientX - r.left, clientY - r.top) ?? null);
  };
  // The pointer is over the switch when the look goes on, and what it was over before is nothing to name.
  useEffect(() => hover(null), [night]);

  const down = useRef<{ x: number; y: number } | null>(null);
  const onPointerDown = (ev: ReactPointerEvent<HTMLCanvasElement>) => {
    down.current = { x: ev.clientX, y: ev.clientY };
  };
  const onPointerUp = (ev: ReactPointerEvent<HTMLCanvasElement>) => {
    const d = down.current;
    down.current = null;
    if (!d || Math.hypot(ev.clientX - d.x, ev.clientY - d.y) > CLICK_SLOP_PX) return;
    const engine = engineRef.current;
    const canvas = canvasRef.current;
    if (!engine || !canvas) return;
    if (live.current.mate?.armed === true) {
      // The click is for the panel that asked: the selection stays as it is.
      const found = under(ev);
      if (found !== null) live.current.mate.onPick(found.target);
      return;
    }
    const r = canvas.getBoundingClientRect();
    live.current.onPick?.(engine.pickAt(ev.clientX - r.left, ev.clientY - r.top));
  };

  const selected = new Set(state.selected);
  const marks = state.marks ?? null;
  const edge = insetOpen ? insetRight : 0;
  const footRight = barRight(size.h, { right: edge, height: measureInsetHeight?.() });
  const corner = placing === null ? null : wholeSize(size.w, edge, model);
  return (
    <div
      ref={wrapRef}
      className="rw-viewport rw-asm-viewport"
      data-rw-region="viewport"
      data-testid="viewport"
      data-view={state.view}
      data-explode={state.explode.toFixed(2)}
      data-explode-shown={(overlay.anim?.shown ?? state.explode).toFixed(3)}
      data-explode-anim={overlay.anim?.running ? (overlay.anim.paused ? "paused" : "running") : "idle"}
      data-section={String(state.section)}
      data-section-at={state.section ? (state.sectionAt ?? 0).toFixed(3) : undefined}
      data-internals={String(state.showInternals)}
      data-shadows={String(state.shadows)}
      data-look={night ? "night" : "studio"}
      style={night ? { ["--rw-bg-viewport-top" as string]: NIGHT_BACKDROP[0], ["--rw-bg-viewport-bottom" as string]: NIGHT_BACKDROP[1] } : undefined}
      data-selected={state.selected.join(",")}
      data-hidden={[...state.hidden].sort().join(",")}
      data-glb-source={source ?? ""}
      {...cutAttrs(model?.cutReport ?? null)}
      {...undrawnAttrs(undrawn)}
      data-model-hash={model?.modelHash ?? ""}
      data-model-key={loadedKey}
      data-render={backend}
      data-ready={model !== null && backend !== "pending" ? "true" : "false"}
      {...(marks ? { "data-marks": Object.entries(marks).map(([k, v]) => `${k}:${v}`).sort().join(",") } : {})}
      {...(loadError ? { "data-error": loadError } : {})}
    >
      {overlay.pool !== null && (
        <div
          className="rw-asm-pool"
          data-testid="vp.light-pool"
          aria-hidden
          style={{
            left: overlay.pool.x - overlay.pool.rx,
            top: overlay.pool.y - overlay.pool.ry,
            width: 2 * overlay.pool.rx,
            height: 2 * overlay.pool.ry,
            transform: `rotate(${overlay.pool.angleDeg.toFixed(2)}deg)`,
            background: POOL_BACKGROUND,
          }}
        />
      )}
      <canvas
        ref={canvasRef}
        className="rw-asm-viewport__canvas"
        data-testid="viewport-canvas"
        role="img"
        aria-label={ariaLabel}
        onPointerDown={onPointerDown}
        onPointerUp={onPointerUp}
        data-armed={armed ? "true" : undefined}
        onPointerMove={armed ? (ev) => ev.buttons === 0 && setOver(under(ev)) : night ? (ev) => ev.buttons === 0 && hoverAt(ev.clientX, ev.clientY) : undefined}
        onPointerLeave={
          armed
            ? () => setOver(null)
            : // Onto the name of the part is not away from it.
              (ev) => (ev.relatedTarget instanceof Element && ev.relatedTarget.closest(".rw-asm-label, .rw-asm-mention") !== null ? undefined : hover(null))
        }
      />
      <svg className="rw-asm-leaders" width={size.w} height={size.h} aria-hidden>
        {overlay.axis.map(([x1, y1, x2, y2], i) => (
          <line key={`axis-${i}`} className="rw-asm-axis" data-testid="vp.axis-gap" x1={x1} y1={y1} x2={x2} y2={y2} />
        ))}
        {overlay.labels.map((l) => (
          <polyline
            key={l.id}
            className="rw-asm-leader"
            data-part={l.id === MATE_LABEL ? "mate" : l.id}
            data-selected={selected.has(l.id) || l.id === MATE_LABEL ? "true" : undefined}
            points={`${l.start[0]},${l.start[1]} ${l.elbow[0]},${l.elbow[1]} ${l.end[0]},${l.end[1]}`}
          />
        ))}
        {overlay.labels.map((l) => (
          <circle key={`${l.id}-dot`} className="rw-asm-leader__dot" cx={l.start[0]} cy={l.start[1]} r={1.6} />
        ))}
        {overlay.mate !== null && <MateMark mate={overlay.mate} />}
        {overlay.stations.map((s) => (
          <StationMark key={s.id} station={s} />
        ))}
      </svg>
      {overlay.stations.map((s) => (
        <span key={s.id} className="rw-asm-station" data-testid="vp.station" data-station={s.id} data-moved={s.was !== null ? "true" : undefined} style={{ left: s.x, top: s.y + 13 }}>
          {s.label}
        </span>
      ))}
      {armed && over !== null && (
        <span className="rw-asm-mate-tip" data-testid="vp.mate-tip" role="status" style={over.x > size.w - edge - 220 ? { right: size.w - over.x + 12, top: over.y + 14 } : { left: over.x + 12, top: over.y + 14 }}>
          {live.current.mate?.words(over.target)}
        </span>
      )}
      {overlay.labels.map((l) => {
        // The leader enters the box at its near end; the `@` slot is at the far end.
        const near = l.end[0] <= l.box.x + 1;
        const textX = near ? l.box.x : l.box.x + l.accessory;
        if (l.id === MATE_LABEL)
          return (
            <span key={l.id} className="rw-asm-label rw-asm-label--mate" data-testid="vp.mate-label" style={{ left: textX, top: l.box.y, width: l.box.w, height: l.box.h, textAlign: near ? "left" : "right" }}>
              {l.text}
            </span>
          );
        return (
          <button
            key={l.id}
            type="button"
            className="rw-asm-label"
            data-testid="vp.leader-label"
            data-part={l.id}
            data-side={l.side > 0 ? "a" : "b"}
            data-selected={selected.has(l.id) ? "true" : "false"}
            data-collided={l.collided ? "true" : undefined}
            data-mark={marks?.[l.id]}
            style={{ left: textX, top: l.box.y, width: l.box.w - l.accessory, height: l.box.h, textAlign: near ? "left" : "right" }}
            onClick={() => live.current.onPick?.(l.id)}
            onPointerLeave={night ? (ev) => hoverAt(ev.clientX, ev.clientY) : undefined}
          >
            {l.text}
          </button>
        );
      })}
      {overlay.labels
        .filter((l) => l.accessory > 0 && selected.has(l.id))
        .map((l) => {
          const near = l.end[0] <= l.box.x + 1;
          const x = near ? l.box.x + l.box.w - l.accessory : l.box.x + 4;
          return (
            <button
              key={`${l.id}-mention`}
              type="button"
              className="rw-asm-mention"
              data-testid="vp.mention"
              data-part={l.id}
              title={`Ask about ${l.text} in chat`}
              aria-label={`Mention ${l.text} in chat`}
              style={{ left: x, top: l.box.y - 1, width: l.accessory - 4, height: l.box.h + 2 }}
              onClick={() => live.current.onMention?.(l.id, l.text)}
            >
              @
            </button>
          );
        })}
      {placing !== null && model !== null && corner !== null && (
        <WholeRocket model={model} width={corner.w} part={placing} stations={stations} span={overlay.span} whole={(state.focus ?? []).length === 0} onWhole={onWhole} />
      )}
      <UndrawnParts parts={undrawn} />
      <AxisGizmo axes={overlay.gizmo} right={insetOpen ? insetRight + GIZMO_GAP : CORNER} top={insetOpen ? (corner?.under === true ? 12 + belowWhole(corner) : undefined) : GIZMO_UNDER} view={state.view} />
      {state.section && onSectionAt !== undefined && model !== null && (
        <SectionBar
          value={state.sectionAt ?? 0}
          min={-SECTION_AT_MAX}
          max={SECTION_AT_MAX}
          step={0.01}
          insetRight={footRight}
          text={sectionText(state.sectionAt ?? 0, model.sectionDepth(), formatLength)}
          onChange={onSectionAt}
          onCentre={() => onSectionAt(0)}
          note={placing === null ? undefined : shownWhole(placing, state.uncut ?? [], state.hidden, names, { span: overlay.span, extent: (id) => alongOf(model, id) })}
        />
      )}
      {looks && <LookSwitch look={night ? "night" : "studio"} right={lookRight(edge, !insetOpen)} onLook={(look) => onLook({ look })} />}
      {looks && night && <BrightnessBar value={state.brightness ?? NIGHT_BRIGHTNESS} insetRight={footRight} raised={state.section && onSectionAt !== undefined} onChange={(brightness) => onLook({ brightness })} />}
      {/* A still is traced in the studio's light. */}
      {backend === "webgpu" && model !== null && !night && (
        <button
          type="button"
          className="rw-asm-still"
          data-testid="vp.render-still"
          title="Render still (path traced)"
          aria-label="Render still"
          aria-expanded={stillOpen}
          style={{ right: edge + GIZMO_GAP + (GIZMO_SIZE - 28) / 2, top: belowWhole(corner) + GIZMO_SIZE + 22 }}
          onClick={() => setStillOpen((o) => !o)}
        >
          <svg width={16} height={16} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" aria-hidden>
            <path d="M3 6.5h3l1.5-2h5l1.5 2h3v9.5H3z" />
            <circle cx="10" cy="11" r="3" />
          </svg>
        </button>
      )}
      {stillOpen && !night && engineRef.current !== null && (
        <StillPanel
          width={Math.round(size.w)}
          height={Math.round(size.h)}
          section={state.section}
          fileName={`rocketwright-still${model?.modelHash ? `-${model.modelHash.slice(0, 8)}` : ""}.png`}
          render={(req) => engineRef.current!.renderStill(req)}
          onClose={() => setStillOpen(false)}
        />
      )}
    </div>
  );
}

function AxisGizmo({ axes, right, top, view }: { axes: GizmoAxis[]; right: number; top: number | undefined; view: string }) {
  const c = GIZMO_SIZE / 2;
  return (
    <svg
      className="rw-asm-gizmo"
      data-testid="vp.axis-gizmo"
      data-view={view}
      width={GIZMO_SIZE}
      height={GIZMO_SIZE}
      style={{ right, ...(top === undefined ? {} : { top }) }}
      role="img"
      aria-label="Axes: X red, Y green, Z blue"
    >
      <rect x={c - 9} y={c - 9} width={18} height={18} rx={3} className="rw-asm-gizmo__cube" />
      {axes.map((a) => (
        <g key={a.axis} data-axis={a.axis} data-x={a.x.toFixed(1)} data-y={a.y.toFixed(1)}>
          <line x1={c} y1={c} x2={a.x} y2={a.y} stroke={a.color} strokeWidth={1.6} />
          <text x={a.x + (a.x >= c ? 5 : -5)} y={a.y + (a.y >= c ? 9 : -3)} fill={AXIS_COLORS[a.axis]} textAnchor={a.x >= c ? "start" : "end"}>
            {a.axis}
          </text>
        </g>
      ))}
    </svg>
  );
}

/** `pool`: draw the studio light pool; `assembly`: the meshed assembly (labels spread evenly), else a page's own scene; `named`: at Night, the only parts with their names; `placing`: the part being placed. */
function computeOverlay(engine: ViewportEngine, state: EngineState, names: ReadonlyMap<string, string>, inset: Insets, only: ReadonlySet<string> | null, pool: boolean, assembly: boolean, mate: MateFrame | null, stations: readonly Station[], placing: string | null, named: ReadonlySet<string> | null = null): Overlay {
  const parts = engine.model ? engine.screenParts() : [];
  // Internal parts are labelled once they are visible: pulled out, x-rayed, or cut open.
  const showInternal = state.explode >= INTERNAL_LABEL_EXPLODE || state.showInternals || state.section;
  const selected = new Set(state.selected);
  const anchors = parts
    .filter((p) => (only !== null ? only.has(p.id) : named !== null ? named.has(p.id) : showInternal || !engine.model?.parts.get(p.id)?.internal))
    .map((p) => ({ id: p.id, text: names.get(p.id) ?? p.id, x: p.x, y: p.y, r: p.r, order: p.order, ...(selected.has(p.id) ? { accessory: MENTION_SLOT, width: textWidth(names.get(p.id) ?? p.id) } : { accessory: 0 }) }));
  const mark = mate === null || engine.model === null ? null : mateOnScreen(engine, mate);
  const axis = engine.axisOnScreen();
  // Labels alternate sides of the axis, starting up-right (concept 01).
  let normal: [number, number] = axis[0] === 0 && axis[1] === 0 ? [0.6, -0.8] : [axis[1], -axis[0]];
  if (normal[0] < 0 || (normal[0] === 0 && normal[1] > 0)) normal = [-normal[0], -normal[1]];
  const { w, h } = engine.viewSize();
  // The meshed assembly spreads its labels evenly along the diagonal on one side (concept 01).
  // Close up they are where the whole rocket is: at its corner.
  const under = engine.model === null || (state.focus ?? []).length > 0 ? [] : stationsOnScreen(engine, stations, h - (state.section ? SECTION_BAR_HEIGHT : 0) - 34);
  const avoid = [...occludersFor(w, h, inset, state.section), ...under.map((s) => ({ x: s.x - 20, y: s.y - 14, w: 40, h: 46 }))];
  const opts: LabelLayoutOptions = { width: w, height: h, charWidth: LABEL_CHAR_WIDTH, normal, avoid, obstacles: engine.partFootprints(16), spread: assembly ? "even" : "alternate" };
  const labels = placing !== null ? callouts(engine, anchors, mark, placing, selected, avoid) : assembly ? seated(engine, anchors, opts, new Set(state.selected.filter((id) => showInternal || engine.model?.parts.get(id)?.internal !== true)), state.showInternals) : layoutLabels(anchors, opts);
  return { labels, gizmo: gizmoAxes(engine.basis(), GIZMO_SIZE), axis: engine.axisGaps(), anim: engine.explodeAnimState(), pool: pool ? engine.poolOnScreen() : null, mate: mark, stations: under, span: placing !== null ? engine.span() : null };
}

/** How far inside its part a leader ends (px), to ask what is there: on the outline itself there may be nothing. */
const INSIDE = 3;

/**
 * The names of the assembly, each leader ending on its own part as it is seen:
 * one that would end on another part starts from a place where its part shows,
 * and a part that shows nowhere, being behind the others, has no name unless it
 * is the one selected. The names nothing is wrong with are where `layoutLabels` puts them.
 */
function seated(engine: ViewportEngine, anchors: readonly LabelAnchor[], opts: LabelLayoutOptions, selected: ReadonlySet<string>, ghosts: boolean): PlacedLabel[] {
  // The person's own parts are the ones to find among the rings and tubes.
  const rank = (id: string) => (selected.has(id) ? -2 : engine.model?.parts.get(id)?.kind === "part" ? -1 : anchors.findIndex((a) => a.id === id));
  const labels = layoutLabels(anchors, opts);
  const at = new Map(anchors.map((a) => [a.id, a]));
  const wrong = labels.filter(({ id, start }) => {
    // What is in a see-through part is named through it.
    if (ghosts) return false;
    const a = at.get(id)!;
    const d = Math.hypot(a.x - start[0], a.y - start[1]);
    const k = Math.min(1, INSIDE / Math.max(d, 1e-6));
    const found = engine.seenAt(start[0] + (a.x - start[0]) * k, start[1] + (a.y - start[1]) * k);
    return found.length > 0 && !found.includes(id);
  });
  if (wrong.length === 0) return layoutUntangled(labels, anchors, opts, rank);
  const moved = new Map(wrong.map(({ id }) => [id, seatOf(engine, at.get(id)!) ?? (selected.has(id) ? at.get(id)! : null)]));
  const fixed = labels.filter((l) => !moved.has(l.id));
  // `even` would slide them back along the rocket, to where they were wrong.
  const seats = anchors.flatMap((a) => (moved.has(a.id) ? (moved.get(a.id) ?? []) : a));
  const near = { ...opts, maxEvenSlide: 0 };
  return layoutUntangled(layoutLabels(seats, { ...near, fixed }), seats, near, rank);
}

/** The anchor at the place nearest to its own where the part is seen; null where it is not. */
function seatOf(engine: ViewportEngine, a: LabelAnchor): LabelAnchor | null {
  const far = (p: { x: number; y: number }) => Math.hypot(p.x - a.x, p.y - a.y);
  const at = engine.surfaceSpots(a.id).sort((p, q) => far(p) - far(q)).find((p) => engine.seenAt(p.x, p.y).includes(a.id));
  return at === undefined ? null : { ...a, x: at.x, y: at.y, r: 0 };
}

/** Along a part and across it, where its name's line may end: the middle first. */
const ALONG = [0.5, 0.3, 0.7, 0.15, 0.85, 0.04, 0.96] as const;
const ACROSS = [0.5, 0.35, 0.65, 0.2, 0.8, 0.12, 0.88, 0.05, 0.95] as const;
/** Places looked for on each part: every one is a pick, and this runs with each frame of a turn. */
const PLACES = 5;

/** The names of a placement: the part and what it is on first, each line ending where a click would find that part. The one being placed is named also where others hide it. */
function callouts(engine: ViewportEngine, parts: readonly { id: string; text: string; x: number; y: number; accessory: number; order: number }[], mark: MateOnScreen | null, placing: string, selected: ReadonlySet<string>, avoid: readonly Rect[]): PlacedLabel[] {
  const { w, h } = engine.viewSize();
  const slices = bridged(engine.partFootprints(48));
  const free = (x: number, y: number) => x > 6 && y > 6 && x < w - 6 && y < h - 6 && !avoid.some((r) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);
  const seen = (id: string): [number, number][] => {
    const own = slices.filter((s) => s.id === id && s.x + s.w > 0 && s.x < w);
    const out: [number, number][] = [];
    const thin: [number, number][] = [];
    if (own.length === 0) return out;
    const from = Math.max(0, Math.min(...own.map((s) => s.x)));
    const to = Math.min(w, Math.max(...own.map((s) => s.x + s.w)));
    const on = (x: number, y: number) => engine.pickAt(x, y) === id;
    for (const [i, at] of ALONG.entries()) {
      const x = from + (to - from) * at;
      const s = own.find((o) => x >= o.x && x <= o.x + o.w) ?? own.reduce((a, b) => (Math.abs(a.x + a.w / 2 - x) < Math.abs(b.x + b.w / 2 - x) ? a : b));
      // Over and under in turn: of a tube, both its walls. Well on the part before what is a pixel or two of it, where the line seems to end on the next one.
      const ys = ACROSS.map((f) => s.y + s.h * (i % 2 === 0 ? f : 1 - f)).filter((py) => free(x, py) && on(x, py));
      const y = ys.find((py) => on(x, py - 4) && on(x, py + 4));
      if (y !== undefined) out.push([x, y]);
      else if (ys[0] !== undefined) thin.push([x, ys[0]]);
      if (out.length === PLACES) break;
    }
    return out.length > 0 ? out : thin.slice(0, PLACES);
  };
  const chosen = [...parts].sort((a, b) => Number(selected.has(b.id)) - Number(selected.has(a.id)) || a.order - b.order);
  const anchors: CalloutAnchor[] = chosen.map((p) => {
    const keep = p.id === placing;
    const points = seen(p.id);
    return { id: p.id, text: p.text, width: textWidth(p.text), accessory: p.accessory, keep, points: keep && points.length === 0 && free(p.x, p.y) ? [[p.x, p.y]] : points };
  });
  if (mark !== null && free(mark.x, mark.y)) anchors.unshift({ id: MATE_LABEL, text: "Mate", width: textWidth("Mate"), points: [[mark.x, mark.y]], aside: true });
  return layoutCallouts(anchors, { width: w, height: h, avoid, obstacles: slices });
}

function probeApi(engine: ViewportEngine, canvas: HTMLCanvasElement, mateAt: (x: number, y: number) => MateTarget | null): ViewportProbeApi {
  const local = (x: number, y: number) => {
    const r = canvas.getBoundingClientRect();
    return { x: x - r.left, y: y - r.top, r };
  };
  return {
    pickAt(clientX, clientY) {
      const p = local(clientX, clientY);
      return engine.pickAt(p.x, p.y);
    },
    mateAt(clientX, clientY) {
      const p = local(clientX, clientY);
      return mateAt(p.x, p.y);
    },
    pointFor(id) {
      const m = engine.model;
      if (!m || !m.isVisible(id)) return null;
      const box = m.partBounds(id);
      if (!box || box.isEmpty()) return null;
      const r = canvas.getBoundingClientRect();
      const pts: THREE.Vector3[] = [box.getCenter(new THREE.Vector3())];
      const n = 6;
      for (let i = 0; i <= n; i++) for (let j = 0; j <= n; j++) for (const k of [0.5, 0.25, 0.75]) {
        pts.push(new THREE.Vector3(
          THREE.MathUtils.lerp(box.min.x, box.max.x, (i + 0.5) / (n + 1)),
          THREE.MathUtils.lerp(box.min.y, box.max.y, (j + 0.5) / (n + 1)),
          THREE.MathUtils.lerp(box.min.z, box.max.z, k),
        ));
      }
      for (const p of pts) {
        const s = engine.project(p);
        if (s.z > 1 || s.x < 2 || s.y < 2 || s.x > r.width - 2 || s.y > r.height - 2) continue;
        if (engine.pickAt(s.x, s.y) === id) return { x: r.left + s.x, y: r.top + s.y };
      }
      return null;
    },
    partOffset(id) {
      const p = engine.model?.parts.get(id);
      return p ? [p.node.position.x, p.node.position.y, p.node.position.z] : null;
    },
    bodyBox(id) {
      const b = engine.model?.partBounds(id);
      const at = engine.model?.parts.get(id)?.node.position;
      if (b == null || at === undefined || b.isEmpty()) return null;
      // World (x, y, z) is body (x, z, -y).
      return { min: [b.min.x - at.x, -b.max.z - at.y, b.min.y - at.z], max: [b.max.x - at.x, -b.min.z - at.y, b.max.y - at.z] };
    },
    cameraDir() {
      const b = engine.basis();
      return [b.back[0], b.back[1], b.back[2]];
    },
    visibleParts() {
      const m = engine.model;
      return m ? [...m.parts.keys()].filter((id) => m.isVisible(id)) : [];
    },
    opacity(id) {
      return engine.model?.parts.get(id)?.materials[0]?.opacity ?? null;
    },
    color(id) {
      const m = engine.model?.parts.get(id)?.materials[0];
      return m ? `#${m.color.getHexString()}` : null;
    },
    marks() {
      return { ...engine.model?.marks };
    },
    outlined: () => engine.outlinedParts(),
    shadowsOn: () => engine.shadowsOn(),
    look: () => ({ look: engine.look(), lamps: engine.lamps() }),
    sectionOn: () => engine.model?.root.enabled ?? false,
    backend: () => engine.backend,
    detail: () => [...(engine.model?.detailReport ?? [])],
    probeOutput: () => engine.probeOutput(),
    capture: (w, h) => engine.capturePng(w, h),
    captureFresh: (w, h) => engine.captureFresh(w, h),
    explodeAnim: () => engine.explodeAnimState(),
    seekExplode: (t) => engine.seekExplode(t),
    axisOnScreen: () => engine.axisOnScreen(),
    axisIntervals: () => engine.axisIntervals(),
    axisGaps: () => engine.axisGaps(),
    probeAO: () => engine.probeAO(),
    sectionCaps: () => engine.sectionCaps(),
    capPixels: () => engine.probeCapPixels(),
    async sectionStill() {
      const m = engine.model;
      if (!m) return {};
      const { loadManifold, cutMeshForStill } = await import("../render/section.ts");
      const mf = await loadManifold();
      m.root.updateMatrixWorld(true);
      const out: Record<string, { method: string[]; bodyVolume: number; volume: number; capArea: number }> = {};
      for (const p of m.parts.values()) {
        if (!m.isVisible(p.id)) continue;
        const row = { method: [] as string[], bodyVolume: 0, volume: 0, capArea: 0 };
        for (const mesh of p.meshes) {
          if (mesh.userData["rwProvenance"] === "visual") continue;
          const r = cutMeshForStill(mf, mesh.geometry as THREE.BufferGeometry, mesh.matrixWorld, m.sectionPlane);
          row.method.push(r.method);
          row.bodyVolume += r.bodyVolume ?? 0;
          row.volume += r.volume ?? 0;
          row.capArea += r.capArea;
          r.geometry?.dispose();
        }
        out[p.id] = row;
      }
      return out;
    },
    room() {
      const { w, h } = engine.viewSize();
      return Math.min(...engine.partFootprints().flatMap((r) => [r.x, r.y, w - r.x - r.w, h - r.y - r.h]));
    },
    screenCentres() {
      const out: Record<string, [number, number]> = {};
      for (const p of engine.screenParts()) out[p.id] = [p.x, p.y];
      return out;
    },
  };
}
