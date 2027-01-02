/** The fields sizes are typed in: on a dimension, and beside what was just drawn. */
import { useEffect, useId, useRef, useState } from "react";
import { useAppState } from "../../../state/store.ts";
import { acceptField, confirm, setSize, showSize, type Deck } from "./commands.ts";
import { kindOf, measure } from "./dims.ts";
import type { Geometry } from "./geom.ts";
import type { OpenField, SketchUiState } from "./sketchUi.ts";
import { measured, sizeWords } from "./values.ts";

const names = (deck: Deck): readonly { name: string; value: string }[] => (deck.store.getState().parts.doc?.params ?? []).map((p) => ({ name: p.name, value: String(p.value) }));

/** The parameters, for the field to offer. */
function Params({ id, deck }: { id: string; deck: Deck }) {
  return (
    <datalist id={id}>
      {names(deck).map((p) => (
        <option key={p.name} value={`= ${p.name}`}>
          {p.value}
        </option>
      ))}
    </datalist>
  );
}

const canvas = (el: Element | null): HTMLElement | null => el?.closest(".rw-part-view__stage")?.querySelector("canvas") ?? null;

export function DimensionField({ deck, field, is, at }: { deck: Deck; field: OpenField; is: string; at: { x: number; y: number } | null }) {
  const { ui } = deck;
  const box = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const ids = useId();
  const saved = useAppState(deck.store, (s) => s.parts.sketch?.fields?.dimensions.find((d) => d.id === field.id));
  const driven = saved?.driven === true;
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [field.id, field.dimension]);
  useEffect(() => {
    if (field.twice) box.current?.querySelector<HTMLElement>("[data-first]")?.focus();
  }, [field.twice]);
  if (at === null) return null;
  const close = (): void => {
    const view = canvas(box.current);
    ui.set({ field: null });
    view?.focus({ preventScroll: true });
  };
  const accept = async (): Promise<void> => {
    const view = canvas(box.current);
    if (await acceptField(deck)) view?.focus({ preventScroll: true });
  };
  const only = async (): Promise<void> => {
    await showSize(deck, field.id, field.dimension, field.id === null ? field.offset : null);
    close();
  };
  return (
    <div ref={box} data-sketch-ui className="rw-sketch__field" data-testid="sketch.field" data-new={field.id === null ? "true" : undefined} style={{ left: at.x, top: at.y }} role="group" aria-label={saved?.name ?? "Size"} onKeyDown={(e) => {
      e.stopPropagation();
      if (e.key === "Escape") {
        e.preventDefault();
        close();
      }
    }}>
      {field.twice ? (
        <div className="rw-sketch__offer" data-testid="sketch.twice" role="alertdialog" aria-label="Already set">
          <p>The rest of the sketch already sets this size. It can show what it measures, {is}, without setting it.</p>
          <span>
            <button type="button" data-first className="rw-button rw-button--primary rw-button--small" data-testid="sketch.twice.driven" onClick={() => void only()}>
              Show it as driven
            </button>
            <button type="button" className="rw-button rw-button--small" data-testid="sketch.twice.drop" onClick={close}>
              Leave it out
            </button>
          </span>
        </div>
      ) : (
        <>
          <input
            ref={input}
            className="rw-sketch__input"
            data-testid="sketch.field.input"
            aria-label={`${saved?.name ?? "Size"}: a number, a number with a unit, or an expression`}
            aria-invalid={field.why !== null ? true : undefined}
            aria-describedby={field.why !== null ? `${ids}why` : undefined}
            list={`${ids}params`}
            readOnly={driven}
            spellCheck={false}
            autoComplete="off"
            size={Math.max(7, Math.min(30, field.text.length + 1))}
            value={field.text}
            onChange={(e) => ui.set({ field: { ...field, text: e.currentTarget.value, why: null } })}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                if (e.metaKey || e.ctrlKey) void confirm(deck);
                else if (driven) close();
                else void accept();
              }
            }}
          />
          <Params id={`${ids}params`} deck={deck} />
          {field.id !== null && (
            <button type="button" className="rw-sketch__drive" data-testid="sketch.field.driven" aria-pressed={driven} title={driven ? "It shows what it measures. Press to have it set the size." : "It sets the size. Press to have it only show what it measures."} onClick={() => void (driven ? accept() : only())}>
              Driven
            </button>
          )}
          {field.why !== null && (
            <p id={`${ids}why`} className="rw-sketch__why" role="alert" data-testid="sketch.field.why">
              {field.why}
            </p>
          )}
        </>
      )}
    </div>
  );
}

