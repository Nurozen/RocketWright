/**
 * A row of labels that may have more than it has room for. While it has, it
 * scrolls, with an arrow at each end that says whether there is more that
 * way and goes there, and a label that does not fit whole is not drawn: none
 * is ever cut in the middle of a word.
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { Icon } from "../shell/Icon.tsx";
import { moreIn } from "./scrollCue.ts";

export interface StripView {
  at: number;
  room: number;
}
export interface StripItem {
  start: number;
  end: number;
}

const whole = ({ at, room }: StripView, { start, end }: StripItem): boolean => start >= at - 1 && end <= at + room + 1;

/** Where the row scrolls to have `item` whole: not at all when it is, else as little as does it, its start first. */
export function toWhole(view: StripView, item: StripItem): number {
  if (whole(view, item)) return view.at;
  return Math.max(0, item.start < view.at ? item.start : Math.min(item.start, item.end - view.room));
}

/** Where an arrow goes: the first that did not fit comes next to the arrow it was behind. */
export function pageTo(view: StripView, items: readonly StripItem[], way: "before" | "after"): number {
  if (way === "after") {
    const next = items.find((i) => i.end > view.at + view.room + 1 && i.start > view.at + 1);
    return next?.start ?? view.at;
  }
  const last = items.findLast((i) => i.start < view.at - 1);
  return last === undefined ? 0 : Math.max(0, Math.min(last.start, last.end - view.room));
}

const itemsOf = (row: HTMLElement): { el: HTMLElement; item: StripItem }[] => {
  const from = row.getBoundingClientRect().left + row.clientLeft - row.scrollLeft;
  return [...row.children].map((c) => {
    const el = c as HTMLElement;
    const { left, width } = el.getBoundingClientRect();
    return { el, item: { start: left - from, end: left - from + width } };
  });
};
const viewOf = (row: HTMLElement): StripView => ({ at: row.scrollLeft, room: row.clientWidth });

/**
 * `current` finds what stays in sight whatever the width becomes; `on` is what
 * the row shows, and which of it is current. `names` are the arrows'.
 */
export function Strip({ current, on, names, className, children }: { current: string; on: readonly unknown[]; names: readonly [string, string]; className?: string; children: (row: RefObject<HTMLElement | null>) => ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const row = useRef<HTMLElement>(null);
  const [state, setState] = useState({ scrolls: false, before: false, after: false });

  const look = useCallback((): void => {
    const el = row.current;
    if (box.current === null || el === null) return;
    const view = viewOf(el);
    const style = getComputedStyle(box.current);
    const room = box.current.clientWidth - (Number.parseFloat(style.paddingLeft) || 0) - (Number.parseFloat(style.paddingRight) || 0);
    // Both arrows take their room, so what decides is the room without them.
    const scrolls = el.scrollWidth > el.clientWidth + 1 || (box.current.dataset["scrolls"] === "true" && el.scrollWidth > room + 1);
    const items = itemsOf(el);
    const some = items.some(({ item }) => whole(view, item));
    for (const { el: child, item } of items) {
      if (scrolls && some && !whole(view, item)) child.dataset["cut"] = "true";
      else delete child.dataset["cut"];
    }
    const more = moreIn(el, "x");
    setState((s) => (s.scrolls === scrolls && s.before === more.before && s.after === more.after ? s : { scrolls, ...more }));
  }, []);
  const show = useCallback((): void => {
    const el = row.current;
    const found = el?.querySelectorAll<HTMLElement>(current);
    const target = found === undefined ? undefined : itemsOf(el!).find(({ el: c }) => [...found].some((f) => c.contains(f)));
    if (el === null || target === undefined) return;
    const to = toWhole(viewOf(el), target.item);
    if (to !== el.scrollLeft) el.scrollLeft = to;
  }, [current]);

  useLayoutEffect(show, [show, state.scrolls, ...on]);
  // Every render can change what is in it.
  useLayoutEffect(look);
  useEffect(() => {
    const el = row.current;
    if (el === null) return;
    el.addEventListener("scroll", look, { passive: true });
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
      show();
      look();
    });
    ro?.observe(box.current!);
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", look);
      ro?.disconnect();
    };
  }, [show, look]);

  const arrow = (way: "before" | "after", name: string) =>
    state.scrolls && (
      <button
        type="button"
        className="rw-strip__arrow"
        data-way={way}
        aria-label={name}
        title={name}
        disabled={!state[way]}
        onClick={() => {
          const el = row.current;
          if (el === null) return;
          el.scrollLeft = pageTo(viewOf(el), itemsOf(el).map((i) => i.item), way);
          look();
        }}
      >
        <Icon name="chevron-right" size={16} />
      </button>
    );
  return (
    <div ref={box} className={`rw-strip${className === undefined ? "" : ` ${className}`}`} data-scrolls={state.scrolls ? "true" : undefined}>
      {arrow("before", names[0])}
      {children(row)}
      {arrow("after", names[1])}
    </div>
  );
}
