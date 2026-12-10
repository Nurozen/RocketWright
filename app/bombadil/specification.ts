/**
 * Bombadil specification for the Electron app (`make bombadil`).
 *
 * Crash properties: nothing throws, and the page never ends on a crash screen,
 * a dead connection, or a blank document. Console errors and HTTP 4xx/5xx are
 * not properties:
 * the static server answers 404 for paths the page never requests on purpose,
 * and the GPU viewport logs while it falls back. Rendered text is not checked
 * for "NaN" or "undefined" either: random input lands in project and part
 * names, and error banners print raw messages. Clicks whose range can land
 * on the 3D canvas are dropped; pointer input there drives the camera, not
 * the shell. Bombadil registers every export, so the filtered clicks stay
 * unexported and only `shellActions` is exported.
 */
import { actions, always, eventually } from "@antithesishq/bombadil";
import { isAction } from "@antithesishq/bombadil/actions";
import { type ActionTemplate, extract, weighted } from "@antithesishq/bombadil/browser";
import { clicks, inputs, navigation, scroll } from "@antithesishq/bombadil/browser/defaults/actions";

export { noUncaughtExceptions, noUnhandledPromiseRejections } from "@antithesishq/bombadil/browser/defaults/properties";

const workspaceMounted = extract((state) => state.document.querySelector("[data-testid=workspace]") !== null);

/** The dev project opens straight into the design workspace. */
export const shellMounted = eventually(() => workspaceMounted.current).within(30, "seconds");

/**
 * What the shell is showing. `screen` is true on any top-level screen
 * (AppRoot.tsx): the workspace, Welcome, the startup failure, or the error
 * boundary. While the page connects after a reload it renders nothing.
 */
const shell = extract((state) => {
  const has = (id: string): boolean => state.document.querySelector(`[data-testid="${id}"]`) !== null;
  return {
    screen: has("workspace") || has("welcome") || has("fatal") || has("page.error"),
    crashed: has("page.error"),
    fatal: has("fatal"),
    serverLost: has("connection.lost"),
    engineFailed: has("sidecar.failed"),
  };
});

/** A reload or a project switch may blank the page, but a screen comes back. */
export const screenReturns = always(() => eventually(() => shell.current.screen).within(30, "seconds"));

/** The error boundary only renders after a component threw. */
export const noCrashScreen = always(() => !shell.current.crashed);

/** "RocketWright could not start": the server or the first connection failed. */
export const noStartupFailure = always(() => !shell.current.fatal);

/** Shown only after every reconnect attempt failed: the app server is gone. */
export const serverStaysUp = always(() => !shell.current.serverLost);

/** Shown only after the sidecar failed all of its restarts. */
export const engineStaysUp = always(() => !shell.current.engineFailed);

/** `[left, top, right, bottom]` per visible canvas. A tuple type is not Bombadil's `JSON`. */
const viewports = extract((state): number[][] => {
  const boxes: number[][] = [];
  for (const canvas of state.document.querySelectorAll("[data-testid=viewport-canvas]")) {
    const rect = canvas.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      boxes.push([rect.left, rect.top, rect.right, rect.bottom]);
    }
  }
  return boxes;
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
  for (const box of viewports.current) {
    if (box.length !== 4) continue;
    const left = box[0];
    const top = box[1];
    const right = box[2];
    const bottom = box[3];
    if (left === undefined || top === undefined || right === undefined || bottom === undefined) continue;
    if (overlaps(point.x, left, right) && overlaps(point.y, top, bottom)) return true;
  }
  return false;
}

const shellClicks = clicks.filter((action) => {
  if (isAction(action, "Click")) return !hitsViewport(action.Click.point);
  if (isAction(action, "DoubleClick")) return !hitsViewport(action.DoubleClick.point);
  if (isAction(action, "MouseDrag")) {
    return !hitsViewport(action.MouseDrag.from) && !hitsViewport(action.MouseDrag.to);
  }
  return true;
});

/**
 * Always on offer. A reload leaves a document with nothing to click until the
 * shell mounts, and Bombadil ends the run when no action is available. The
 * default `waitOnce` offers a single wait, and the page can still be blank
 * after it; `screenReturns` is what bounds how long a blank page may last.
 */
const wait = actions<ActionTemplate>(() => ["Wait"]);

export const shellActions = weighted([
  [100, shellClicks],
  [40, inputs],
  [20, scroll],
  [5, navigation],
  [1, wait],
]);
