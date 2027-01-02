/**
 * The Placement panel over the Assembly view (spec "Assembly: a custom part in
 * the rocket"): which side of the part goes on what, how far off and turned,
 * and what the design check makes of it. What it goes on is picked in the view
 * or from a list; every change shows at once and the tick writes it.
 */
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Icon, type IconName } from "../../shell/Icon.tsx";
import { placementFault, useAppState, type AppStore, type Units } from "../../state/index.ts";
import { DiagnosticText, diagnosticPlainText } from "../../ui/DiagnosticText.tsx";
import { displayUnit, parseLiteral, trimNum } from "../../ui/fields/units.ts";
import { faceWords } from "../../viewport/componentFaces.ts";
import { isZero, mateChoices, mateWords, onAxis, onWall, ownFrames, sourceOf } from "./placement.ts";
import { draftedCheck, partResults, type Tone, type Verdict } from "./placementCheck.ts";
import type { OpenPlacement } from "./usePlacement.ts";
import "./placement.css";

export const PLACEMENT_WIDTH = 304;

/** Before a face in the list of what a part can go on: a frame can have the same name. */
const FACE = "face:";

interface SizeUnit {
  /** As the sources write it. */
  source: string;
  shown: string;
  /** Shown per SI. */
  per: number;
  digits: number;
  step: number;
}

const DEGREES: SizeUnit = { source: "deg", shown: "°", per: 180 / Math.PI, digits: 2, step: 5 };
const lengthIn = (units: Units): SizeUnit => {
  const u = displayUnit("length", units);
  return { source: units, shown: ` ${units}`, per: u.per, digits: u.digits + 1, step: { mm: 1, cm: 0.1, m: 0.001, in: 0.05 }[units] };
};

/** A source value as the field shows it; an expression as it is written. */
function shownAs(value: string, unit: SizeUnit): string {
  if (value === "") return `0${unit.shown}`;
  const si = parseLiteral(value);
  return si === null ? value : `${trimNum((si * unit.per).toFixed(unit.digits))}${unit.shown}`;
}

function SizeField({ label, value, unit, onChange, testId, title }: { label: string; value: string; unit: SizeUnit; onChange: (value: string) => void; testId: string; title?: string }) {
  const shown = shownAs(value, unit);
  const [typed, setTyped] = useState<string | null>(null);
  const id = useId();
  const si = value === "" ? 0 : parseLiteral(value);
  const take = (): boolean => {
    if (typed === null || typed.trim() === shown) {
      setTyped(null);
      return false;
    }
    setTyped(null);
    onChange(sourceOf(typed, unit.source));
    return true;
  };
  const step = (by: number): void => {
    if (si === null) return;
    setTyped(null);
    onChange(`${trimNum((si * unit.per + by * unit.step).toFixed(unit.digits))} ${unit.source}`);
  };
  const onKey = (e: KeyboardEvent<HTMLInputElement>): void => {
    // The first Enter takes what is typed; with nothing new in the field it is the panel's, and places the part.
    if (e.key === "Enter" && take()) e.preventDefault();
    else if (e.key === "Escape" && typed !== null) {
      e.preventDefault();
      setTyped(null);
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      step((e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 10 : 1));
    }
  };
  return (
    <div className="rw-place__row" title={title}>
      <label htmlFor={id}>{label}</label>
      <span className="rw-place__size">
        <input id={id} data-testid={testId} value={typed ?? shown} spellCheck={false} autoComplete="off" onChange={(e) => setTyped(e.currentTarget.value)} onBlur={take} onKeyDown={onKey} onFocus={(e) => e.currentTarget.select()} />
        <span className="rw-place__steps">
          <button type="button" tabIndex={-1} aria-label={`More ${label.toLowerCase()}`} disabled={si === null} onClick={() => step(1)}>
            <Icon name="chevron-up" size={12} />
          </button>
          <button type="button" tabIndex={-1} aria-label={`Less ${label.toLowerCase()}`} disabled={si === null} onClick={() => step(-1)}>
            <Icon name="chevron-down" size={12} />
          </button>
        </span>
      </span>
    </div>
  );
}

