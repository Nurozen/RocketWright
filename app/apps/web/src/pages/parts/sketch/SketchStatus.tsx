/** What is always said of the open sketch: how free it is, what its colours mean, and what is wrong with it. */
import { useState } from "react";
import { Icon } from "../../../shell/Icon.tsx";
import { DiagnosticText } from "../../../ui/DiagnosticText.tsx";
import type { SketchMode } from "../../../state/types.ts";
import { sentence } from "../featureText.ts";
import { remove, type Deck } from "./commands.ts";
import { constraintWords, outlineWords, thingWords } from "./constrain.ts";
import { standing, type SketchFields } from "./model.ts";
import { useSketchUi } from "./sketchUi.ts";

/** What a constraint or a dimension is called in a list. */
function ruleWords(fields: SketchFields, id: string): string {
  const c = fields.constraints.find((x) => x.id === id);
  if (c !== undefined) return constraintWords(fields, c);
  const d = fields.dimensions.find((x) => x.id === id);
  if (d === undefined) return id;
  const value = d.value?.replace(/^=\s*/, "").replaceAll("params.", "");
  return `${d.name ?? `${d.type.charAt(0).toUpperCase()}${d.type.slice(1)}`}${value === undefined ? "" : ` ${value}`} · ${d.of.map((x) => thingWords(fields, x)).join(" and ")}`;
}

