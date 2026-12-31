/**
 * The section plane's controls, over the model while Section is on: where the
 * plane is, and on the Parts page which way it faces. The slider is a range
 * input, so arrow keys move the plane too.
 */
import type { ReactNode } from "react";
import "./sectionBar.css";

/** What the controls take up of the view's foot (px), the gap over them included. */
export const SECTION_BAR_HEIGHT = 62;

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
  /** Before the slider: the plane's direction. */
  children?: ReactNode;
}

export function SectionBar({ value, min, max, step, text, onChange, insetRight = 0, onCentre, children }: SectionBarProps) {
  const pct = max > min ? ((value - min) / (max - min)) * 100 : 50;
  return (
    <div className="rw-section-bar" role="group" aria-label="Section plane" data-testid="section-bar" style={{ ["--rw-section-inset" as string]: `${insetRight}px` }}>
      {children}
      <input
        type="range"
        className="rw-section-bar__slider"
        data-testid="section-bar.position"
        aria-label="Section position"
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
    </div>
  );
}