function Choice({ label, value, onChange, testId, children }: { label: string; value: string; onChange: (value: string) => void; testId: string; children: ReactNode }) {
  const id = useId();
  return (
    <div className="rw-place__row">
      <label htmlFor={id}>{label}</label>
      <span className="rw-select rw-select--native rw-place__select">
        <select id={id} data-testid={testId} value={value} onChange={(e) => onChange(e.currentTarget.value)}>
          {children}
        </select>
        <Icon name="chevron-down" size={14} />
      </span>
    </div>
  );
}

const TONE_ICON: Record<Tone, IconName> = { good: "check-circle", bad: "error-circle", warn: "alert", wait: "status-circle", unknown: "alert" };

export function VerdictIcon({ verdict, size = 16 }: { verdict: Verdict; size?: number }) {
  const busy = verdict.tone === "wait" && verdict.text.startsWith("Checking");
  return <Icon name={busy ? "spinner" : TONE_ICON[verdict.tone]} size={size} className={busy ? "rw-verdict__icon rw-spin" : "rw-verdict__icon"} />;
}

function Result({ label, verdict, testId }: { label: string; verdict: Verdict; testId: string }) {
  return (
    <div className="rw-place__result" data-testid={testId} data-tone={verdict.tone} title={verdict.detail === undefined ? undefined : diagnosticPlainText(verdict.detail)}>
      <dt>{label}</dt>
      <dd>
        <VerdictIcon verdict={verdict} />
        <span>{verdict.text}</span>
      </dd>
      {(verdict.tone === "bad" || verdict.tone === "unknown") && verdict.detail !== undefined && (
        <dd className="rw-place__why">
          <DiagnosticText text={verdict.detail} />
        </dd>
      )}
    </div>
  );
}

