/**
 * The dialog of a feature, docked in the rail over the feature list. Its
 * fields come from the kind's own definition (`featureForm.ts`); what it holds
 * is tried in the view as it changes, and is written only by the tick.
 */
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { bodyName } from "./BodiesDialog.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import type { FeatureDialog as Dialog } from "../../state/types.ts";
import { displayUnit, parseLiteral, toSource } from "../../ui/fields/units.ts";
import { useScrollCue } from "../../ui/scrollCue.ts";
import { overlayOpen } from "../assembly/partOps.ts";
import { formProblems, isRequired, refKey, refsOf, refTarget, shownFields, shownNumber, type Choice, type FormField, type Ref } from "./featureForm.ts";
import { beyondReach } from "../../state/slices/partFeatures.ts";
import { byAgent, stepsOn } from "./coedit.ts";
import { explain, fixed, ROLL_PAST, tightText, offerText, type Fix } from "./featureText.ts";
import { kindIcon, type PartDoc } from "./model.ts";
import { inUnits } from "./partUnits.ts";
import { usePartsUi, type PartsUi } from "./partsUi.ts";
import { refOptions, refWords, type RefContext } from "./refWords.ts";

const NOUN: Record<string, [string, string]> = { face: ["face", "faces"], edge: ["edge", "edges"], vertex: ["corner", "corners"], body: ["body", "bodies"], feature: ["feature", "features"], sketch_curve: ["drawn curve", "drawn curves"], sketch_point: ["drawn point", "drawn points"] };
const PICKABLE = new Set(["face", "edge", "vertex", "body", "sketch_curve", "sketch_point"]);

/** "edges or faces", of what can be clicked on for a field. */
function pickNoun(takes: readonly string[], many: boolean): string | null {
  const nouns = takes.flatMap((k) => (NOUN[k] === undefined ? [] : [NOUN[k][many ? 1 : 0]]));
  if (nouns.length === 0) return null;
  const list = nouns.length === 1 ? nouns[0]! : `${nouns.slice(0, -1).join(", ")} or ${nouns.at(-1)!}`;
  return many ? list : `${/^[aeiou]/.test(list) ? "an" : "a"} ${list}`;
}

/** The step of a size's arrows: finer for a small one. */
function stepOf(n: number, dim: string, unit: { step?: number; per: number }): number {
  if (dim === "dimensionless") return 1;
  if (dim !== "length") return unit.step ?? 5;
  const mm = Math.abs(n) * (1000 / unit.per);
  const step = mm >= 10 ? 1 : mm > 1 ? 0.5 : 0.1;
  return step * (unit.per / 1000);
}

