/**
 * The whole rocket in small, over the view while a part is placed close up:
 * where in the rocket the view is, where its balance lies, and the way out to
 * all of it and back.
 */
import { useMemo } from "react";
import { StationMark, type Station } from "./PlacementMarks.tsx";
import { profileOf, profilePath } from "./profile.ts";
import type { AssemblyModel } from "./scene.ts";

const PAD = 14;
/** The marks and their names under the outline (px). */
const MARKS = 46;
/** From the outline to the middle of a mark: with its cross it stays off the frame of what the view shows, which ends 3 px under the outline. */
const MARK_AT = 18;
const HEAD = 30;

export interface WholeRocketProps {
  model: AssemblyModel;
  width: number;
  /** What is being placed. */
  part: string;
  stations: readonly Station[];
  /** What the view shows of the length (m from the nose tip); null when it is not seen from the side. */
  span: readonly [number, number] | null;
  /** The whole rocket is what the view shows. */
  whole: boolean;
  /** Without it there is one way to look, and no button. */
  onWhole?: ((whole: boolean) => void) | undefined;
}

/** What the strip takes of the view (px); null for a rocket with no outline. */
export function wholeRocketHeight(model: AssemblyModel, width: number): number | null {
  const box = model.bounds();
  const long = box.max.x - box.min.x;
  if (box.isEmpty() || !(long > 0)) return null;
  return HEAD + (width - 2 * PAD) * ((box.max.y - box.min.y) / long) + MARKS;
}

export function WholeRocket({ model, width, part, stations, span, whole, onWhole }: WholeRocketProps) {
  const drawn = useMemo(() => ({ all: profileOf(model), part: profileOf(model, [part]) }), [model, part]);
  const { all } = drawn;
  if (all === null) return null;
  const k = (width - 2 * PAD) / (all.to - all.from);
  const [high, low] = [Math.max(...all.top.filter((v) => !Number.isNaN(v))), Math.min(...all.bottom.filter((v) => !Number.isNaN(v)))];
  const x = (m: number) => PAD + (m - all.from) * k;
  const y = (m: number) => 4 + (high - m) * k;
  const foot = y(low);
  const height = foot + MARKS;
  const window = span === null || whole ? null : [Math.max(2, x(span[0])), Math.min(width - 2, x(span[1]))] as const;
  return (
    <div className="rw-whole" data-testid="vp.whole" data-whole={whole ? "true" : "false"} style={{ width }}>
      <div className="rw-whole__head">
        <span>Whole rocket</span>
        {onWhole !== undefined && (
          <button type="button" data-testid="vp.whole-toggle" onClick={() => onWhole(!whole)} title={whole ? "Go back to the part that is being placed" : "Fit the whole rocket in the view"}>
            {whole ? "Show the part" : "Fit all"}
          </button>
        )}
      </div>
      <svg width={width} height={height} role="img" aria-label="The whole rocket from the side, with the part that is being placed and the balance marked">
        <path className="rw-whole__rocket" d={profilePath(all, x, y)} />
        {drawn.part !== null && <path className="rw-whole__part" d={profilePath(drawn.part, x, y)} />}
        {window !== null && window[1] > window[0] && <rect className="rw-whole__window" data-testid="vp.whole-window" x={window[0]} y={1} width={window[1] - window[0]} height={foot + 2} rx={2} />}
        {stations.map((s) => (
          <g key={s.id} data-testid="vp.whole-station" data-station={s.id}>
            <StationMark small station={{ id: s.id, label: s.label, x: x(s.x), y: foot + MARK_AT, was: s.was !== undefined && Math.abs(x(s.was) - x(s.x)) >= 1 ? x(s.was) : null }} />
            <text className="rw-whole__name" x={x(s.x)} y={foot + MARK_AT + 21} textAnchor="middle">
              {s.label}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}
