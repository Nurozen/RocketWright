/**
 * The open part's parameters, in a table under its features: each value is
 * typed over in place, and one is added in a row of its own. A placement in
 * the rocket can have other values: they get a column of their own after the
 * value, in each row and the head.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type RefObject } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { useDirtyField, windowLostFocus } from "../../state/dirtyFields.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { useScrollCue } from "../../ui/scrollCue.ts";
import { quantity } from "./featureForm.ts";
import { paramHint, partIdFor, type PartDoc } from "./model.ts";
import { withParams } from "./paramNames.ts";

export function Parameters({ store, doc }: { store: AppStore; doc: PartDoc | null }) {
  const params = doc?.params ?? [];
  const names = params.map((p) => p.name);
  const box = useRef<HTMLElement>(null);
  const plus = useRef<HTMLButtonElement>(null);
  const [adding, setAdding] = useState(false);
  useScrollCue(box);
  useEffect(() => setAdding(false), [doc?.part]);
  return (
    <section ref={box} className="rw-rail__nav rw-parts-rail__params" aria-label="Parameters" data-testid="parts.params">
      <div className="rw-rail__nav-head">
        <h2 className="rw-section-title">Parameters</h2>
        {doc !== null && (
          <button ref={plus} type="button" className="rw-icon-button rw-params__add" data-testid="parts.params.add" aria-label="Add a parameter" title="Add a parameter" aria-expanded={adding} onClick={() => setAdding(!adding)}>
            <Icon name="plus" size={16} />
          </button>
        )}
      </div>
      {doc !== null && adding && (
        <NewParam
          store={store}
          part={doc.part}
          names={names}
          onClose={() => {
            setAdding(false);
            plus.current?.focus();
          }}
        />
      )}
      {doc !== null && params.length === 0 ? (
        !adding && <p className="rw-rail__empty">No parameters. A size worth changing later can be given a name.</p>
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
              <ParamRow key={`${doc!.part}/${p.name}`} store={store} part={doc!.part} param={p} names={names} />
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

const KINDS = [
  { value: "length", label: "Length", dim: "length", sample: "20 mm" },
  { value: "angle", label: "Angle", dim: "angle", sample: "45 deg" },
  { value: "count", label: "Count", dim: "dimensionless", sample: "4" },
  { value: "ratio", label: "Ratio", dim: "dimensionless", sample: "0.5" },
] as const;

/** False once the row is gone. */
function useAlive(): RefObject<boolean> {
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  return alive;
}