export function FeatureDialog({ store, ui, dialog, doc }: { store: AppStore; ui: PartsUi; dialog: Dialog; doc: PartDoc }) {
  const units = useAppState(store, (s) => s.ui.units);
  const busy = useAppState(store, (s) => s.parts.busy);
  const parts = useAppState(store, (s) => s.parts.list);
  const bodies = useAppState(store, (s) => s.parts.bodies);
  const bar = useAppState(store, (s) => s.parts.bar);
  const components = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const { naming } = usePartsUi(ui);
  const root = useRef<HTMLElement>(null);
  const body = useRef<HTMLDivElement>(null);
  useScrollCue(body);
  const titleId = useId();
  const actions = () => store.getState().parts;
  const { form, values, said, wrong, refused } = dialog;
  const problems = formProblems(form, values, units);
  const missing = Object.keys(problems).length > 0;
  const doing = busy ? "Saving it" : dialog.asking && !missing ? "Building it" : null;
  const long = useLong(doing);

  const at = dialog.feature === null ? (bar === null ? doc.features.length : doc.features.findIndex((f) => f.id === bar) + 1) : doc.features.findIndex((f) => f.id === dialog.feature);
  const context: RefContext = {
    doc,
    above: doc.features.slice(0, at),
    bodies: (dialog.base?.meshes ?? []).map((m) => m.body),
    components: (components ?? []).map((c) => ({ id: c.id, name: c.name })),
    // An imported body is named as another part is, by its id.
    parts: [...(parts ?? []).map((p) => ({ id: p.id, name: p.name })), ...bodies.map((b) => ({ id: b.id, name: `${bodyName(b.id)} (STEP)` }))],
    naming,
  };
  // A field still to be filled says so once the person has tried to finish, or has typed something that will not do.
  const complaint = (f: FormField): string | null => wrong[f.key] ?? (problems[f.key] !== undefined && (dialog.pressed === true || (f.type === "quantity" && String(values[f.key] ?? "").trim() !== "")) ? problems[f.key]! : null);

  // The first field that is typed into has the focus, so a size can be typed at once.
  useEffect(() => {
    const el = root.current;
    (el?.querySelector<HTMLElement>(".rw-feature-field__input") ?? el)?.focus({ preventScroll: true });
    // A size that is there is replaced by typing.
    if (el?.contains(document.activeElement) === true && document.activeElement instanceof HTMLInputElement) document.activeElement.select();
  }, [dialog.kind, dialog.feature]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.defaultPrevented || e.isComposing || (e.key !== "Enter" && e.key !== "Escape") || overlayOpen(document)) return;
      const el = e.target instanceof Element ? e.target : null;
      const inside = root.current?.contains(el) === true;
      // Another field, the chat's for one, keeps its own keys; so does a button that Enter presses.
      if (!inside && el?.closest('input, textarea, select, [contenteditable="true"]') != null) return;
      if (e.key === "Enter" && el?.closest("button, a, select, summary, [role='option'], [role^='menuitem']") != null) return;
      e.preventDefault();
      if (e.key === "Escape") store.getState().parts.closeDialog();
      else void store.getState().parts.acceptDialog();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [store]);

  // Beside the size that will do, where there is one.
  const atField = said?.fix != null && shownFields(form, values).some((f) => f.key === said.fix!.field);
  const near = (point: readonly [number, number, number]): string | null => {
    const edge = naming?.edgeAt(point) ?? null;
    if (edge === null) return null;
    // As the dialog's own list calls it.
    const held = form.fields.flatMap((f) => (f.type === "refs" ? refsOf(values[f.key]) : [])).find((r) => refKey(r) === `edge ${edge}`);
    return inUnits(refWords(held ?? { edge }, context), units);
  };
  const held = new Set(form.fields.flatMap((f) => (f.type === "refs" ? refsOf(values[f.key]).map(refKey) : [])));
  const tight = (point: readonly [number, number, number], builds: string) => tightText(naming?.tightAt(point) ?? null, (parseLiteral(builds) ?? 0) * 1000, (edge) => held.has(`edge ${edge}`), units);
  const told = said === null || said.message == null ? null : explain({ ...said, lost: said.lost }, { fields: values, title: (key) => form.fields.find((f) => f.key === key)?.title ?? key, near, tight }, doc);
  const text = (atField ? told?.short : undefined) ?? told?.text ?? said?.text ?? "";
  // What was said of the last size is no word on the one that is being built.
  const why = said === null || (long !== null && dialog.asking) ? null : <Why text={text} fix={atField ? said.fix : null} past={said.past === true && form.fields.some((f) => f.key === "overflow")} use={(values) => actions().setFields(values)} />;
  const lost = new Set((said?.lost ?? []).map((l) => `${l.kind} ${l.name}`));
  const { stale } = dialog;
  const ready = !missing && said === null && Object.keys(wrong).length === 0;
  const saving = dialog.saving === true;
  const state = stale ? "stale" : dialog.asking ? "trying" : missing ? "incomplete" : ready ? "ready" : "failed";
  // Pressed all the same it says what is missing, or offers to write it with the error.
  const unable = state === "incomplete" ? "Something is still to be given" : state === "failed" ? "It does not build as it is" : null;
  return (
    <section
      ref={root}
      className="rw-feature-dialog"
      role="group"
      aria-labelledby={titleId}
      tabIndex={-1}
      data-testid="parts.dialog"
      data-kind={dialog.kind}
      data-feature={dialog.feature ?? undefined}
      data-state={state}
      data-saving={saving ? "true" : undefined}
      aria-busy={saving ? true : undefined}
    >
      <header className="rw-feature-dialog__head">
        <Icon name={kindIcon(dialog.kind)} size={20} />
        <h2 id={titleId} className="rw-feature-dialog__title" title={form.help}>
          {dialog.name}
        </h2>
        <button type="button" className="rw-icon-button rw-feature-dialog__cancel" data-testid="parts.dialog.cancel" aria-label="Cancel" title={saving ? "It is being saved" : "Cancel (Escape)"} aria-disabled={saving ? true : undefined} onClick={() => actions().closeDialog()}>
          <Icon name="close" size={16} />
        </button>
        <button type="button" className="rw-feature-dialog__accept" data-testid="parts.dialog.accept" aria-label={unable === null ? "Accept" : `Accept. ${unable}`} title={unable === null ? "Accept (Enter)" : `Cannot be applied yet. ${unable}`} aria-disabled={busy || stale ? true : undefined} onClick={() => void actions().acceptDialog()}>
          <Icon name={busy ? "spinner" : "check"} size={18} className={busy ? "rw-spin" : undefined} />
        </button>
      </header>
      {stale && <Stale store={store} dialog={dialog} doc={doc} />}
      <div ref={body} className="rw-feature-dialog__body">
        {shownFields(form, values).map((f) => (
          <Field key={f.key} store={store} field={f} value={values[f.key]} context={context} active={dialog.active === f.key} required={isRequired(form, values, f.key)} complaint={complaint(f)} lost={lost} missing={said?.lost ?? []}>
            {said?.fix?.field === f.key ? why : null}
          </Field>
        ))}
        {form.beyond.length > 0 && dialog.kind === "sketch" && <p className="rw-feature-dialog__note">What is drawn in it stays as it is. Double-click the sketch in the list to draw.</p>}
        {!atField && why}
        {refused !== null && refused.force && (
          <div className="rw-feature-dialog__said" role="alert" data-testid="parts.dialog.refused">
            {refused.would.length > 0 ? <Icon name="alert" size={18} /> : null}
            <div>
              {refused.would.length > 0 && (
                <>
                  <p>It would leave {refused.would.length === 1 ? "a later feature" : `${refused.would.length} later features`} broken.</p>
                  {refused.would.map((w) => (
                    <p key={w}>{w}</p>
                  ))}
                </>
              )}
              <button type="button" className="rw-part-link" data-testid="parts.dialog.force" onClick={() => void actions().acceptDialog(true)}>
                Apply it with the {refused.would.length > 1 ? "errors" : "error"}
              </button>
            </div>
          </div>
        )}
      </div>
      {doing !== null && long !== null && <Slow what={doing} now={long} />}
      <footer className="rw-feature-dialog__foot">
        {/* Shown while the fields above it go on out of sight (parts.css). */}
        <button type="button" className="rw-feature-dialog__more" data-testid="parts.dialog.more" onClick={() => body.current !== null && (body.current.scrollTop = body.current.scrollHeight)}>
          <Icon name="chevron-down" size={14} />
          More below
        </button>
        <button type="button" role="switch" className="rw-switch" data-testid="parts.dialog.preview" aria-checked={dialog.preview} disabled={stale} onClick={() => actions().setPreview(!dialog.preview)}>
          Preview
          {dialog.asking && !missing && <Icon name="spinner" size={14} className="rw-spin" label="Trying it" />}
          <span className="rw-switch__track" aria-hidden>
            <span className="rw-switch__thumb" />
          </span>
        </button>
      </footer>
    </section>
  );
}