export function PlacementPanel({ store, open }: { store: AppStore; open: OpenPlacement }) {
  const units = useAppState(store, (s) => s.ui.units);
  const draft = useAppState(store, (s) => s.draft);
  const saved = useAppState(store, (s) => s.project.snapshot?.check ?? null);
  const materials = useAppState(store, (s) => s.project.snapshot?.evaluated?.materials);
  const [more, setMore] = useState(false);
  const titleId = useId();
  const root = useRef<HTMLFormElement>(null);
  const { value, components, files } = open;

  // The keys of the panel work as soon as it is open.
  useEffect(() => root.current?.focus({ preventScroll: true }), [open.id]);
  // While it is written its fields are off, which takes the keys from whichever had them.
  useEffect(() => {
    if (!open.saving && document.activeElement === document.body) root.current?.focus({ preventScroll: true });
  }, [open.saving]);

  const { on } = value;
  const target = components.find((c) => c.id === on.component);
  const words = mateWords(files, components, on);
  const face = on.face !== undefined;
  const axial = !face && onAxis(on.frame);
  const wall = !face && onWall(on.frame);
  const choices = mateChoices(components, open.skip);
  // Also those the view cannot tell from their neighbours: a face that is not drawn can only be named here.
  const faces = (open.faces?.faces ?? []).filter((f) => f.frame != null);
  const listed = face ? faces.some((f) => f.name === on.frame) : choices.some((g) => g.component.id === on.component && g.frames.includes(on.frame));
  const mate = `${on.component}.${on.frame}`;
  const length = lengthIn(units);
  const frames = ownFrames(files, open.document);
  const sideways = more || !axial || !isZero(value.y) || !isZero(value.z);
  // About an axis of the rocket the other way round is half a turn; on a face it is the model's own flip.
  const reversed = axial ? Math.abs(Math.abs(parseLiteral(value.turn) ?? 0) - Math.PI) < 1e-9 : value.flip;
  const tilted = axial && !isZero(value.turn) && !reversed;
  const flip = () => open.change(axial ? { turn: reversed ? "" : "180 deg" } : { flip: !value.flip });

  const fault = open.edited ? placementFault(draft) : null;
  const problem = draft.error ?? draft.previewError ?? fault;
  const checked = open.edited ? draftedCheck(draft.previewCheck ?? saved, draft.solids, problem) : saved;
  const results = partResults(open.id, components, checked, units);
  const findings = results.findings.filter((f) => f.message !== fault);
  const blocked = open.saving || draft.stale || fault !== null;

  return (
    <form
      ref={root}
      className="rw-place"
      tabIndex={-1}
      aria-labelledby={titleId}
      data-testid="placement"
      data-part={open.id}
      data-on={mate}
      data-face={face ? "true" : undefined}
      data-state={draft.stale ? "stale" : open.saving ? "saving" : problem !== null ? "refused" : open.edited ? "edited" : "saved"}
      style={{ width: PLACEMENT_WIDTH }}
      onSubmit={(e) => {
        e.preventDefault();
        if (!blocked) void open.commit();
      }}
    >
      <header className="rw-place__head">
        <h2 id={titleId} title={open.isNew ? open.name : undefined}>
          {open.isNew ? `Place ${open.name}` : "Placement"}
        </h2>
        <button type="button" className="rw-icon-button rw-place__cancel" data-testid="placement.cancel" aria-label="Cancel" title="Cancel (Escape)" disabled={open.saving} onClick={open.cancel}>
          <Icon name="close" size={16} />
        </button>
        <button type="submit" className="rw-place__accept" data-testid="placement.accept" aria-label="Accept" title="Accept (Enter)" disabled={blocked}>
          <Icon name={open.saving ? "spinner" : "check"} size={18} className={open.saving ? "rw-spin" : undefined} />
        </button>
      </header>
      <div className="rw-place__scroll">
        <fieldset className="rw-place__body" disabled={open.saving}>
          {draft.stale && open.edited && (
            <div className="rw-place__said" role="alert" data-testid="placement.stale">
              <p>The rocket changed while you were placing this.</p>
              <button type="button" className="rw-place__link" onClick={open.again}>
                Place it on the new one
              </button>
            </div>
          )}
          {/* A new part's name is in the title: with its material too, the panel would leave a small window no room for the rocket. */}
          {!open.isNew && (
            <div className="rw-place__row">
              <span className="rw-place__label">Part</span>
              <span className="rw-place__name" title={open.name}>
                {open.name}
              </span>
            </div>
          )}
          {open.isNew && (
            <Choice label="Material" testId="placement.material" value={open.material ?? ""} onChange={(m) => open.setMaterial(m === "" ? null : m)}>
              <option value="">None (no mass)</option>
              {Object.entries(materials ?? {})
                .filter(([, m]) => m?.density != null)
                .map(([id]) => (
                  <option key={id} value={id}>
                    {id.replaceAll("_", " ")}
                  </option>
                ))}
            </Choice>
          )}
          <Choice label="Mate frame" testId="placement.frame" value={value.frame} onChange={(frame) => open.change({ frame })}>
            {!frames.some((f) => f.id === value.frame) && <option value={value.frame}>{value.frame}</option>}
            {frames.map((f) => (
              <option key={f.id} value={f.id}>
                {f.words.charAt(0).toUpperCase() + f.words.slice(1)}
              </option>
            ))}
          </Choice>
          <div className="rw-place__row">
            <span className="rw-place__label" id={`${titleId}-on`}>
              Placed on
            </span>
            <span className="rw-place__on" data-armed={open.armed ? "true" : undefined}>
              <button type="button" data-testid="placement.on" aria-pressed={open.armed} aria-describedby={`${titleId}-on`} title={open.armed ? "Stop picking (Escape)" : "Pick in the view what it goes on"} onClick={() => open.arm(!open.armed)}>
                {open.armed ? "Click a face, an axis or a mate frame" : `${words.part} · ${words.frame}`}
              </button>
              <span className="rw-place__list">
                <Icon name="chevron-down" size={14} />
                <select
                  data-testid="placement.on-list"
                  aria-label="Placed on, from a list"
                  value={face ? FACE + mate : mate}
                  onChange={(e) => {
                    const { value: v } = e.currentTarget;
                    const picked = v.startsWith(FACE) ? faces.find((f) => `${FACE}${on.component}.${f.name}` === v) : undefined;
                    const [component = "", frame = ""] = v.split(".");
                    open.placeOn(picked === undefined ? { component, frame } : { component: on.component, frame: picked.name, face: picked.label });
                  }}
                >
                  {!listed && <option value={face ? FACE + mate : mate}>{`${words.part} · ${words.frame}`}</option>}
                  {choices.map(({ component, frames: all }) => (
                    <optgroup key={component.id} label={component.name}>
                      {all.map((frame) => (
                        <option key={frame} value={`${component.id}.${frame}`}>
                          {`${mateWords(files, components, { component: component.id, frame }).part} · ${mateWords(files, components, { component: component.id, frame }).frame}`}
                        </option>
                      ))}
                    </optgroup>
                  ))}
                  {faces.length > 0 && (
                    <optgroup label={`Faces of ${target?.name ?? on.component}`}>
                      {faces.map((f) => (
                        <option key={f.name} value={`${FACE}${on.component}.${f.name}`} title={f.label}>
                          {`${words.part} · ${faceWords(f.name)}`}
                        </option>
                      ))}
                    </optgroup>
                  )}
                </select>
              </span>
            </span>
          </div>
          <div className="rw-place__pair">
            <SizeField label={axial || wall ? "Offset" : "Offset x"} testId="placement.x" value={value.x} unit={length} title={axial || wall ? "Along the rocket; more is further aft" : "Along the x axis of the frame"} onChange={(x) => open.change({ x })} />
            {!sideways && (
              <button type="button" className="rw-place__more" data-testid="placement.more" aria-expanded={false} title="Move it off the axis too" onClick={() => setMore(true)}>
                <Icon name="plus" size={14} />
                Sideways
              </button>
            )}
          </div>
          {sideways && (
            <>
              <SizeField label={axial ? "Sideways" : wall ? "Across" : "Offset y"} testId="placement.y" value={value.y} unit={length} onChange={(y) => open.change({ y })} />
              <SizeField label={axial ? "Up" : wall ? (on.frame === "bore" ? "Inward" : "Outward") : "Offset z"} testId="placement.z" value={value.z} unit={length} onChange={(z) => open.change({ z })} />
            </>
          )}
          <div className="rw-place__pair">
            <SizeField
              label="Rotation"
              testId="placement.rotation"
              value={axial ? value.spin : value.turn}
              unit={DEGREES}
              title={axial ? "About the axis of the rocket" : "About the line straight out of what it is on"}
              onChange={(v) => open.change(axial ? { spin: v } : { turn: v })}
            />
            <button type="button" className="rw-place__flip" data-testid="placement.flip" aria-pressed={reversed} title={axial ? "Turn it end for end" : "Turn it over"} onClick={flip}>
              <Icon name="flip" size={16} />
              Flip
            </button>
          </div>
          {tilted && <SizeField label="Tilt" testId="placement.tilt" value={value.turn} unit={DEGREES} title="About the upright axis" onChange={(turn) => open.change({ turn })} />}
          {(wall || face || (!axial && !isZero(value.spin))) && <SizeField label="Around" testId="placement.around" value={value.spin} unit={DEGREES} title="Around the axis of the rocket" onChange={(spin) => open.change({ spin })} />}
          {problem !== null && (
            <p className="rw-place__said" role="alert" data-testid="placement.problem">
              <DiagnosticText text={problem} />
            </p>
          )}
          <dl className="rw-place__results">
            <Result label="Fit in bore" testId="placement.fit" verdict={results.fit} />
            <Result label="Interference" testId="placement.interference" verdict={results.interference} />
          </dl>
          {findings.length > 0 && (
            <ul className="rw-place__findings" data-testid="placement.findings">
              {findings.map((f, i) => (
                <li key={`${f.code}-${i}`} data-severity={f.severity} title={f.hint === null ? undefined : diagnosticPlainText(f.hint)}>
                  <Icon name="alert" size={16} />
                  <span>
                    <DiagnosticText text={f.message} />
                  </span>
                </li>
              ))}
            </ul>
          )}
        </fieldset>
      </div>
    </form>
  );
}
