/**
 * The section plane's controls, over the model while Section is on: where the
 * plane is, and on the Parts page which way it faces. The slider is a range
 * input, so arrow keys move the plane too.
 */
import { useId, type ReactNode } from "react";
import "./sectionBar.css";

/** What the controls take up of the view's foot (px), the gap over them included. */
export const SECTION_BAR_HEIGHT = 62;
/** At most this wide (px) without `children`. */
export const SECTION_BAR_WIDTH = 540;
/** What a `note` adds to that (px). */
export const SECTION_NOTE_WIDTH = 210;

/** What the view shows of the rocket's length (m from the nose tip; null: no such end to it), and where each part lies in it. */
export interface Extent {
  span: readonly [number, number] | null;
  extent: (id: string) => readonly [number, number] | null;
}

/** What of `uncut` is in the view, the part being placed first: "Light carrier and Light strip shown whole". */
export function shownWhole(placing: string, uncut: readonly string[], hidden: readonly string[], names: ReadonlyMap<string, string>, view?: Extent): string | undefined {
  const inView = (id: string): boolean => {
    const at = view?.extent(id);
    return view?.span == null || at == null || (at[1] > view.span[0] && at[0] < view.span[1]);
  };
  const ids = [placing, ...[...names.keys()].filter((id) => id !== placing)].filter((id) => uncut.includes(id) && !hidden.includes(id) && inView(id));
  const said = [...new Set(ids.map((id) => names.get(id) ?? id))];
  const last = said.pop();
  if (last === undefined) return undefined;
  return `${said.length > 0 ? `${said.join(", ")} and ` : ""}${last} shown whole`;
}

export interface SectionBarProps {
  value: number;
  min: number;
  max: number;
  step: number;
  /** The position in words or with its unit. */
  text: string;
  onChange: (value: number) => void;
  /** Taken by what stands at the view's right edge (px); the bar centres in the rest. */
  insetRight?: number | undefined;
  /** Puts the plane back in the middle. */
  onCentre: () => void;
  /** What the plane does not cut, in words. */
  note?: string | undefined;
  /** Before the slider: the plane's direction. */
  children?: ReactNode;
}

export function SectionBar({ value, min, max, step, text, onChange, insetRight = 0, onCentre, note, children }: SectionBarProps) {
  const id = useId();
  const pct = max > min ? ((value - min) / (max - min)) * 100 : 50;
  return (
    <div className="rw-section-bar" role="group" aria-label="Section plane" data-testid="section-bar" style={{ ["--rw-section-inset" as string]: `${insetRight}px` }}>
      {children}
      <label className="rw-section-bar__name" htmlFor={id}>
        Section depth
      </label>
      <input
        id={id}
        type="range"
        className="rw-section-bar__slider"
        data-testid="section-bar.position"
        aria-valuetext={text}
        min={min}
        max={max}
        step={step}
        value={value}
        style={{ ["--rw-section-pct" as string]: `${pct}%` }}
        onChange={(e) => onChange(Number(e.currentTarget.value))}
      />
      <output className="rw-section-bar__value" data-testid="section-bar.value">
        {text}
      </output>
      <button type="button" className="rw-section-bar__button" data-testid="section-bar.centre" onClick={onCentre}>
        Centre
      </button>
      {note !== undefined && (
        <span className="rw-section-bar__note" data-testid="section-bar.note" title={note}>
          {note}
        </span>
      )}
    </div>
  );
}
