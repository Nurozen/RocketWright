/**
 * The Parts page's half of the left rail: the open part's features in the
 * order they are built, and its parameters. In a narrow window both fold to a
 * strip of icons, so the part keeps its room.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { NO_RAIL_MATCHES } from "../../shell/railSearch.ts";
import { useDirtyField, windowLostFocus } from "../../state/dirtyFields.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { diagnosticPlainText, DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { kindIcon, kindLabel, matchingFeatures, paramHint, type PartDoc, type PartFeature } from "./model.ts";
import { useNarrow, usePartsUi, type PartsUi } from "./partsUi.ts";

export function PartsRail({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const list = useAppState(store, (s) => s.parts.list);
  const open = useAppState(store, (s) => s.parts.open);
  const read = useAppState(store, (s) => s.parts.doc);
  const doc = read?.part === open ? read : null;
  const narrow = useNarrow();
  const folded = usePartsUi(ui).folded ?? narrow;
  if (list === null || list.length === 0) return <div className="rw-parts-rail" data-testid="parts.rail" data-folded="false" />;
  return (
    <div className="rw-parts-rail" data-testid="parts.rail" data-folded={folded ? "true" : "false"}>
      <Features store={store} ui={ui} doc={doc} folded={folded} onFold={(f) => ui.fold(f)} />
      {!folded && <Parameters store={store} doc={doc} />}
    </div>
  );
}

function rowTitle(f: PartFeature): string {
  const state = f.status === "failed" ? ` · ${diagnosticPlainText(f.message ?? "failed")}` : f.status === "suppressed" ? " · switched off" : "";
  return `${f.name} · ${kindLabel(f.kind)}${state}`;
}

function Features({ store, ui, doc, folded, onFold }: { store: AppStore; ui: PartsUi; doc: PartDoc | null; folded: boolean; onFold: (folded: boolean) => void }) {
  const selected = useAppState(store, (s) => s.parts.feature);
  const { madeBy } = usePartsUi(ui);
  const [query, setQuery] = useState<string | null>(null);
  const features = doc?.features ?? [];
  const shown = matchingFeatures(features, folded ? "" : (query ?? ""));
  const rows = useRef(new Map<string, HTMLLIElement>());
  // What made the pick shows, wherever the list had been scrolled to.
  useEffect(() => {
    const row = madeBy.length === 0 ? undefined : rows.current.get(madeBy.at(-1)!);
    row?.scrollIntoView?.({ block: "nearest" });
  }, [madeBy]);
  // One row takes Tab: the chosen one, else the first.
  const tabStop = shown.some((f) => f.id === selected) ? selected : (shown[0]?.id ?? null);
  const select = (id: string | null) => store.getState().parts.selectFeature(id);
  const onKeyDown = (e: KeyboardEvent, index: number) => {
    const to = e.key === "ArrowDown" ? index + 1 : e.key === "ArrowUp" ? index - 1 : e.key === "Home" ? 0 : e.key === "End" ? shown.length - 1 : null;
    if (to !== null) {
      e.preventDefault();
      const next = shown[Math.max(0, Math.min(shown.length - 1, to))];
      if (next === undefined) return;
      select(next.id);
      rows.current.get(next.id)?.focus();
    } else if (e.key === "Escape") select(null);
    else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      select(shown[index]!.id);
    }
  };
  return (
    <section className="rw-rail__nav rw-parts-rail__features" aria-label="Features" data-testid="parts.features">
      <div className="rw-rail__nav-head">
        {!folded && (
          <>
            <h2 className="rw-section-title" data-testid="rail.nav-title">
              Features
            </h2>
            <button type="button" className="rw-icon-button" data-testid="parts.features.filter" aria-label="Filter features" title="Filter features" aria-pressed={query !== null} onClick={() => setQuery((q) => (q === null ? "" : null))}>
              <Icon name="filter" size={18} />
            </button>
          </>
        )}
        <button type="button" className="rw-icon-button" data-testid="parts.fold" aria-label={folded ? "Unfold the panels" : "Fold the panels"} title={folded ? "Unfold the panels" : "Fold the panels"} aria-expanded={!folded} onClick={() => onFold(!folded)}>
          <Icon name={folded ? "panel-open" : "panel-close"} size={18} />
        </button>
      </div>
      {!folded && query !== null && <input className="rw-rail__search" type="search" placeholder="Filter features" aria-label="Filter features by name or kind" data-testid="parts.features.query" value={query} autoFocus onChange={(e) => setQuery(e.currentTarget.value)} />}
      <ul className="rw-list rw-parts-rail__list" role="listbox" aria-label="Features" data-testid="parts.features.list">
        {shown.map((f, i) => (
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
            data-made={madeBy.includes(f.id) ? "true" : undefined}
            aria-selected={f.id === selected}
            aria-label={rowTitle(f)}
            title={rowTitle(f)}
            onClick={() => select(f.id)}
            onKeyDown={(e) => onKeyDown(e, i)}
          >
            <Icon name={kindIcon(f.kind)} size={20} />
            {!folded && (
              <span className="rw-feature-row__text">
                <span className="rw-feature-row__name">{f.name}</span>
                {f.status === "failed" && f.message != null && <span className="rw-feature-row__message"><DiagnosticText text={f.message} /></span>}
              </span>
            )}
            {f.status === "failed" && <Icon name="alert" size={14} className="rw-feature-row__alert" />}
          </li>
        ))}
      </ul>
      {!folded && doc !== null && features.length === 0 && <p className="rw-rail__empty">No features yet.</p>}
      {!folded && features.length > 0 && shown.length === 0 && <p className="rw-rail__empty">{NO_RAIL_MATCHES}</p>}
    </section>
  );
}

/**
 * The part's own values. A placement in the rocket can have others: they get a
 * column of their own after the value, in each row and the head.
 */