/** Whole seconds that `what` has gone on, from the first it is worth saying; null before. */
const LONG_S = 3;
function useLong(what: string | null): number | null {
  const [now, setNow] = useState(0);
  useEffect(() => {
    if (what === null) return;
    const from = Date.now();
    const timer = setInterval(() => setNow(Math.floor((Date.now() - from) / 1000)), 500);
    return () => {
      clearInterval(timer);
      setNow(0);
    };
  }, [what]);
  return what === null || now < LONG_S ? null : now;
}

function Slow({ what, now }: { what: string; now: number }) {
  return (
    <div className="rw-feature-dialog__slow" role="status" data-testid="parts.dialog.slow">
      <Icon name="spinner" size={16} className="rw-spin" />
      <p>
        {what}: <span aria-hidden>{now} s so far. </span>A long thread can take a minute or more.
        {what === "Building it" && " You can go on: what you change is tried next."}
      </p>
    </div>
  );
}

/** The part became another while the dialog was open. What is in the dialog stays until the person says. */
function Stale({ store, dialog, doc }: { store: AppStore; dialog: Dialog; doc: PartDoc }) {
  const last = useAppState(store, (s) => stepsOn(s.project.snapshot?.history, dialog.part).at(-1));
  const lost = dialog.feature !== null && !doc.features.some((f) => f.id === dialog.feature);
  const parts = () => store.getState().parts;
  const by = last !== undefined && byAgent(last) ? "The agent changed this part" : "This part changed";
  const again = !beyondReach(dialog, doc);
  return (
    <div className="rw-feature-dialog__stale" role="alert" data-testid="parts.dialog.stale">
      <Icon name="alert" size={18} />
      <div>
        <p>
          <strong>Out of date.</strong> {by} while this was open
          {!lost ? ". What you entered is kept." : again ? `, and ${dialog.name} is gone. What you entered can be made as a new feature.` : `, and ${dialog.name} is gone. It cannot be made again from here.`}
        </p>
        <span className="rw-feature-dialog__choices">
          {again && (
            <button type="button" className="rw-button" data-testid="parts.dialog.reapply" onClick={() => parts().reapplyDialog()}>
              Re-apply
            </button>
          )}
          <button type="button" className="rw-button rw-button--quiet" data-testid="parts.dialog.discard" onClick={() => parts().closeDialog()}>
            Discard
          </button>
        </span>
      </div>
    </div>
  );
}

