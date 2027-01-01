/**
 * The open part's features in the order they are built, with the rollback bar
 * among them. Rows are chosen, opened, renamed in place, dragged to another
 * place and switched off here; the bar shows the part as it stood where it is.
 */
import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { NO_RAIL_MATCHES } from "../../shell/railSearch.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { Menu, MenuButton, type MenuEntry } from "../../ui/Menu.tsx";
import { restingEnd, restingScroll, useScrollCue } from "../../ui/scrollCue.ts";
import { useAgentWork, usePickedUp } from "./AgentSteps.tsx";
import { explain } from "./featureText.ts";
import { barMenu, featureMenu } from "./featureMenu.tsx";
import { kindIcon, kindLabel, matchingFeatures, type PartDoc, type PartFeature } from "./model.ts";
import { startable } from "./PartsToolbar.tsx";
import { usePartsUi, type PartsUi } from "./partsUi.ts";
import { threadName, threadSize, threadToDo } from "./threadWords.ts";
import { useRowDrag } from "./useRowDrag.ts";

/** The bar, where a feature's id is expected; no feature has it. */
const BAR = "bar";

const rowStarts = (list: HTMLElement): number[] => [...list.querySelectorAll<HTMLElement>(".rw-feature-row")].map((r) => r.offsetTop);

/**
 * Scrolls the list to show `row` whole, with a whole row first. The bar comes
 * along with a row it is beside, and the feature under the bar with that, where
 * they fit: last in sight, under the shade, the bar looked switched off.
 */
function bring(list: HTMLElement | null, row: HTMLElement | null | undefined): void {
  if (list === null || row == null) return;
  const bar = [row.previousElementSibling, row.nextElementSibling].find((e) => e?.classList.contains("rw-rollback")) as HTMLElement | undefined;
  for (const el of [bar?.nextElementSibling as HTMLElement | null | undefined, bar, row]) {
    if (el == null) continue;
    const to = restingScroll({ at: list.scrollTop, room: list.clientHeight, starts: rowStarts(list), top: el.offsetTop, bottom: el.offsetTop + el.offsetHeight });
    if (to !== list.scrollTop) list.scrollTop = to;
  }
}

/** What a row can lose at an edge and still be in sight (px): the shade over the edge is on the rest of it. */
const SLIVER = 2;
const NONE = { over: false, above: 0, below: 0, bar: null as "above" | "below" | null };

/** At which end of the list a row is out of sight; null while it is in sight. */
const sideOf = (list: HTMLElement, e: HTMLElement): "above" | "below" | null => (e.offsetTop < list.scrollTop - SLIVER ? "above" : e.offsetTop + e.offsetHeight > list.scrollTop + list.clientHeight + SLIVER ? "below" : null);

/** How many features the list has out of sight at each end, and at which the rollback bar is. A row that is cut is one. */
export function outOfSight(list: HTMLElement): typeof NONE {
  const pad = Number.parseFloat(list.style.getPropertyValue("--rw-rest") || "0");
  if (list.scrollHeight - pad <= list.clientHeight + 1) return NONE;
  const side = (e: HTMLElement): "above" | "below" | null => sideOf(list, e);
  const sides = [...list.querySelectorAll<HTMLElement>(".rw-feature-row")].map(side);
  const bar = list.querySelector<HTMLElement>(".rw-rollback");
  return { over: true, above: sides.filter((s) => s === "above").length, below: sides.filter((s) => s === "below").length, bar: bar === null ? null : side(bar) };
}

/** The list's end is made to rest on a whole row too. */
function settle(list: HTMLElement): void {
  const pad = Number.parseFloat(list.style.getPropertyValue("--rw-rest") || "0");
  const to = restingEnd({ room: list.clientHeight, all: list.scrollHeight - pad, starts: rowStarts(list) });
  if (to !== pad) list.style.setProperty("--rw-rest", `${to}px`);
}