function Parameters({ store, doc }: { store: AppStore; doc: PartDoc | null }) {
  const params = doc?.params ?? [];
  return (
    <section className="rw-rail__nav rw-parts-rail__params" aria-label="Parameters" data-testid="parts.params">
      <div className="rw-rail__nav-head">
        <h2 className="rw-section-title">Parameters</h2>
      </div>
      {doc !== null && params.length === 0 ? (
        <p className="rw-rail__empty">No parameters. A size worth changing later can be given a name.</p>
      ) : (
        <table className="rw-params" data-testid="parts.params.table">
          <thead className="rw-visually-hidden">
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Value</th>
            </tr>
          </thead>
          <tbody>
            {params.map((p) => (
              <ParamRow key={`${doc!.part}/${p.name}`} store={store} part={doc!.part} param={p} />
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

function ParamRow({ store, part, param }: { store: AppStore; part: string; param: PartDoc["params"][number] }) {
  const value = String(param.value);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const errorId = useId();
  const input = useRef<HTMLInputElement>(null);
  const escaped = useRef(false);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const changed = text !== null && text.trim() !== value;
  const commit = (): string | null => {
    if (!changed) {
      setText(null);
      return null;
    }
    const typed = text.trim();
    if (typed === "") {
      setError("Give a value, such as 20 mm.");
      return `${param.name} needs a value.`;
    }
    setError(null);
    void store
      .getState()
      .parts.setParam(part, param.name, typed)
      .then((why) => {
        if (!alive.current) return;
        // What was refused stays typed, beside why.
        setError(why);
        if (why === null) setText(null);
      });
    return null;
  };
  const discard = () => {
    setText(null);
    setError(null);
  };
  useDirtyField({ dirty: () => changed, commit, discard });
  return (
    <tr className="rw-params__row" data-testid="parts.param" data-param={param.name} data-invalid={error !== null ? "true" : undefined}>
      <th scope="row" className="rw-params__name" title={param.description ?? param.name}>
        {param.name}
      </th>
      <td className="rw-params__value">
        <input
          ref={input}
          className="rw-params__input"
          data-testid="parts.param.value"
          aria-label={param.name}
          aria-invalid={error !== null ? true : undefined}
          aria-describedby={error !== null ? errorId : undefined}
          title={paramHint(param)}
          value={text ?? value}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setText(e.currentTarget.value)}
          onFocus={(e) => e.currentTarget.select()}
          onBlur={() => {
            if (windowLostFocus()) return;
            if (!escaped.current) commit();
            escaped.current = false;
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") e.currentTarget.blur();
            else if (e.key === "Escape") {
              escaped.current = true;
              discard();
              e.currentTarget.blur();
            }
          }}
        />
        {error !== null && (
          <span id={errorId} className="rw-params__error" role="alert" data-testid="parts.param.error">
            <DiagnosticText text={error} />
          </span>
        )}
      </td>
    </tr>
  );
}
