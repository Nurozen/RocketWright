/**
 * The view cube: a cube that turns with the part, each face named for the
 * view a click on it gives. The faces turned away cannot be pressed, so a
 * menu in the corner under it lists all the standard views.
 */
import { Icon } from "../../shell/Icon.tsx";
import { AXIS_COLORS } from "../../viewport/gizmo.ts";
import { cameraBasis, type Vec3 } from "../../viewport/views.ts";
import { MenuButton } from "../../ui/Menu.tsx";
import { STANDARD_VIEWS, standardPose, type StandardView } from "./partsUi.ts";

export interface CubeBasis {
  /** The camera's right, up and back (toward the viewer) in the world. */
  right: Vec3;
  up: Vec3;
  back: Vec3;
}

const SIZE = 124;
const HALF = 28;
/** An axis runs this far past the cube's outline, and its letter stands this far past it. */
const REACH = 18;
const LETTER = 27;

type P3 = readonly [number, number, number];
/** Each face in the part's axes: which way it faces, and which way its text runs and stands. */
const FACES: readonly { view: Exclude<StandardView, "iso">; label: string; normal: P3; right: P3; up: P3 }[] = [
  { view: "front", label: "Front", normal: [0, -1, 0], right: [1, 0, 0], up: [0, 0, 1] },
  { view: "back", label: "Back", normal: [0, 1, 0], right: [-1, 0, 0], up: [0, 0, 1] },
  { view: "right", label: "Right", normal: [1, 0, 0], right: [0, 1, 0], up: [0, 0, 1] },
  { view: "left", label: "Left", normal: [-1, 0, 0], right: [0, -1, 0], up: [0, 0, 1] },
  { view: "top", label: "Top", normal: [0, 0, 1], right: [1, 0, 0], up: [0, 1, 0] },
  { view: "bottom", label: "Bottom", normal: [0, 0, -1], right: [1, 0, 0], up: [0, -1, 0] },
];

const dot = (a: Vec3, b: Vec3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
/** A direction in the part's axes as the page sees it: x right, y down, z toward the viewer. */
export function onScreen(basis: CubeBasis, v: P3): [number, number, number] {
  const world: Vec3 = [v[0], v[2], -v[1]];
  return [dot(world, basis.right), -dot(world, basis.up), dot(world, basis.back)];
}

/** Turned toward the viewer enough to read and press. */
export const FACING = 0.12;

export function faceTransform(basis: CubeBasis, face: { normal: P3; right: P3; up: P3 }, half: number): string {
  const r = onScreen(basis, face.right);
  const u = onScreen(basis, face.up);
  const n = onScreen(basis, face.normal);
  const c = (x: number): string => x.toFixed(4);
  return `matrix3d(${[...r, 0].map(c).join(",")},${[...u.map((x) => -x), 0].map(c).join(",")},${[...n, 0].map(c).join(",")},${n.map((x) => c(x * half)).join(",")},1)`;
}

/** The standard view the camera stands at, or null once the person has turned the part. */
export function viewOf(basis: CubeBasis): StandardView | null {
  return STANDARD_VIEWS.find(({ id }) => {
    const b = cameraBasis(standardPose(id));
    return dot(basis.back, b.back) > 0.99999 && dot(basis.up, b.up) > 0.99999;
  })?.id ?? null;
}

const AXES = [
  { axis: "X", dir: [1, 0, 0] },
  { axis: "Y", dir: [0, 1, 0] },
  { axis: "Z", dir: [0, 0, 1] },
] as const;

/** How far the cube's outline is from its middle along a direction on the page. */
export function outlineAt(basis: CubeBasis, dx: number, dy: number, half: number): number {
  const edges = AXES.map((a) => onScreen(basis, a.dir));
  let best = Infinity;
  for (const [ex, ey] of edges) {
    // The outline's sides run along the cube's own edges; one seen end on has no side.
    const l = Math.hypot(ex, ey);
    if (l < 1e-6) continue;
    const nx = -ey / l;
    const ny = ex / l;
    const toward = Math.abs(nx * dx + ny * dy);
    if (toward < 1e-6) continue;
    best = Math.min(best, (half * edges.reduce((sum, [x, y]) => sum + Math.abs(x * nx + y * ny), 0)) / toward);
  }
  return best;
}

/** The part's axes. One toward the viewer starts where it leaves the cube's outline, clear of the face's name; those that point away are drawn before the faces, which hide what is behind them. */
function Axes({ basis, behind }: { basis: CubeBasis; behind: boolean }) {
  const mid = SIZE / 2;
  return (
    <svg className="rw-view-cube__axes" width={SIZE} height={SIZE} aria-hidden>
      {AXES.map(({ axis, dir }) => {
        const [x, y, z] = onScreen(basis, dir);
        // One that points at the viewer, or straight away, has no length to show.
        const l = Math.hypot(x, y);
        if (z < 0 !== behind || l < 0.2) return null;
        const [dx, dy] = [x / l, y / l];
        const out = outlineAt(basis, dx, dy, HALF);
        return (
          <g key={axis} data-axis={axis}>
            <line x1={mid + (behind ? x * HALF : dx * out)} y1={mid + (behind ? y * HALF : dy * out)} x2={mid + dx * (out + REACH)} y2={mid + dy * (out + REACH)} stroke={AXIS_COLORS[axis]} />
            <text x={mid + dx * (out + LETTER)} y={mid + dy * (out + LETTER)} fill={AXIS_COLORS[axis]} textAnchor="middle" dominantBaseline="central">
              {axis}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

export function ViewCube({ basis, onView }: { basis: CubeBasis; onView: (view: StandardView) => void }) {
  const mid = SIZE / 2;
  const view = viewOf(basis);
  return (
    <>
      <div className="rw-view-cube" role="group" aria-label="View cube" data-testid="parts.view-cube" data-view={view ?? "turned"}>
        <div className="rw-view-cube__stage" style={{ width: SIZE, height: SIZE }}>
          <Axes basis={basis} behind />
          {FACES.map((f) => {
            const facing = onScreen(basis, f.normal)[2] > FACING;
            return (
              <button
                key={f.view}
                type="button"
                className="rw-view-cube__face"
                data-testid={`parts.view-cube.${f.view}`}
                data-facing={facing ? "true" : "false"}
                aria-label={`${f.label} view`}
                aria-hidden={facing ? undefined : true}
                tabIndex={facing ? 0 : -1}
                style={{ width: HALF * 2, height: HALF * 2, left: mid - HALF, top: mid - HALF, transform: faceTransform(basis, f, HALF) }}
                onClick={() => onView(f.view)}
              >
                {f.label}
              </button>
            );
          })}
          <Axes basis={basis} behind={false} />
        </div>
      </div>
      <MenuButton label="Standard views" testId="parts.views" className="rw-view-cube__menu" items={STANDARD_VIEWS.map((v) => ({ id: v.id, label: v.label, checked: v.id === view, onSelect: () => onView(v.id) }))}>
        {STANDARD_VIEWS.find((v) => v.id === view)?.label ?? "Views"}
        <Icon name="chevron-down" size={14} />
      </MenuButton>
    </>
  );
}