/** Why there is no solution, where no constraint is to blame by name: the session's sentence, with what is on the sheet called what it is called here. */
export function unsolvedWords(fields: SketchFields, message: string): string {
  const rules = new Set([...fields.constraints, ...fields.dimensions].map((x) => x.id));
  const things = new Set(fields.entities.map((e) => e.id));
  return sentence(message.replace(/`([^`]*)`/g, (_, id: string) => (rules.has(id) ? ruleWords(fields, id) : things.has(id) ? thingWords(fields, id).toLowerCase() : id)));
}

/** Why a projected curve is not on the sheet, and what was put on it, which waits for it. */
export function unseenWords(fields: SketchFields, id: string, why: string): string {
  const on = [...fields.constraints, ...fields.dimensions].filter((x) => x.of.some((o) => o.split(".")[0] === id)).length;
  return `${sentence(why.replace(/^.*? cannot be projected: /, ""))}${on === 0 ? "" : ` ${on === 1 ? "1 constraint or size on it does" : `${on} constraints and sizes on it do`} not count.`}`;
}

const FAULTS: Readonly<Record<string, readonly [one: string, many: string]>> = { open: ["outline is open", "outlines are open"], crossing: ["outline crosses itself", "outlines cross themselves"], empty: ["outline encloses nothing", "outlines enclose nothing"] };

/** "1 outline is open, 2 outlines cross themselves": nothing a feature can fill. */
export function faultWords(faults: readonly { what: string }[]): string {
  return Object.entries(FAULTS)
    .flatMap(([what, [one, many]]) => {
      const n = faults.filter((f) => f.what === what).length;
      return n === 0 ? [] : [`${n} ${n === 1 ? one : many}`];
    })
    .join(", ");
}

export function SketchStatus({ deck, sketch, hint }: { deck: Deck; sketch: SketchMode & { fields: SketchFields }; hint: string }) {
  const { ui, store } = deck;
  const { picks, marks, faults: shown } = useSketchUi(ui);
  const [folded, setFolded] = useState(false);
  const { fields, solved } = sketch;
  const { conflicts } = standing(fields, solved);
  const twice = solved?.status === "over" ? Object.entries(solved.rules ?? {}).flatMap(([id, r]) => (r === "redundant" ? [id] : [])) : [];
  const faults = solved?.regions?.faults ?? [];
  const failed = solved?.status === "conflict" || solved?.status === "failed";
  const unseen = Object.entries(solved?.unseen ?? {}).flatMap(([id, why]) => (why !== undefined && fields.entities.some((e) => e.id === id) ? [[id, why] as const] : []));
  const rows = conflicts.length > 0 ? conflicts : twice;
  return (
    <>
      <div className="rw-sketch__said">
        {sketch.error !== null && (
          <p className="rw-sketch__note" data-tone="danger" role="alert" data-testid="sketch.error">
            <Icon name="alert" size={18} />
            <span><DiagnosticText text={sketch.error.text} /></span>
          </p>
        )}
        {failed && conflicts.length === 0 && solved.message != null && (
          <p className="rw-sketch__note" data-tone="danger" role="alert" data-testid="sketch.unsolved">
            <Icon name="alert" size={18} />
            <span><DiagnosticText text={unsolvedWords(fields, solved.message)} /></span>
          </p>
        )}
        {sketch.notes.map((n) => (
          <p key={n} className="rw-sketch__note" role="status" data-testid="sketch.note">
            <Icon name="info" size={18} />
            <span><DiagnosticText text={n} /></span>
          </p>
        ))}
        {sketch.apart !== null && (
          <p className="rw-sketch__note" role="status" data-testid="sketch.apart">
            <Icon name="info" size={18} />
            <span>The part is not shown behind this sketch. <DiagnosticText text={sketch.apart} /></span>
          </p>
        )}
        {hint !== "" && (
          <p className="rw-sketch__hint" data-testid="sketch.hint" role="status">
            {hint}
          </p>
        )}
      </div>
      <div className="rw-sketch__legend" data-sketch-ui data-testid="sketch.legend">
        <ul aria-label="Colours">
          <li data-state="full">Fully constrained</li>
          <li data-state="under">Under-constrained</li>
          {conflicts.length > 0 && <li data-state="conflict">In conflict</li>}
        </ul>
        <button type="button" role="switch" className="rw-switch" data-testid="sketch.marks" aria-checked={marks} onClick={() => ui.set({ marks: !marks })}>
          <span className="rw-switch__track" aria-hidden>
            <span className="rw-switch__thumb" />
          </span>
          Show constraints
        </button>
      </div>
      <div className="rw-sketch__pills" data-sketch-ui>
        <p className="rw-sketch__pill" data-testid="sketch.freedom" data-freedom={solved?.freedom} data-status={solved?.status ?? "none"} role="status">
          {failed || solved === null ? "Degrees of freedom: –" : `Degrees of freedom: ${solved.freedom}`}
          {(sketch.asking || sketch.working) && <Icon name="spinner" size={14} className="rw-spin" label="Solving" />}
        </p>
        {faults.length > 0 && !failed && (
          <button type="button" className="rw-sketch__pill" data-testid="sketch.faults" aria-pressed={shown} title={faults.map((f) => sentence(outlineWords(fields, f.what, f.curves))).join("\n")} onClick={() => ui.set({ faults: !shown })}>
            <Icon name="alert" size={14} />
            {faultWords(faults)}
          </button>
        )}
      </div>
      <div className="rw-sketch__lists">
      {unseen.length > 0 && (
        <section className="rw-sketch__conflicts" data-sketch-ui data-tone="danger" data-testid="sketch.unseen" aria-label="Cannot be projected">
          <p className="rw-sketch__conflicts-head">
            <Icon name="alert" size={18} />
            {unseen.length === 1 ? "This one cannot be projected" : `These ${unseen.length} cannot be projected`}
          </p>
          <ul>
            {unseen.map(([id, why]) => (
              <li key={id} data-picked={picks.includes(id) ? "true" : undefined}>
                <button type="button" data-testid="sketch.unseen.item" data-id={id} aria-pressed={picks.includes(id)} onClick={() => ui.set({ picks: picks.includes(id) ? [] : [id] })}>
                  {thingWords(fields, id)}
                  <small><DiagnosticText text={unseenWords(fields, id, why)} /></small>
                </button>
                <button type="button" className="rw-icon-button" data-testid="sketch.unseen.remove" aria-label={`Delete ${thingWords(fields, id)}`} title="Delete it" onClick={() => remove(deck, [id])}>
                  <Icon name="trash" size={14} />
                </button>
              </li>
            ))}
          </ul>
          <p className="rw-sketch__conflicts-foot">The part does not build with {unseen.length === 1 ? "it" : "them"}. Delete {unseen.length === 1 ? "it" : "them"}, or project something else in {unseen.length === 1 ? "its" : "their"} place.</p>
        </section>
      )}
      {rows.length > 0 && (
        <section className="rw-sketch__conflicts" data-sketch-ui data-tone={conflicts.length > 0 ? "danger" : "info"} data-testid="sketch.conflicts" aria-label={conflicts.length > 0 ? "Conflicts" : "Said twice"}>
          <button type="button" className="rw-sketch__conflicts-head" aria-expanded={!folded} onClick={() => setFolded(!folded)}>
            <Icon name="alert" size={18} />
            {conflicts.length > 0 ? conflicts.length === 1 ? "This one cannot hold" : `These ${conflicts.length} cannot all hold` : rows.length === 1 ? "This one adds nothing" : `These ${rows.length} say what already holds`}
            <Icon name={folded ? "chevron-up" : "chevron-down"} size={14} />
          </button>
          {!folded && (
            <ul>
              {rows.map((id) => (
                <li key={id} data-picked={picks.includes(id) ? "true" : undefined}>
                  <button type="button" data-testid="sketch.conflict" data-id={id} aria-pressed={picks.includes(id)} onClick={() => ui.set({ picks: picks.includes(id) ? [] : [id] })}>
                    {ruleWords(fields, id)}
                  </button>
                  <button type="button" className="rw-icon-button" data-testid="sketch.conflict.remove" aria-label={`Delete ${ruleWords(fields, id)}`} title="Delete it" onClick={() => remove(deck, [id])}>
                    <Icon name="trash" size={14} />
                  </button>
                </li>
              ))}
            </ul>
          )}
          {!folded && conflicts.length > 0 && sketch.past.length > 0 && (
            <button type="button" className="rw-part-link" data-testid="sketch.conflict.undo" onClick={() => store.getState().parts.undoDraw()}>
              Undo the last change
            </button>
          )}
        </section>
      )}
      </div>
    </>
  );
}