function NewParam({ store, part, names, onClose }: { store: AppStore; part: string; names: readonly string[]; onClose: () => void }) {
  const units = useAppState(store, (s) => s.ui.units);
  const busy = useAppState(store, (s) => s.parts.busy);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [kind, setKind] = useState<(typeof KINDS)[number]["value"]>("length");
  const [error, setError] = useState<string | null>(null);
  const form = useRef<HTMLFormElement>(null);
  const errorId = useId();
  const alive = useAlive();
  const k = KINDS.find((x) => x.value === kind)!;
  useEffect(() => {
    form.current?.querySelector("input")?.focus({ preventScroll: true });
    form.current?.scrollIntoView?.({ block: "nearest" });
  }, []);
  const add = (): string | null => {
    const not = (why: string): string => {
      setError(why);
      return why;
    };
    if (name.trim() === "") return not("Give it a name, such as wall_height.");
    // "Wall height" is wall_height where it is used.
    const own = partIdFor(name, []);
    if (names.includes(own)) return not(`There is a parameter ${own} already.`);
    const said = quantity(withParams(value.trim(), names), k.dim, units);
    if (said === null) return not(`Give a value, such as ${k.sample}, or an expression that starts with =.`);
    setError(null);
    void store
      .getState()
      .parts.addParam(part, own, said, kind)
      .then((why) => (!alive.current ? (why === null ? undefined : store.getState().parts.sayNotTaken(part, `${own} was not added`, why)) : why === null ? onClose() : setError(why)));
    return null;
  };
  // Half of one is nothing to save: leaving the page asks.
  useDirtyField({ dirty: () => name.trim() !== "" || value.trim() !== "", commit: add, discard: onClose });
  const field = (label: string, text: string, sample: string, put: (v: string) => void) => (
    <input
      className="rw-params__input rw-params__box"
      aria-label={label}
      aria-invalid={error !== null ? true : undefined}
      aria-describedby={error !== null ? errorId : undefined}
      placeholder={sample}
      value={text}
      spellCheck={false}
      autoComplete="off"
      onChange={(e) => {
        setError(null);
        put(e.currentTarget.value);
      }}
    />
  );
  return (
    <form
      ref={form}
      className="rw-params__new"
      data-testid="parts.params.new"
      aria-label="New parameter"
      noValidate
      onSubmit={(e: FormEvent) => {
        e.preventDefault();
        if (!busy) add();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }}
    >
      {field("Name of the new parameter", name, "Name", setName)}
      {field("Value of the new parameter", value, k.sample, setValue)}
      <span className="rw-select rw-select--native">
        <select aria-label="What it measures" value={kind} onChange={(e) => setKind(e.currentTarget.value as typeof kind)}>
          {KINDS.map((x) => (
            <option key={x.value} value={x.value}>
              {x.label}
            </option>
          ))}
        </select>
        <Icon name="chevron-down" size={14} />
      </span>
      <button type="submit" className="rw-button rw-button--primary rw-button--small" data-testid="parts.params.new.add" aria-disabled={busy ? true : undefined}>
        Add
      </button>
      {error !== null && (
        <span id={errorId} className="rw-params__error" role="alert" data-testid="parts.params.new.error">
          <DiagnosticText text={error} />
        </span>
      )}
    </form>
  );
}

/** "20 mm" as a field and its unit; anything else (an expression, a count) as it is written. */
export function splitValue(value: string): { number: string; unit: string } {
  const m = /^(-?[\d.]+)\s*([a-z°%²³/]+)$/i.exec(value);
  return m === null ? { number: value, unit: "" } : { number: m[1]!, unit: m[2]! };
}

function ParamRow({ store, part, param, names }: { store: AppStore; part: string; param: PartDoc["params"][number]; names: readonly string[] }) {
  const value = String(param.value);
  const { number, unit } = splitValue(value);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const errorId = useId();
  const input = useRef<HTMLInputElement>(null);
  const escaped = useRef(false);
  const alive = useAlive();
  /** What was typed; a bare number is in the unit beside it. */
  const typed = text === null ? value : unit !== "" && /^-?[\d.]+$/.test(text.trim()) ? `${text.trim()} ${unit}` : withParams(text.trim(), names);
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
        // The row is gone, with what was typed in it: it is said over the view instead.
        if (!alive.current) return why === null ? undefined : store.getState().parts.sayNotTaken(part, `${param.name} was not set to ${typed}`, why);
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
  const drop = (): void => {
    setError(null);
    void store
      .getState()
      .parts.deleteParam(part, param.name)
      .then((why) => (alive.current ? setError(why) : why === null ? undefined : store.getState().parts.sayNotTaken(part, `${param.name} was not deleted`, why)));
  };
  useDirtyField({ dirty: () => changed, commit, discard });
  return (
    <tr className="rw-params__row" data-testid="parts.param" data-param={param.name} data-invalid={error !== null ? "true" : undefined}>
      <th scope="row" className="rw-params__name" title={param.description ?? param.name}>
        <span className="rw-params__label">{param.name}</span>
        <button type="button" className="rw-params__drop" data-testid="parts.param.delete" aria-label={`Delete ${param.name}`} title="Delete this parameter" onClick={drop}>
          <Icon name="close" size={12} />
        </button>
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
