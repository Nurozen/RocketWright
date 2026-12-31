/** How wide a label's text is in the view's own type, so that what goes with a name stands right beside it. Undefined where text cannot be measured (tests without a canvas). */

let pen: CanvasRenderingContext2D | null | undefined;
const known = new Map<string, number>();

export function textWidth(text: string): number | undefined {
  const had = known.get(text);
  if (had !== undefined) return had;
  if (pen === undefined) {
    try {
      pen = document.createElement("canvas").getContext("2d");
    } catch {
      pen = null;
    }
  }
  if (pen === null) return undefined;
  const css = getComputedStyle(document.documentElement);
  const token = (name: string, other: string) => css.getPropertyValue(name).trim() || other;
  pen.font = `${token("--rw-font-weight-regular", "400")} ${token("--rw-font-size-body", "14px")} ${token("--rw-font-sans", "sans-serif")}`;
  const { width } = pen.measureText(text);
  // Before the page's own type is in, the width is another's.
  if (document.fonts?.status === "loaded") known.set(text, width);
  return width;
}
