/**
 * A row of labels that may have more than it has room for. While it has, it
 * shows the run of whole labels that fits, with an arrow at each end that
 * says whether there is more that way and goes there. The others are out of
 * the layout, so none is cut and none leaves a hole where it would be.
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { Icon } from "../shell/Icon.tsx";

export interface StripItem {
  start: number;
  end: number;
}
/** The label a run is laid from, and the way it is filled first. */
export interface StripAnchor {
  at: number;
  way: "before" | "after";
}

/** The run of labels, first and last, that `room` holds whole when it is laid from `anchor`. What is left over goes to the other side of it. */
export function runOf(items: readonly StripItem[], room: number, { at, way }: StripAnchor): { first: number; last: number } {
  const from = Math.max(0, Math.min(items.length - 1, at));
  let [first, last] = [from, from];
  const fits = (a: number, b: number): boolean => a >= 0 && b < items.length && items[b]!.end - items[a]!.start <= room + 1;
  for (const side of way === "after" ? (["after", "before"] as const) : (["before", "after"] as const)) {
    if (side === "after") while (fits(first, last + 1)) last++;
    else while (fits(first - 1, last)) first--;
  }
  return { first, last };
}

/** Where a run is laid from to have `item` in it: as it is when it has, else with it at the end it was past. */
export function toHave(run: { first: number; last: number }, item: number, now: StripAnchor): StripAnchor {
  return item < run.first ? { at: item, way: "after" } : item > run.last ? { at: item, way: "before" } : now;
}

/** What joins two labels, such as a history's hairlines; it is no label itself. */
const joins = (el: HTMLElement): boolean => el.getAttribute("aria-hidden") === "true";

/**
 * `current` finds what stays in sight whatever the width becomes; `on` is what
 * the row shows, and which of it is current. `names` are the arrows'.
 */
export function Strip({ current, on, names, className, children }: { current: string; on: readonly unknown[]; names: readonly [string, string]; className?: string; children: (row: RefObject<HTMLElement | null>) => ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const row = useRef<HTMLElement>(null);
  const anchor = useRef<StripAnchor>({ at: 0, way: "after" });
  const run = useRef({ first: 0, last: 0 });
  /** The labels and the bar, by their widths, that there was no room for. */
  const over = useRef("");
  const [state, setState] = useState({ scrolls: false, before: false, after: false });

  /** Measures the row with every label in it, then takes out those past the run. With `seek`, the run is moved to have the current label. */
  const look = useCallback(
    (seek: boolean): void => {
      const el = row.current;
      if (box.current === null || el === null) return;
      const children = [...el.children] as HTMLElement[];
      for (const c of children) delete c.dataset["cut"];
      const style = getComputedStyle(box.current);
      const room = box.current.clientWidth - (Number.parseFloat(style.paddingLeft) || 0) - (Number.parseFloat(style.paddingRight) || 0);
      const arrows = box.current.dataset["scrolls"] === "true";
      const [head, tail] = [children[0]?.getBoundingClientRect(), children.at(-1)?.getBoundingClientRect()];
      const what = `${Math.round((tail?.right ?? 0) - (head?.left ?? 0))} in ${box.current.parentElement?.clientWidth}`;
      // Both arrows take their room, so what decides is the room without them. But with them the strip asks for
      // more, and can be given more, than it gets without: what it had no room for once it has none for now.
      const scrolls = arrows ? el.scrollWidth > room + 1 || what === over.current : el.scrollWidth > el.clientWidth + 1;
      if (!arrows && scrolls) over.current = what;
      const tell = (before: boolean, after: boolean): void => setState((s) => (s.scrolls === scrolls && s.before === before && s.after === after ? s : { scrolls, before, after }));
      // The arrows are drawn first; what is left beside them is the room there is.
      if (!scrolls || !arrows) return tell(false, false);
      const labels = children.filter((c) => !joins(c));
      if (labels.length === 0) return tell(false, false);
      const items = labels.map((c): StripItem => {
        const { left, right } = c.getBoundingClientRect();
        return { start: left, end: right };
      });
      const width = el.clientWidth;
      run.current = runOf(items, width, anchor.current);
      const wanted = seek ? labels.findIndex((c) => c.matches(current) || c.querySelector(current) !== null) : -1;
      if (wanted >= 0) {
        anchor.current = toHave(run.current, wanted, anchor.current);
        run.current = runOf(items, width, anchor.current);
      }
      const { first, last } = run.current;
      const from = children.indexOf(labels[first]!);
      const to = children.indexOf(labels[last]!);
      children.forEach((c, i) => {
        if (i < from || i > to) c.dataset["cut"] = "true";
      });
      tell(first > 0, last < labels.length - 1);
    },
    [current],
  );

  // Every render can change what is in it; the current label is looked for only when it is another, so the arrows can leave it.
  const sought = useRef<readonly unknown[]>([]);
  useLayoutEffect(() => {
    const now = [current, state.scrolls, ...on];
    const other = now.length !== sought.current.length || now.some((v, i) => v !== sought.current[i]);
    sought.current = now;
    look(other);
  });
  useEffect(() => {
    if (box.current === null || typeof ResizeObserver === "undefined") return;
    // Its bar, too: a strip no wider than its labels does not grow with that. Only another width of the bar
    // looks for the current label again; a run the arrows chose has another width of its own.
    const bar = box.current.parentElement;
    let was = -1;
    const ro = new ResizeObserver(() => {
      const now = bar?.clientWidth ?? 0;
      look(now !== was);
      was = now;
    });
    ro.observe(box.current);
    if (bar !== null) ro.observe(bar);
    return () => ro.disconnect();
  }, [look]);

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
          anchor.current = way === "after" ? { at: run.current.last + 1, way } : { at: run.current.first - 1, way };
          look(false);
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
