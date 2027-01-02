/** What the viewport draws of a placement: the axes of what the part goes on, and the points along the rocket that it moves. */
import * as THREE from "three/webgpu";
import type { EvaluatedModel } from "@rw/contracts";
import type { ViewportEngine } from "./engine.ts";
import { AXIS_COLORS } from "./gizmo.ts";
import { framesOf, type FaceOf, type MateFrame, type MateTarget } from "./mates.ts";

export interface MatePick {
  armed: boolean;
  /** Clicks go through these: the part itself, and what is placed on it. */
  skip: ReadonlySet<string>;
  on: MateTarget | null;
  /** Where the face `on` names is (body frame); null for a frame, or while that is not known. */
  faceAt?: THREE.Matrix4 | null;
  words(target: MateTarget): string;
  faceOf?: FaceOf;
  /** The triangles of a face that can be picked, to show which one the pointer is on. */
  corners?(target: MateTarget): Float32Array | null;
  onPick(target: MateTarget): void;
}

export interface Station {
  id: string;
  label: string;
  /** Metres from the nose tip. */
  x: number;
  /** Where it was before the change that is on screen. */
  was?: number | undefined;
}

/** The frame's origin and the tip of each of its axes (canvas px). */
export interface MateOnScreen {
  x: number;
  y: number;
  tips: { axis: "x" | "y" | "z"; x: number; y: number }[];
}

export interface StationOnScreen {
  id: string;
  label: string;
  x: number;
  y: number;
  was: number | null;
}

/** Length of the mate mark's longest axis (px). */
export const MATE_AXIS = 26;

const CENTRE = { r: 8, tick: 11 };
const SMALL = { r: 5.5, tick: 8 };

/** The usual mark of a centre of mass or pressure: a ring with a cross through it. */
export function StationMark({ station: { id, x, y, was }, small = false }: { station: StationOnScreen; small?: boolean }) {
  const { r, tick } = small ? SMALL : CENTRE;
  const cross = (at: number) => `M${at - tick} ${y}h${2 * tick}M${at} ${y - tick}v${2 * tick}`;
  return (
    <g data-station={id}>
      {was !== null && (
        <g className="rw-asm-station__was" data-testid="vp.station-was">
          <circle cx={was} cy={y} r={r} />
          <path d={cross(was)} />
        </g>
      )}
      <g className="rw-asm-station__mark">
        <circle cx={x} cy={y} r={r} />
        <path d={cross(x)} />
      </g>
    </g>
  );
}

export function MateMark({ mate }: { mate: MateOnScreen }) {
  return (
    <g className="rw-asm-mate" data-testid="vp.mate" data-x={mate.x.toFixed(1)} data-y={mate.y.toFixed(1)}>
      {mate.tips.map((t) => (
        <line key={t.axis} x1={mate.x} y1={mate.y} x2={t.x} y2={t.y} stroke={AXIS_COLORS[t.axis.toUpperCase() as keyof typeof AXIS_COLORS]} />
      ))}
      <circle cx={mate.x} cy={mate.y} r={3.5} />
    </g>
  );
}

/** The frame the open placement is on, as it lies in the rocket on screen. */
export function mateFrame(mate: MatePick | null | undefined, evaluated: EvaluatedModel | null): MateFrame | null {
  const on = mate?.on ?? null;
  if (on?.face !== undefined) return mate?.faceAt == null ? null : { component: on.component, frame: on.frame, at: mate.faceAt };
  const c = on === null ? undefined : evaluated?.components.find((o) => o.id === on.component);
  return c === undefined ? null : (framesOf(c).find((f) => f.frame === on!.frame) ?? null);
}

export function mateOnScreen(engine: ViewportEngine, f: MateFrame): MateOnScreen | null {
  const from = new THREE.Vector3().setFromMatrixPosition(f.at);
  const o = engine.see(f.component, from);
  if (o === null) return null;
  const ends = (["x", "y", "z"] as const).flatMap((axis, i) => {
    const s = engine.see(f.component, new THREE.Vector3().setFromMatrixColumn(f.at, i).multiplyScalar(0.01).add(from));
    return s === null ? [] : [{ axis, dx: s.x - o.x, dy: s.y - o.y }];
  });
  // One scale for all three, so the axis that points at the viewer is short.
  const k = MATE_AXIS / Math.max(1e-6, ...ends.map((e) => Math.hypot(e.dx, e.dy)));
  return { x: o.x, y: o.y, tips: ends.map((e) => ({ axis: e.axis, x: o.x + k * e.dx, y: o.y + k * e.dy })) };
}

/** From the lowest point of the rocket to the middle of a mark (px). */
const STATION_DROP = 24;

/** Under the whole rocket, straight below the point of its axis. */
export function stationsOnScreen(engine: ViewportEngine, stations: readonly Station[], lowest: number): StationOnScreen[] {
  const box = engine.model?.bounds();
  if (stations.length === 0 || box === undefined || box.isEmpty()) return [];
  const at = (x: number) => engine.project(new THREE.Vector3(x, box.min.y, 0));
  const [a, b] = engine.axisOnScreen();
  // Seen along the axis every station is the same point.
  if (Math.hypot(a, b) < 0.5) return [];
  return stations.flatMap((s) => {
    const p = at(s.x);
    // No room under the rocket: the status line has the numbers, and a mark over the rocket would hide it.
    if (p.z > 1 || p.y + STATION_DROP > lowest) return [];
    const was = s.was === undefined ? null : at(s.was).x;
    return [{ id: s.id, label: s.label, x: p.x, y: p.y + STATION_DROP, was: was !== null && Math.abs(was - p.x) >= 1 ? was : null }];
  });
}
