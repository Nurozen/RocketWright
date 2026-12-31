/**
 * A scrolled list or strip says so: `data-more` on it names the ends that hide
 * something (`before`, `after`), and its style draws that. Rows and labels
 * rest whole at the edge the reading starts from.
 */
import { useLayoutEffect, type RefObject } from "react";

/** Which ends of `el` hide something, along the way it scrolls. */
export function moreIn(el: { scrollTop: number; scrollLeft: number; clientHeight: number; clientWidth: number; scrollHeight: number; scrollWidth: number }, axis: "x" | "y"): { before: boolean; after: boolean } {
  const [at, room, all] = axis === "y" ? [el.scrollTop, el.clientHeight, el.scrollHeight] : [el.scrollLeft, el.clientWidth, el.scrollWidth];
  return { before: at > 1, after: at + room < all - 1 };
}

/** Keeps `data-more` true of what `ref` shows, whatever scrolls it, sizes it or fills it. `also` runs before each look. */
export function useScrollCue(ref: RefObject<HTMLElement | null>, axis: "x" | "y" = "y", also?: (el: HTMLElement) => void): void {
  const tell = (): void => {
    const el = ref.current;
    if (el === null) return;
    also?.(el);
    const { before, after } = moreIn(el, axis);
    const more = [before && "before", after && "after"].filter(Boolean).join(" ");
    if (more === "") delete el.dataset["more"];
    else if (el.dataset["more"] !== more) el.dataset["more"] = more;
  };
  // Every render can change what is in it.
  useLayoutEffect(tell);
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) return;
    el.addEventListener("scroll", tell, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(tell);
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", tell);
      ro?.disconnect();
    };
  }, [ref, axis]);
}

/** What a list needs under its last row to come to rest at its end with a whole row (one of `starts`) first. */
export function restingEnd({ room, all, starts }: { room: number; all: number; starts: readonly number[] }): number {
  const last = all - room;
  return last <= 0 ? 0 : Math.ceil((starts.find((s) => s >= last - 1) ?? last) - last);
}

/**
 * Where a list scrolls to show the row from `top` to `bottom` whole: not at
 * all when it is in sight, else as little as leaves a whole row (one of
 * `starts`) at the list's top. `edge` is what covers its first and last px.
 */
export function restingScroll({ at, room, starts, top, bottom, edge }: { at: number; room: number; starts: readonly number[]; top: number; bottom: number; edge: { top: number; bottom: number } }): number {
  if (top >= at + edge.top - 1 && bottom <= at + room - edge.bottom + 1) return at;
  const above = top < at + edge.top;
  const whole = starts.filter((s) => (above ? s <= top - edge.top + 1 : s >= bottom + edge.bottom - room - 1));
  // Where no row's start will do, the row itself comes first.
  return Math.max(0, above ? (whole.at(-1) ?? 0) : Math.min(whole[0] ?? top, top - edge.top));
}
