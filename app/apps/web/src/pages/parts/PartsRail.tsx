/**
 * The Parts page's half of the left rail: the dialog of the feature being
 * made or changed, the open part's features, and its parameters. In a
 * narrow window they fold to a strip of icons, so the part keeps its room.
 */
import { useEffect, useId, useRef, useState } from "react";
import { useDirtyField, windowLostFocus } from "../../state/dirtyFields.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { useScrollCue } from "../../ui/scrollCue.ts";
import { FeatureDialog } from "./FeatureDialog.tsx";
import { FeatureList } from "./FeatureList.tsx";
import { paramHint, type PartDoc } from "./model.ts";
import { useNarrow, usePartsUi, type PartsUi } from "./partsUi.ts";

export function PartsRail({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const list = useAppState(store, (s) => s.parts.list);
  const open = useAppState(store, (s) => s.parts.open);
  const read = useAppState(store, (s) => s.parts.doc);
  const doc = read?.part === open ? read : null;
  const narrow = useNarrow();
  const dialog = useAppState(store, (s) => s.parts.dialog);
  const { folded: chosen } = usePartsUi(ui);
  // A dialog has no room in the strip of icons.
  const folded = dialog === null && (chosen ?? narrow);
  if (list === null || list.length === 0) return <div className="rw-parts-rail" data-testid="parts.rail" data-folded="false" />;
  return (
    <div className="rw-parts-rail" data-testid="parts.rail" data-folded={folded ? "true" : "false"}>
      {dialog !== null && doc !== null && <FeatureDialog key={`${dialog.kind} ${dialog.feature}`} store={store} ui={ui} dialog={dialog} doc={doc} />}
      <FeatureList store={store} ui={ui} doc={doc} folded={folded} onFold={(f) => ui.fold(f)} />
      {!folded && dialog === null && <Parameters store={store} doc={doc} />}
    </div>
  );
}

/**
 * The part's own values. A placement in the rocket can have others: they get a
 * column of their own after the value, in each row and the head.
 */
function Parameters({ store, doc }: { store: AppStore; doc: PartDoc | null }) {
  const params = doc?.params ?? [];
  const box = useRef<HTMLElement>(null);
  useScrollCue(box);
  return (
    <section ref={box} className="rw-rail__nav rw-parts-rail__params" aria-label="Parameters" data-testid="parts.params">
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

/** "20 mm" as a field and its unit; anything else (an expression, a count) as it is written. */
export function splitValue(value: string): { number: string; unit: string } {
  const m = /^(-?[\d.]+)\s*([a-z°%²³/]+)$/i.exec(value);
  return m === null ? { number: value, unit: "" } : { number: m[1]!, unit: m[2]! };
}

function ParamRow({ store, part, param }: { store: AppStore; part: string; param: PartDoc["params"][number] }) {
  const value = String(param.value);
  const { number, unit } = splitValue(value);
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
  /** What was typed; a bare number is in the unit beside it. */
  const typed = text === null ? value : unit !== "" && /^-?[\d.]+$/.test(text.trim()) ? `${text.trim()} ${unit}` : text.trim();
  const changed = text !== null && typed !== value;
  const commit = (): string | null => {
    if (!changed) {
      setText(null);
      return null;
    }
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
        <span className="rw-params__box">
          <input
            ref={input}
            className="rw-params__input"
            data-testid="parts.param.value"
            aria-label={param.name}
            aria-invalid={error !== null ? true : undefined}
            aria-describedby={error !== null ? errorId : undefined}
            title={paramHint(param)}
            value={text ?? number}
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
          {unit !== "" && (text === null || typed !== text.trim()) && <span className="rw-params__unit">{unit}</span>}
        </span>
        {error !== null && (
          <span id={errorId} className="rw-params__error" role="alert" data-testid="parts.param.error">
            <DiagnosticText text={error} />
          </span>
        )}
      </td>
    </tr>
  );
}