/** Why it does not build, and what does. */
function Why({ text, fix, past, use }: { text: string; fix: Fix | null; past: boolean; use: (values: Record<string, string>) => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Newer browsers hand back a promise, which is no clean-up.
    box.current?.scrollIntoView?.({ block: "nearest" });
  }, [text]);
  return (
    <div ref={box} className="rw-feature-dialog__said" role="alert" data-testid="parts.dialog.said">
      <Icon name="alert" size={18} />
      <div>
        <p>
          {text}
          {fix !== null && (
            <>
              {" "}
              <button type="button" className="rw-part-link" data-testid="parts.dialog.fix" onClick={() => use(fixed(fix))}>
                {offerText(fix, text)}
              </button>
            </>
          )}
          {past && (
            <>
              {" "}
              <button type="button" className="rw-part-link" data-testid="parts.dialog.fix.past" onClick={() => use(ROLL_PAST)}>
                Let it roll past
              </button>
            </>
          )}
        </p>
      </div>
    </div>
  );
}

interface FieldProps {
  children?: ReactNode;
  store: AppStore;
  field: FormField;
  value: unknown;
  context: RefContext;
  active: boolean;
  required: boolean;
  complaint: string | null;
  lost: ReadonlySet<string>;
  missing: NonNullable<Dialog["said"]>["lost"];
}

function Field(props: FieldProps) {
  const { store, field, value, complaint } = props;
  const errorId = useId();
  const set = (v: unknown) => store.getState().parts.setField(field.key, v);
  const error =
    complaint === null ? null : (
      <span id={errorId} className="rw-feature-field__error" role="alert" data-testid="parts.dialog.error">
        {complaint}
      </span>
    );
  const frame = (control: ReactNode) => (
    <div className="rw-feature-field" data-testid="parts.dialog.field" data-field={field.key} data-type={field.type} data-invalid={complaint !== null || props.children != null ? "true" : undefined} title={field.help === "" ? undefined : field.help}>
      {control}
      {error}
      {props.children}
    </div>
  );
  if (field.type === "flag") {
    return frame(
      <label className="rw-feature-field__flag">
        <input type="checkbox" checked={value === true} aria-label={field.title} onChange={(e) => set(e.currentTarget.checked)} />
        {field.title}
      </label>,
    );
  }
  if (field.type === "choice") {
    return frame(
      <label className="rw-feature-field__row">
        <span className="rw-feature-field__label">{field.title}</span>
        <Choices choices={field.choices} value={String(value ?? "")} onChange={set} />
      </label>,
    );
  }
  if (field.type === "quantity") return frame(<Size {...props} field={field} errorId={complaint === null ? undefined : errorId} />);
  if (field.type === "text") return frame(<Words {...props} field={field} errorId={complaint === null ? undefined : errorId} />);
  if (field.type === "profiles") return frame(<Profiles {...props} field={field} />);
  return frame(<Refs {...props} field={field} />);
}

