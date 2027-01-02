/**
 * The view's looks, over the view as the section plane's controls are: a switch
 * between Studio and Night, and at Night how bright the rocket's lights are
 * drawn. Neither is saved with the rocket.
 */
import { SECTION_BAR_HEIGHT } from "./SectionBar.tsx";
import type { Look } from "./look.ts";
import "./lookControls.css";

/** Kept clear of the rocket and its labels (px). */
export const LOOK_SWITCH = { w: 176, h: 34 };

const LOOKS: { id: Look; name: string }[] = [
  { id: "studio", name: "Studio" },
  { id: "night", name: "Night" },
];

export function LookSwitch({ look, right, onLook }: { look: Look; right: number; onLook: (look: Look) => void }) {
  return (
    <div className="rw-look" data-testid="look" style={{ right }}>
      <span className="rw-look__label">Look</span>
      <div className="rw-look__choices" role="radiogroup" aria-label="Look">
        {LOOKS.map((l) => (
          <button key={l.id} type="button" role="radio" className="rw-look__choice" data-testid={`look.${l.id}`} aria-checked={look === l.id} onClick={() => onLook(l.id)}>
            {l.name}
          </button>
        ))}
      </div>
    </div>
  );
}

/** `insetRight`: taken by what stands at the view's right edge; `raised`: the section plane's controls are under it. */
export function BrightnessBar({ value, insetRight, raised, onChange }: { value: number; insetRight: number; raised: boolean; onChange: (value: number) => void }) {
  const pct = Math.round(value * 100);
  return (
    <div className="rw-section-bar rw-brightness" role="group" aria-label="Night" data-testid="brightness-bar" style={{ ["--rw-section-inset" as string]: `${insetRight}px`, ...(raised ? { bottom: SECTION_BAR_HEIGHT } : {}) }}>
      <label className="rw-brightness__label" htmlFor="rw-brightness">
        Light brightness
      </label>
      <input
        id="rw-brightness"
        type="range"
        className="rw-section-bar__slider"
        data-testid="brightness-bar.value"
        aria-valuetext={`${pct}%`}
        aria-describedby="rw-brightness-note"
        min={0}
        max={100}
        step={1}
        value={pct}
        style={{ ["--rw-section-pct" as string]: `${pct}%` }}
        onChange={(e) => onChange(Number(e.currentTarget.value) / 100)}
      />
      <output className="rw-section-bar__value rw-brightness__value">{pct}%</output>
      <span id="rw-brightness-note" className="rw-brightness__note" data-testid="brightness-bar.note">
        A picture, not a brightness calculation
      </span>
    </div>
  );
}
