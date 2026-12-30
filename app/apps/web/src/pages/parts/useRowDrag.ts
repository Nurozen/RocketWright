/**
 * Dragging a row of the feature list, or the rollback bar, to another place
 * between the rows. A press that hardly moves stays a click.
 */
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";

const START_PX = 4;
/** This near the list's end the list scrolls (px), by this much for each move. */
const EDGE_PX = 24;
const SCROLL_PX = 10;

export interface RowDrag<T> {
  what: T;
  /** The row it would come before, counted from 0; the number of rows for the end. */
  slot: number;
}

export function useRowDrag<T>({ list, rows, drop }: { list: () => HTMLElement | null; rows: () => HTMLElement[]; drop: (what: T, slot: number) => void }): {
  drag: RowDrag<T> | null;
  start: (what: T, e: ReactPointerEvent) => void;
  /** True for the click that ends a drag, which is not a click on the row. */
  dragged: () => boolean;
} {
  const [drag, setDrag] = useState<RowDrag<T> | null>(null);
  const press = useRef<{ what: T; y: number; slot: number | null } | null>(null);
  const moved = useRef(false);
  const latest = useRef({ list, rows, drop });
  latest.current = { list, rows, drop };
  const stop = useRef<(() => void) | null>(null);
  useEffect(() => () => stop.current?.(), []);

  const start = (what: T, e: ReactPointerEvent): void => {
    moved.current = false;
    if (e.button !== 0 || stop.current !== null) return;
    press.current = { what, y: e.clientY, slot: null };
    const move = (m: PointerEvent): void => {
      const p = press.current;
      if (p === null || (p.slot === null && Math.abs(m.clientY - p.y) < START_PX)) return;
      m.preventDefault();
      moved.current = true;
      const box = latest.current.list()?.getBoundingClientRect();
      if (box !== undefined && box.height > 0) {
        if (m.clientY < box.top + EDGE_PX) latest.current.list()?.scrollBy?.(0, -SCROLL_PX);
        else if (m.clientY > box.bottom - EDGE_PX) latest.current.list()?.scrollBy?.(0, SCROLL_PX);
      }
      p.slot = latest.current.rows().filter((r) => {
        const { top, height } = r.getBoundingClientRect();
        return m.clientY > top + height / 2;
      }).length;
      setDrag({ what: p.what, slot: p.slot });
    };
    const end = (): void => {
      stop.current?.();
      const p = press.current;
      press.current = null;
      setDrag(null);
      // Only the click that comes with this release is the drag's.
      setTimeout(() => void (moved.current = false));
      if (p !== null && p.slot !== null) latest.current.drop(p.what, p.slot);
    };
    const cancel = (): void => {
      stop.current?.();
      press.current = null;
      setDrag(null);
    };
    const key = (k: KeyboardEvent): void => {
      if (k.key !== "Escape" || press.current?.slot == null) return;
      k.preventDefault();
      k.stopPropagation();
      cancel();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", key, true);
    stop.current = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", key, true);
      stop.current = null;
    };
  };
  return { drag, start, dragged: () => moved.current };
}