function Choices({ choices, value, onChange }: { choices: readonly Choice[]; value: string; onChange: (v: string) => void }) {
  return (
    <span className="rw-select rw-select--native">
      <select value={value} title={choices.find((c) => c.value === value)?.help} onChange={(e) => onChange(e.currentTarget.value)}>
        {choices.map((c) => (
          <option key={c.value} value={c.value}>
            {c.label}
          </option>
        ))}
      </select>
      <Icon name="chevron-down" size={14} />
    </span>
  );
}

function Size({ store, field, value, errorId }: FieldProps & { field: FormField & { type: "quantity" }; errorId: string | undefined }) {
  const units = useAppState(store, (s) => s.ui.units);
  const typed = String(value ?? "");
  const set = (v: string) => store.getState().parts.setField(field.key, v);
  const step = (way: 1 | -1): void => {
    const now = shownNumber(typed, field.dim, units);
    if (now === null) return;
    const by = stepOf(now, field.dim, displayUnit(field.dim, units));
    const next = Number((Math.round(now / by + way) * by).toFixed(6));
    if (field.positive && next <= 0) return;
    set(String(toSource(next, field.dim === "dimensionless" ? undefined : field.dim, units)));
  };
  const steps = shownNumber(typed, field.dim, units) !== null;
  return (
    <label className="rw-feature-field__row">
      <span className="rw-feature-field__label">{field.title}</span>
      <span className="rw-feature-field__size">
        <input
          className="rw-feature-field__input"
          aria-label={field.title}
          aria-invalid={errorId !== undefined ? true : undefined}
          aria-describedby={errorId}
          value={typed}
          title={typed.length > 14 ? typed : undefined}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => set(e.currentTarget.value)}
          onKeyDown={(e) => {
            const way = e.key === "ArrowUp" ? 1 : e.key === "ArrowDown" ? -1 : 0;
            if (way === 0) return;
            e.preventDefault();
            step(way);
          }}
        />
        {steps && (
          <span className="rw-feature-field__steps" aria-hidden>
            {([1, -1] as const).map((way) => (
              <button key={way} type="button" tabIndex={-1} onMouseDown={(e) => e.preventDefault()} onClick={() => step(way)}>
                <Icon name={way === 1 ? "chevron-up" : "chevron-down"} size={12} />
              </button>
            ))}
          </span>
        )}
      </span>
    </label>
  );
}

function Words({ store, field, value, errorId }: FieldProps & { field: FormField & { type: "text" }; errorId: string | undefined }) {
  return (
    <label className="rw-feature-field__row">
      <span className="rw-feature-field__label">{field.title}</span>
      <span className="rw-feature-field__size">
        <input
          className="rw-feature-field__input"
          aria-label={field.title}
          aria-invalid={errorId !== undefined ? true : undefined}
          aria-describedby={errorId}
          placeholder={field.sample === "" ? undefined : `Such as ${field.sample}`}
          value={String(value ?? "")}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => store.getState().parts.setField(field.key, e.currentTarget.value)}
        />
      </span>
    </label>
  );
}

function Profiles({ store, field, value, context }: FieldProps & { field: FormField & { type: "profiles" } }) {
  const { sketch = "", pick = "material", regions } = (value ?? {}) as { sketch?: string; pick?: string; regions?: unknown[] };
  const set = (v: unknown) => store.getState().parts.setField(field.key, v);
  const sketches = context.above.filter((f) => f.kind === "sketch");
  const gone = sketch !== "" && !sketches.some((f) => f.id === sketch);
  // Single regions are chosen where the sketch is drawn; those the feature has stay chosen.
  const choices = field.choices.filter((c) => c.value !== "regions" || regions !== undefined).map((c) => (c.value === "regions" ? { ...c, label: `${regions!.length} chosen ${regions!.length === 1 ? "region" : "regions"}` } : c));
  return (
    <>
      <label className="rw-feature-field__row">
        <span className="rw-feature-field__label">Sketch</span>
        <span className="rw-select rw-select--native">
          <select aria-label="Sketch" value={sketch} onChange={(e) => set({ sketch: e.currentTarget.value, pick: pick === "regions" ? "material" : pick })}>
            {(sketch === "" || gone) && <option value={sketch}>{gone ? "A sketch that was deleted" : "Choose a sketch"}</option>}
            {sketches.map((f) => (
              <option key={f.id} value={f.id}>
                {f.name}
              </option>
            ))}
          </select>
          <Icon name="chevron-down" size={14} />
        </span>
      </label>
      {sketch !== "" && (
        <label className="rw-feature-field__row">
          <span className="rw-feature-field__label">Regions</span>
          <Choices choices={choices} value={pick} onChange={(v) => set({ sketch, pick: v, ...(v === "regions" ? { regions } : {}) })} />
        </label>
      )}
    </>
  );
}