/** Why a feature failed, for a person. */
export const failure = (f: PartFeature, doc: PartDoc): string => explain(f, { fields: f.fields ?? {} }, doc).text;

export function FeatureList({ store, ui, doc, folded, onFold }: { store: AppStore; ui: PartsUi; doc: PartDoc | null; folded: boolean; onFold: (folded: boolean) => void }) {
  const selected = useAppState(store, (s) => s.parts.feature);
  const held = useAppState(store, (s) => s.parts.dialog);
  const sketch = useAppState(store, (s) => s.parts.sketch);
  /** What is open on a feature: its dialog, or the sketch itself. The list does the same for both. */
  const dialog = useMemo(() => held ?? (sketch === null ? null : { feature: sketch.feature, name: sketch.name, kind: "sketch", stale: sketch.stale }), [held, sketch?.feature, sketch?.name, sketch?.stale]);
  const kinds = useAppState(store, (s) => s.parts.kinds);
  const busy = useAppState(store, (s) => s.parts.busy);
  const units = useAppState(store, (s) => s.ui.units);
  const bar = useAppState(store, (s) => s.parts.bar);
  const rolling = useAppState(store, (s) => s.parts.rolling);
  const { madeBy, overBy, renaming } = usePartsUi(ui);
  const { marks } = useAgentWork(store, doc);
  const picked = usePickedUp(store, doc?.part ?? null);
  const [query, setQuery] = useState<string | null>(null);
  const [failing, setFailing] = useState(false);
  const [barChosen, setBarChosen] = useState(false);
  const [menu, setMenu] = useState<{ x: number; y: number; of: string } | null>(null);
  const features = doc?.features ?? [];
  const failed = features.filter((f) => f.status === "failed").length;
  const onlyFailed = failing && failed > 0;
  const matching = matchingFeatures(features, folded ? "" : (query ?? ""));
  const shown = onlyFailed ? matching.filter((f) => f.status === "failed") : matching;
  const whole = shown.length === features.length;
  const list = useRef<HTMLUListElement>(null);
  const rows = useRef(new Map<string, HTMLLIElement>());
  const parts = () => store.getState().parts;

  const [hidden, setHidden] = useState(NONE);
  useScrollCue(list, "y", (el) => {
    settle(el);
    const now = outOfSight(el);
    setHidden((was) => (was.over === now.over && was.above === now.above && was.below === now.below && was.bar === now.bar ? was : now));
  });
  /** Where what made the thing under the pointer is, when the list does not show it. */
  const overAway = ((): "above" | "below" | null => {
    const [el, row] = [list.current, overBy === null ? undefined : rows.current.get(overBy)];
    return el === null || row === undefined || !hidden.over ? null : sideOf(el, row);
  })();
  /** By as many whole rows as it shows, less one that stays in sight. */
  const page = (way: 1 | -1): void => {
    const el = list.current;
    if (el === null) return;
    const starts = rowStarts(el);
    const row = (starts[1] ?? el.clientHeight) - (starts[0] ?? 0);
    const to = el.scrollTop + way * Math.max(row, el.clientHeight - row);
    el.scrollTop = starts.find((s) => s >= to - row / 2) ?? el.scrollHeight;
  };
  useEffect(() => {
    if (selected !== null) setBarChosen(false);
  }, [selected]);
  // The row that matters is in sight, wherever the list had been scrolled to and whatever room it has:
  // an open dialog's feature, else what made the pick. The list keeps still under what is only pointed at.
  const about = dialog !== null ? (dialog.feature ?? "") : (madeBy.at(-1) ?? null);
  const inDialog = dialog !== null;
  useEffect(() => {
    const el = list.current;
    if (about === null || el === null) return;
    const show = () => bring(el, inDialog ? el.querySelector<HTMLElement>('[data-editing="true"], [data-draft="true"]') : rows.current.get(about));
    show();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(show);
    ro?.observe(el);
    return () => ro?.disconnect();
  }, [about, inDialog]);

  /** How many features stand above the bar. While a dialog is open the part is shown up to its feature, and while that is out of date, whole. */
  const above = dialog?.stale === true ? features.length : dialog !== null && dialog.feature !== null ? features.findIndex((f) => f.id === dialog.feature) + 1 : bar === null ? features.length : features.findIndex((f) => f.id === bar) + 1;
  const rollToRow = (n: number): void => parts().rollTo(n >= features.length ? null : n <= 0 ? "" : features[n - 1]!.id);

  const { drag, start, dragged } = useRowDrag<string>({
    list: () => list.current,
    rows: () => features.flatMap((f) => rows.current.get(f.id) ?? []),
    drop: (what, slot) => {
      if (what === BAR) rollToRow(slot);
      else void parts().moveFeature(what, slot === 0 ? "" : features[slot - 1]!.id);
    },
  });
  // Between rows that are hidden there is no place to drop on.
  const canDrag = whole && !folded && dialog === null && renaming === null;

  // One row takes Tab: the chosen one, else the first.
  const tabStop = shown.some((f) => f.id === selected) ? selected : (shown[0]?.id ?? null);
  const select = (id: string | null) => parts().selectFeature(id);
  const focusRow = (id: string | undefined) => (id === undefined ? undefined : rows.current.get(id)?.focus());
  const move = async (f: PartFeature, by: 1 | -1): Promise<void> => {
    const at = features.indexOf(f);
    if (parts().busy || (by === -1 ? at === 0 : at === features.length - 1)) return;
    await parts().moveFeature(f.id, by === -1 ? (features[at - 2]?.id ?? "") : features[at + 1]!.id);
    focusRow(f.id);
  };
  const onRowKey = (e: KeyboardEvent, f: PartFeature, index: number) => {
    if (e.target !== e.currentTarget) return;
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (step !== 0 && e.altKey) {
      e.preventDefault();
      if (dialog === null) void move(f, step);
      return;
    }
    const to = step !== 0 ? index + step : e.key === "Home" ? 0 : e.key === "End" ? shown.length - 1 : null;
    if (to !== null) {
      e.preventDefault();
      const next = shown[Math.max(0, Math.min(shown.length - 1, to))];
      if (next === undefined) return;
      // Walking the list while a dialog is open chooses nothing for it.
      if (dialog === null) select(next.id);
      focusRow(next.id);
    } else if (e.key === "Escape") {
      if (dialog !== null) return;
      select(null);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      if (e.key === "Enter" && dialog === null && f.id === selected) void parts().editFeature(f.id);
      else select(f.id);
    } else if (dialog === null && e.key === "F2") {
      e.preventDefault();
      ui.setRenaming(f.id);
    } else if (dialog === null && (e.key === "Delete" || e.key === "Backspace")) {
      e.preventDefault();
      if (!parts().busy) void parts().deleteFeature(f.id);
    } else if (dialog === null && (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey))) {
      e.preventDefault();
      const r = e.currentTarget.getBoundingClientRect();
      select(f.id);
      setMenu({ x: r.left + 24, y: r.bottom, of: f.id });
    }
  };
  const onMenu = (e: MouseEvent, of: string): void => {
    e.preventDefault();
    if (dialog !== null) return;
    if (of !== BAR) select(of);
    setMenu({ x: e.clientX, y: e.clientY, of });
  };
  const barName = above >= features.length ? "at the end" : above === 0 ? "before the first feature" : `after ${features[above - 1]!.name}`;
  const barRow =
    folded || !whole || features.length === 0 ? null : (
      <li
        key={BAR}
        className="rw-rollback"
        role="option"
        aria-roledescription="rollback bar"
        aria-label={`Rollback bar, ${barName}. Up and down arrows move it.`}
        aria-selected={barChosen}
        aria-busy={rolling ? true : undefined}
        aria-disabled={inDialog ? true : undefined}
        tabIndex={inDialog ? -1 : 0}
        data-testid="parts.rollback"
        data-after={bar ?? undefined}
        data-dragging={drag?.what === BAR ? "true" : undefined}
        title={inDialog ? `Accept or cancel ${dialog!.name} first` : "Drag to see the part as it stood earlier"}
        onPointerDown={(e) => !inDialog && start(BAR, e)}
        onClick={() => {
          if (inDialog || dragged()) return;
          select(null);
          setBarChosen(true);
        }}
        onFocus={() => !inDialog && setBarChosen(true)}
        onBlur={() => setBarChosen(false)}
        onContextMenu={(e) => onMenu(e, BAR)}
        onKeyDown={(e) => {
          if (inDialog) return;
          const to = e.key === "ArrowUp" ? above - 1 : e.key === "ArrowDown" ? above + 1 : e.key === "Home" ? 0 : e.key === "End" ? features.length : null;
          if (to !== null) {
            e.preventDefault();
            rollToRow(to);
          } else if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
            e.preventDefault();
            const r = e.currentTarget.getBoundingClientRect();
            setMenu({ x: r.left + 24, y: r.bottom, of: BAR });
          }
        }}
      >
        <Icon name="grip" size={16} />
        <span>Rollback</span>
        {rolling && <Icon name="spinner" size={14} className="rw-spin" />}
      </li>
    );
  // The bar has another element's place when it moves; the focus goes with it.
  const stood = useRef(bar);
  useEffect(() => {
    if (stood.current === bar) return;
    stood.current = bar;
    const row = list.current?.querySelector<HTMLElement>('[data-testid="parts.rollback"]');
    if (barChosen) row?.focus();
    // Between the last feature it shows and the first it hides, so it is seen that it hides some.
    bring(list.current, row?.nextElementSibling as HTMLElement | null);
    bring(list.current, row?.previousElementSibling as HTMLElement | null);
  }, [bar]);

  const menuOf = menu === null || menu.of === BAR ? null : (features.find((f) => f.id === menu.of) ?? null);
  const draftRow = dialog !== null && dialog.feature === null && whole && (
    <li key="draft" className="rw-nav-row rw-feature-row" role="presentation" data-testid="parts.feature.draft" data-draft="true">
      <Icon name={kindIcon(dialog.kind)} size={20} />
      {!folded && <span className="rw-feature-row__name">{dialog.name}</span>}
      {!folded && sketch !== null && <span className="rw-feature-row__tag">Drawing</span>}
    </li>
  );
  const byAgentText = [...marks.values()].includes("changed") ? "Made or changed by agent" : "Made by agent";
  return (
    <section className="rw-rail__nav rw-parts-rail__features" aria-label="Features" data-testid="parts.features">
      <div className="rw-rail__nav-head">
        {!folded && (
          <>
            <h2 className="rw-section-title" data-testid="rail.nav-title">
              Features
            </h2>
            {failed > 0 && (
              <button
                type="button"
                className="rw-feature-failed"
                data-testid="parts.features.failed"
                aria-pressed={onlyFailed}
                aria-label={`${failed} failed. Show only ${failed === 1 ? "it" : "them"}`}
                title={onlyFailed ? "Show every feature" : "Show only what failed"}
                onClick={() => setFailing(!onlyFailed)}
              >
                <Icon name="alert" size={14} />
                {failed} failed
              </button>
            )}
            <button type="button" className="rw-icon-button" data-testid="parts.features.filter" aria-label="Filter features" title="Filter features" aria-pressed={query !== null} onClick={() => setQuery((q) => (q === null ? "" : null))}>
              <Icon name="filter" size={18} />
            </button>
            <MenuButton label="New feature" testId="parts.features.new" className="rw-icon-button" items={startable((kinds ?? []).map((k) => k.name)).map((k): MenuEntry => ({ id: k, label: kindLabel(k), icon: <Icon name={kindIcon(k)} size={18} />, disabled: doc === null || busy || dialog !== null, onSelect: () => (k === "sketch" ? parts().newSketch() : void parts().newFeature(k)) }))}>
              <Icon name="plus" size={18} />
            </MenuButton>
          </>
        )}
        <button type="button" className="rw-icon-button" data-testid="parts.fold" aria-label={folded ? "Unfold the panels" : "Fold the panels"} title={folded ? "Unfold the panels" : "Fold the panels"} aria-expanded={!folded} onClick={() => onFold(!folded)}>
          <Icon name={folded ? "panel-open" : "panel-close"} size={18} />
        </button>
      </div>
      {!folded && query !== null && <input className="rw-rail__search" type="search" placeholder="Filter features" aria-label="Filter features by name or kind" data-testid="parts.features.query" value={query} autoFocus onChange={(e) => setQuery(e.currentTarget.value)} />}
      <ul ref={list} className="rw-list rw-parts-rail__list" role="listbox" aria-label="Features" data-testid="parts.features.list" data-end={hidden.below === 0 && hidden.bar !== "below" ? "true" : undefined} data-dragging={drag !== null ? "true" : undefined}>
        {above === 0 && draftRow}
        {above === 0 && barRow}
        {shown.flatMap((f, i) => {
          const at = features.indexOf(f);
          const rolled = at >= above;
          const said = f.status === "failed" && doc !== null ? failure(f, doc) : null;
          const mark = marks.get(f.id);
          const yours = mark === undefined && picked?.features.some((p) => p.id === f.id) === true;
          const thread = f.thread ?? null;
          const left = thread === null ? null : threadToDo(thread);
          const title = `${f.name} · ${kindLabel(f.kind)}${thread === null ? "" : ` · ${threadName(thread)}, ${threadSize(thread, units)}${left === null ? "" : `, not in the shape: ${left}`}`}${mark === undefined ? "" : mark === "made" ? " · made by the agent" : " · changed by the agent"}${yours ? " · changed by you" : ""}${said !== null ? ` · ${said}` : f.status === "suppressed" ? " · switched off" : rolled ? " · switched off by the rollback bar" : ""}`;
          const row = (
            <li
              key={f.id}
              ref={(el) => {
                if (el === null) rows.current.delete(f.id);
                else rows.current.set(f.id, el);
              }}
              className="rw-nav-row rw-feature-row"
              role="option"
              tabIndex={f.id === tabStop ? 0 : -1}
              data-testid="parts.feature"
              data-feature={f.id}
              data-kind={f.kind}
              data-status={f.status}
              data-rolled={rolled ? "true" : undefined}
              data-agent={mark}
              data-editing={dialog?.feature === f.id ? "true" : undefined}
              data-over={overBy === f.id ? "true" : undefined}
              data-made={madeBy.includes(f.id) ? "true" : undefined}
              data-dragging={drag?.what === f.id ? "true" : undefined}
              data-drop={drag === null ? undefined : drag.slot === at ? "before" : drag.slot === features.length && at === features.length - 1 ? "after" : undefined}
              aria-selected={f.id === selected}
              aria-label={title}
              title={title}
              onPointerDown={(e) => canDrag && start(f.id, e)}
              onClick={() => {
                if (!dragged()) select(f.id);
              }}
              onDoubleClick={() => {
                if (dialog === null && renaming === null) void parts().editFeature(f.id);
              }}
              onContextMenu={(e) => onMenu(e, f.id)}
              onKeyDown={(e) => onRowKey(e, f, i)}
            >
              <Icon name={kindIcon(f.kind)} size={20} />
              {!folded && (
                <span className="rw-feature-row__text">
                  {renaming === f.id ? <NameField store={store} ui={ui} feature={f} onDone={() => setTimeout(() => focusRow(f.id))} /> : <span className="rw-feature-row__name">{f.name}</span>}
                  {said !== null && <span className="rw-feature-row__message">{said}</span>}
                </span>
              )}
              {!folded && sketch !== null && sketch.feature === f.id && <span className="rw-feature-row__tag">Editing</span>}
              {!folded && thread !== null && sketch === null && (
                <span className="rw-feature-row__thread" data-testid="parts.feature.thread" data-to-do={left === null ? undefined : "true"}>
                  {thread.size}
                  {left !== null && ` · ${thread.internal ? "to tap" : "to cut"}`}
                </span>
              )}
              {f.status === "failed" && <Icon name="alert" size={14} className="rw-feature-row__alert" />}
              {!folded && mark !== undefined && <Icon name="agent" size={16} className="rw-feature-row__agent" />}
              {!folded && yours && <Icon name="hand" size={16} className="rw-feature-row__yours" />}
            </li>
          );
          return at === above - 1 ? [row, draftRow, barRow] : [row];
        })}
      </ul>
      {!folded && doc !== null && features.length === 0 && dialog === null && <p className="rw-rail__empty">No features yet.</p>}
      {!folded && (hidden.over || (marks.size > 0 && dialog === null)) && (
        <div className="rw-parts-rail__foot">
          {marks.size > 0 && dialog === null && (
            <span className="rw-parts-rail__legend" data-testid="parts.features.legend" title={byAgentText}>
              <Icon name="agent" size={16} className="rw-feature-row__agent" />
              {hidden.over ? "By agent" : byAgentText}
            </span>
          )}
          {hidden.over && (
            <span className="rw-parts-rail__more">
              <More way="above" count={hidden.above} bar={hidden.bar === "above"} over={overAway === "above"} go={() => page(-1)} />
              <More way="below" count={hidden.below} bar={hidden.bar === "below"} over={overAway === "below"} go={() => page(1)} />
            </span>
          )}
        </div>
      )}
      {!folded && features.length > 0 && shown.length === 0 && <p className="rw-rail__empty">{NO_RAIL_MATCHES}</p>}
      <Menu
        open={menu !== null && (menu.of === BAR || menuOf !== null)}
        anchor={menu}
        onClose={() => setMenu(null)}
        label={menuOf?.name ?? "Rollback bar"}
        testId="parts.feature-menu"
        items={menu === null || doc === null ? [] : menu.of === BAR ? barMenu(store) : menuOf === null ? [] : featureMenu({ store, ui, doc, feature: menuOf })}
      />
    </section>
  );
}