/** The sizes of what was just drawn. Left empty, they are not set. */
export function PlacedSizes({ deck, sizes, all, at }: { deck: Deck; sizes: NonNullable<SketchUiState["sizes"]>; all: Geometry; at: { x: number; y: number } | null }) {
  if (at === null) return null;
  return (
    <div data-sketch-ui className="rw-sketch__field rw-sketch__field--placed" data-testid="sketch.sizes" style={{ left: at.x, top: at.y }} role="group" aria-label="Sizes of what was drawn">
      {sizes.list.map((s) => (
        <PlacedField key={`${s.title} ${s.dimension.of.join()}`} deck={deck} size={s} all={all} sizes={sizes} />
      ))}
    </div>
  );
}

function PlacedField({ deck, size, all, sizes }: { deck: Deck; size: NonNullable<SketchUiState["sizes"]>["list"][number]; all: Geometry; sizes: NonNullable<SketchUiState["sizes"]> }) {
  const { ui } = deck;
  const units = useAppState(deck.store, (s) => s.ui.units);
  const [text, setText] = useState("");
  const [why, setWhy] = useState<string | null>(null);
  const [set, setSet] = useState(false);
  /** The size that is on its way, or has been set: leaving the field after Enter sets it no second time. */
  const sent = useRef<Promise<boolean> | null>(null);
  /** It was left with Escape: what stands in it is not meant, and the field loses the focus after that. */
  const dropped = useRef(false);
  const ids = useId();
  const is = measure(size.dimension, all);
  const commit = (): Promise<boolean> => {
    if (dropped.current || text.trim() === "") return Promise.resolve(true);
    sent.current ??= setSize(deck, null, size.dimension, text, null).then((got) => {
      if ("done" in got) setSet(true);
      else {
        sent.current = null;
        if ("why" in got) {
          setWhy(got.why);
          ui.set({ unfit: sizes });
        }
        // Somewhere to say so: the field of a dimension.
        else ui.set({ sizes: null, field: { id: null, dimension: size.dimension, offset: [0, 0], text: measured(is ?? 0, kindOf(size.dimension), units), why: null, twice: true } });
      }
      return "done" in got;
    });
    return sent.current;
  };
  return (
    <label className="rw-sketch__placed-size">
      <span>{size.title}</span>
      <input
        data-sketch-size
        className="rw-sketch__input"
        data-testid="sketch.size"
        data-title={size.title}
        aria-invalid={why !== null ? true : undefined}
        aria-describedby={why !== null ? `${ids}why` : undefined}
        list={`${ids}params`}
        readOnly={set}
        spellCheck={false}
        autoComplete="off"
        size={Math.max(8, Math.min(26, text.length + 1))}
        placeholder={is === null ? "" : sizeWords(is, kindOf(size.dimension), units)}
        value={text}
        onChange={(e) => {
          setText(e.currentTarget.value);
          setWhy(null);
          if (ui.get().unfit !== null) ui.set({ unfit: null });
        }}
        onBlur={() => void commit()}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") {
            e.preventDefault();
            const el = e.currentTarget;
            if (e.metaKey || e.ctrlKey) {
              void commit();
              void confirm(deck);
              return;
            }
            void commit().then((ok) => {
              if (!ok) return;
              const list = [...(el.closest("[data-testid='sketch.sizes']")?.querySelectorAll<HTMLInputElement>("[data-sketch-size]") ?? [])];
              const next = list[list.indexOf(el) + 1];
              if (next !== undefined) return next.focus();
              const view = canvas(el);
              if (ui.get().sizes === sizes) ui.set({ sizes: null });
              view?.focus({ preventScroll: true });
            });
          } else if (e.key === "Escape") {
            e.preventDefault();
            const view = canvas(e.currentTarget);
            dropped.current = true;
            ui.set({ sizes: null });
            view?.focus({ preventScroll: true });
          }
        }}
      />
      <Params id={`${ids}params`} deck={deck} />
      {why !== null && (
        <p id={`${ids}why`} className="rw-sketch__why" role="alert" data-testid="sketch.size.why">
          {why}
        </p>
      )}
    </label>
  );
}