function Refs({ store, field, value, context, active, required, lost, missing }: FieldProps & { field: FormField & { type: "refs" } }) {
  const units = useAppState(store, (s) => s.ui.units);
  const refs = refsOf(value);
  const parts = () => store.getState().parts;
  const put = (next: readonly Ref[]) => parts().setField(field.key, field.many ? next : (next.at(-1) ?? null));
  const options = refOptions(field.takes, field.many, context);
  const held = new Set(refs.map(refKey));
  const free = options.filter((o) => o.refs.some((r) => !held.has(refKey(r))));
  const noun = pickNoun(field.takes, field.many);
  const words = (r: Ref): string => inUnits(refWords(r, context), units);
  const canPick = field.takes.some((k) => PICKABLE.has(k));
  const hint =
    refs.length > 0 ? null : noun === null || !active ? (required ? "Still to be chosen" : field.many ? "Every one it meets" : "None") : field.takes.includes("feature") ? "Pick features in the list" : `Pick ${noun} in the view`;
  return (
    <div className="rw-feature-refs" role="group" aria-label={field.title} data-active={active ? "true" : undefined} onFocus={() => !active && parts().setActive(field.key)}>
      <button type="button" className="rw-feature-refs__head" aria-pressed={active} title={canPick ? "What is picked in the view goes here" : undefined} onClick={() => parts().setActive(field.key)}>
        {field.title}
        {field.many && refs.length > 0 && ` · ${refs.length} selected`}
      </button>
      <ul className="rw-feature-refs__list">
        {refs.map((r) => {
          const { kind, name } = refTarget(r);
          const gone = lost.has(`${kind} ${name}`);
          const instead = missing.find((l) => l.kind === kind && l.name === name)?.candidates ?? [];
          return (
            <li key={refKey(r)} className="rw-feature-refs__item" data-testid="parts.dialog.ref" data-lost={gone ? "true" : undefined} title={words(r)}>
              <span className="rw-feature-refs__words">
                {words(r)}
                {gone && <span className="rw-feature-refs__gone">No longer there</span>}
                {gone && instead.length > 0 && (
                  <span className="rw-select rw-select--native">
                    <select
                      aria-label={`Use instead of ${words(r)}`}
                      data-testid="parts.dialog.instead"
                      value=""
                      onChange={(e) => {
                        const to = e.currentTarget.value;
                        put(refs.map((x) => (refKey(x) === refKey(r) ? { [kind]: to } : x)));
                      }}
                    >
                      <option value="">Use instead…</option>
                      {instead.map((c) => (
                        <option key={c.name} value={c.name}>
                          {inUnits(context.naming?.of(kind, c.name) ?? c.label.replace(/ from `[^`]*`/g, ""), units)}
                        </option>
                      ))}
                    </select>
                    <Icon name="chevron-down" size={14} />
                  </span>
                )}
              </span>
              <button type="button" className="rw-feature-refs__drop" aria-label={`Remove ${words(r)}`} onClick={() => put(refs.filter((x) => refKey(x) !== refKey(r)))}>
                <Icon name="close" size={14} />
              </button>
            </li>
          );
        })}
        {hint !== null && <li className="rw-feature-refs__hint">{hint}</li>}
      </ul>
      {free.length > 0 && (
        <span className="rw-select rw-select--native rw-feature-refs__add">
          <select
            aria-label={`Add to ${field.title}`}
            data-testid="parts.dialog.add"
            value=""
            onChange={(e) => {
              const o = free[Number(e.currentTarget.value)];
              if (o !== undefined) put(field.many ? [...refs, ...o.refs.filter((r) => !held.has(refKey(r)))].slice(-field.max) : o.refs);
            }}
          >
            <option value="">{field.many ? "Add by name…" : refs.length > 0 ? "Choose another…" : "Choose by name…"}</option>
            {free.map((o, i) => (
              <option key={o.refs.map(refKey).join()} value={i}>
                {o.label}
              </option>
            ))}
          </select>
          <Icon name="chevron-down" size={14} />
        </span>
      )}
    </div>
  );
}