/** What the list has past one of its ends, and the way there. `over`: what made the thing under the pointer is that way. */
function More({ way, count, bar, over, go }: { way: "above" | "below"; count: number; bar: boolean; over: boolean; go: () => void }) {
  if (count === 0 && !bar) return null;
  const what = count === 0 ? "Rollback" : `${count} ${way}`;
  const all = [count > 0 && `${count} ${count === 1 ? "feature" : "features"}`, bar && "the rollback bar"].filter(Boolean).join(" and ");
  return (
    <button type="button" className="rw-parts-rail__page" data-testid={`parts.features.${way}`} data-count={count} data-over={over ? "true" : undefined} aria-label={`Show what is ${way}: ${all}`} title={`${all[0]!.toUpperCase()}${all.slice(1)} ${way}`} onClick={go}>
      <Icon name={way === "above" ? "chevron-up" : "chevron-down"} size={14} />
      {what}
    </button>
  );
}

/** The name, typed over where it stands. */
function NameField({ store, ui, feature, onDone }: { store: AppStore; ui: PartsUi; feature: PartFeature; onDone: () => void }) {
  const [text, setText] = useState(feature.name);
  const over = useRef(false);
  const finish = (save: boolean): void => {
    if (over.current) return;
    over.current = true;
    ui.setRenaming(null);
    if (save) void store.getState().parts.renameFeature(feature.id, text);
    onDone();
  };
  return (
    <input
      className="rw-feature-row__input"
      data-testid="parts.feature.name"
      aria-label={`Name of ${feature.name}`}
      value={text}
      autoFocus
      spellCheck={false}
      autoComplete="off"
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => setText(e.currentTarget.value)}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      onBlur={() => finish(true)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") finish(true);
        else if (e.key === "Escape") finish(false);
      }}
    />
  );
}
