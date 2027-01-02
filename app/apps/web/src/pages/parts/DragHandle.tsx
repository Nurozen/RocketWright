/** The handle that pulls a feature's size in the view, with the size on a tag beside it. */
import { useRef, useState, type KeyboardEvent, type PointerEvent, type RefObject } from "react";
import type { AppStore } from "../../state/store.ts";
import { useAppState } from "../../state/store.ts";
import { toSource } from "../../ui/fields/units.ts";
import { displayUnit } from "../../ui/fields/units.ts";
import { project, type PickCamera } from "../../viewport/topoPick.ts";
import type { PreviewView } from "../fabricate/previewView.ts";
import { roundPulled, type FeatureHandle } from "./featureHandle.ts";

/** Seen end on, a pull along the direction says nothing; then the pointer's way across the screen does (share of the full length). */
const END_ON = 0.3;

export function DragHandle({ store, view, handle: drawn, title, frame }: { store: AppStore; view: RefObject<PreviewView | null>; handle: FeatureHandle; title: string; frame: unknown }) {
  void frame;
  const units = useAppState(store, (s) => s.ui.units);
  const pull = useRef<{ x: number; y: number; from: number; per: { x: number; y: number }; px: number } | null>(null);
  const [pulling, setPulling] = useState(false);
  // Under the hand it goes where it is pulled; let go, it stands at the size that is drawn.
  const handle = pulling && drawn.typed !== null ? { ...drawn, ...drawn.typed } : drawn;
  const camera = view.current?.pickCamera() ?? null;
  if (camera === null) return null;
  const along = (value: number) => handle.origin.clone().addScaledVector(handle.dir, value * handle.rate);
  const at = project(camera, along(handle.value));
  if (at === null) return null;
  const set = (mm: number): void => store.getState().parts.setField(handle.field, String(toSource((mm / 1000) * displayUnit("length", units).per, "length", units)));
  const { text } = handle;

  const down = (e: PointerEvent<HTMLButtonElement>): void => {
    if (e.button !== 0 || handle.fixed) return;
    e.preventDefault();
    e.currentTarget.focus();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    const { per, px } = screenWay(camera, handle, along(handle.value));
    pull.current = { x: e.clientX, y: e.clientY, from: handle.value, per, px };
    setPulling(true);
  };
  const move = (e: PointerEvent): void => {
    const p = pull.current;
    if (p === null) return;
    const mm = ((e.clientX - p.x) * p.per.x + (e.clientY - p.y) * p.per.y) / (p.per.x ** 2 + p.per.y ** 2);
    const next = roundPulled(p.from + mm * handle.pull, p.px / handle.pull, handle.positive);
    if (next !== handle.value) set(next);
  };
  const up = (): void => {
    pull.current = null;
    setPulling(false);
  };
  const key = (e: KeyboardEvent): void => {
    const way = e.key === "ArrowUp" || e.key === "ArrowRight" ? 1 : e.key === "ArrowDown" || e.key === "ArrowLeft" ? -1 : 0;
    if (way === 0 || handle.fixed) return;
    e.preventDefault();
    e.stopPropagation();
    const { px } = screenWay(camera, handle, along(handle.value));
    const step = roundPulled(0, px / handle.pull, true);
    set(roundPulled(handle.value + way * step, px / handle.pull, handle.positive));
  };
  const { per: way } = screenWay(camera, handle, along(handle.value));
  const turn = (Math.atan2(way.y, way.x) * 180) / Math.PI;
  const outline = handle.outline?.map((p) => project(camera, p));
  return (
    <>
      {outline !== undefined && outline.every((p) => p !== null) && (
        <svg className="rw-part-picking__dots" width="100%" height="100%" aria-hidden>
          <polygon className="rw-drag-handle__plane" points={outline.map((p) => `${p!.x},${p!.y}`).join(" ")} />
        </svg>
      )}
      <button
        type="button"
        role="slider"
        className="rw-drag-handle"
        data-testid="parts.handle"
        data-field={handle.field}
        style={{ left: at.x, top: at.y }}
        aria-label={`${title} handle`}
        aria-orientation="vertical"
        aria-valuenow={handle.value}
        aria-valuetext={text}
        aria-disabled={handle.fixed ? true : undefined}
        title={handle.fixed ? "An expression sets this size" : `Drag to change the ${title.toLowerCase()}`}
        onPointerDown={down}
        onPointerMove={move}
        onPointerUp={up}
        onPointerCancel={up}
        onKeyDown={key}
      >
        <svg width={16} height={16} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.6} style={{ transform: `rotate(${turn}deg)` }} aria-hidden>
          <path d="M3 8h10M5.2 5.6L2.8 8l2.4 2.4M10.8 5.6L13.2 8l-2.4 2.4" />
        </svg>
      </button>
      <span className="rw-drag-handle__tag" data-testid="parts.handle.tag" style={{ left: at.x, top: at.y }} aria-hidden>
        {handle.prefix}
        {text}
      </span>
    </>
  );
}

/** How the pointer goes on screen for each millimetre along the handle's direction. */
function screenWay(camera: PickCamera, handle: FeatureHandle, at: ReturnType<FeatureHandle["origin"]["clone"]>): { per: { x: number; y: number }; px: number } {
  const a = project(camera, at);
  // Pixels for a millimetre across the view there, whichever way it is seen from.
  const ways = [0, 1, 2].map((k) => {
    const b = project(camera, at.clone().setComponent(k, at.getComponent(k) + 1));
    return a === null || b === null ? 0 : Math.hypot(b.x - a.x, b.y - a.y);
  });
  const px = Math.max(...ways, 1e-3);
  const b = project(camera, at.clone().add(handle.dir));
  const per = a === null || b === null ? { x: 0, y: 0 } : { x: b.x - a.x, y: b.y - a.y };
  return { per: Math.hypot(per.x, per.y) < END_ON * px ? { x: 0, y: -px } : per, px };
}
