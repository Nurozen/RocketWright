/** What a tool of the worker's still wants: the things it is for, and its sizes. */
import { useEffect, useId, useRef } from "react";
import { Icon } from "../../../shell/Icon.tsx";
import type { SketchMode } from "../../../state/types.ts";
import { applyForm, takeTool, type Deck } from "./commands.ts";
import { thingWords } from "./constrain.ts";
import type { Geometry } from "./geom.ts";
import type { SketchFields } from "./model.ts";
import { useSketchUi } from "./sketchUi.ts";
import { FORMS, TOOLS, twoCurves } from "./tools.ts";

/** Back to the drawing, where the next thing is picked and the tools have their keys. */
const toView = (el: Element): void => el.closest(".rw-part-view__stage")?.querySelector("canvas")?.focus({ preventScroll: true });

export function ToolPanel({ deck, sketch, all }: { deck: Deck; sketch: SketchMode & { fields: SketchFields }; all: Geometry }) {
  const { ui } = deck;
  const { tool, form } = useSketchUi(ui);
  const spec = FORMS[tool];
  const ids = useId();
  const box = useRef<HTMLFormElement>(null);
  const why = form?.why ?? null;
  useEffect(() => {
    if (why !== null) box.current?.querySelector<HTMLElement>("[data-testid='sketch.form.why']")?.scrollIntoView?.({ block: "nearest" });
  }, [why]);
  if (form === null || spec === undefined) return null;
  const { fields } = sketch;
  const enough = spec.roles.every((r) => form.picks[r.key].length >= r.min) && (!(tool === "fillet" || tool === "chamfer") || twoCurves(fields, all, form.picks.of) !== null);
  const put = (key: string, value: string | boolean): void => ui.set({ form: { ...form, why: null, values: { ...form.values, [key]: value } } });
  return (
    <form
      ref={box}
      className="rw-sketch__form"
      data-sketch-ui
      data-sketch-form
      data-testid="sketch.form"
      data-tool={tool}
      aria-label={TOOLS[tool]!.title}
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        toView(e.currentTarget);
        void applyForm(deck);
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        e.preventDefault();
        e.stopPropagation();
        toView(e.currentTarget);
        takeTool(deck, "select");
      }}
    >
      <h3>
        <Icon name={TOOLS[tool]!.icon} size={18} />
        {TOOLS[tool]!.title}
      </h3>
      {spec.roles.map((r) => {
        const held = form.picks[r.key];
        return (
          <div key={r.key} className="rw-sketch__role" data-active={form.active === r.key ? "true" : undefined}>
            <button type="button" className="rw-feature-refs__head" data-testid={`sketch.form.${r.key}`} aria-pressed={form.active === r.key} onClick={() => ui.set({ form: { ...form, active: r.key } })}>
              {r.title}
              {held.length > 1 && ` · ${held.length} picked`}
            </button>
            <ul>
              {held.length === 0 && <li className="rw-feature-refs__hint">{form.active === r.key ? "Pick it in the sketch" : "Still to be picked"}</li>}
              {held.map((id) => (
                <li key={id} className="rw-feature-refs__item" data-testid="sketch.form.pick">
                  <span className="rw-feature-refs__words">{thingWords(fields, id)}</span>
                  <button type="button" className="rw-feature-refs__drop" aria-label={`Remove ${thingWords(fields, id)}`} onClick={() => ui.set({ form: { ...form, why: null, picks: { ...form.picks, [r.key]: held.filter((x) => x !== id) } } })}>
                    <Icon name="close" size={14} />
                  </button>
                </li>
              ))}
            </ul>
          </div>
        );
      })}
      {spec.fields.map((f) =>
        f.type === "flag" ? (
          <label key={f.key} className="rw-feature-field__flag">
            <input type="checkbox" data-testid={`sketch.form.${f.key}`} checked={form.values[f.key] === true} onChange={(e) => put(f.key, e.currentTarget.checked)} />
            {f.title}
          </label>
        ) : (
          <label key={f.key} className="rw-feature-field__row">
            <span className="rw-feature-field__label">{f.title}</span>
            <span className="rw-feature-field__size">
              <input className="rw-feature-field__input" data-testid={`sketch.form.${f.key}`} aria-describedby={why === null ? undefined : `${ids}why`} spellCheck={false} autoComplete="off" value={String(form.values[f.key] ?? "")} onFocus={(e) => e.currentTarget.select()} onChange={(e) => put(f.key, e.currentTarget.value)} />
            </span>
          </label>
        ),
      )}
      {why !== null && (
        <p id={`${ids}why`} className="rw-sketch__why" role="alert" data-testid="sketch.form.why">
          {why}
        </p>
      )}
      <button type="submit" className="rw-button rw-button--primary rw-button--small" data-testid="sketch.form.apply" disabled={!enough || sketch.working || sketch.stale}>
        {sketch.working && <Icon name="spinner" size={14} className="rw-spin" />}
        {sketch.working ? "Working it out" : "Apply"}
      </button>
    </form>
  );
}
