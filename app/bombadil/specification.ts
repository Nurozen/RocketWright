/**
 * Bombadil specification for the Electron app (`make bombadil`).
 *
 * Crash properties only. Console errors and HTTP 4xx/5xx are not properties:
 * the static server answers 404 for paths the page never requests on purpose,
 * and the GPU viewport logs while it falls back. Clicks whose range can land
 * on the 3D canvas are dropped; pointer input there drives the camera, not
 * the shell. Bombadil registers every export, so the filtered clicks stay
 * unexported and only `shellActions` is exported.
 */
import { eventually } from "@antithesishq/bombadil";
import { isAction } from "@antithesishq/bombadil/actions";
import { extract, weighted } from "@antithesishq/bombadil/browser";
import { clicks, inputs, navigation, scroll } from "@antithesishq/bombadil/browser/defaults/actions";

export { noUncaughtExceptions, noUnhandledPromiseRejections } from "@antithesishq/bombadil/browser/defaults/properties";

const workspaceMounted = extract((state) => state.document.querySelector("[data-testid=workspace]") !== null);

/** The dev project opens straight into the design workspace. */
export const shellMounted = eventually(() => workspaceMounted.current).within(30, "seconds");

/** `[left, top, right, bottom]`. A tuple type is not Bombadil's `JSON`. */
const viewport = extract((state): number[] | null => {
  const canvas = state.document.querySelector("[data-testid=viewport-canvas]");
  if (canvas === null) return null;
  const rect = canvas.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return null;
  return [rect.left, rect.top, rect.right, rect.bottom];
});

type Coord = number | [number, number];

/** A concrete point or a generated range overlaps the canvas. */
function overlaps(value: Coord, min: number, max: number): boolean {
  if (typeof value === "number") return value >= min && value <= max;
  const [start, end] = value;
  const lo = Math.min(start, end);
  const hi = Math.max(start, end);
  return hi >= min && lo <= max;
}

function hitsViewport(point: { x: Coord; y: Coord }): boolean {
  const box = viewport.current;
  if (box === null || box.length !== 4) return false;
  const left = box[0];
  const top = box[1];
  const right = box[2];
  const bottom = box[3];
  if (left === undefined || top === undefined || right === undefined || bottom === undefined) return false;
  return overlaps(point.x, left, right) && overlaps(point.y, top, bottom);
}

const shellClicks = clicks.filter((action) => {
  if (isAction(action, "Click")) return !hitsViewport(action.Click.point);
  if (isAction(action, "DoubleClick")) return !hitsViewport(action.DoubleClick.point);
  if (isAction(action, "MouseDrag")) {
    return !hitsViewport(action.MouseDrag.from) && !hitsViewport(action.MouseDrag.to);
  }
  return true;
});

export const shellActions = weighted([
  [100, shellClicks],
  [40, inputs],
  [20, scroll],
  [5, navigation],
]);
