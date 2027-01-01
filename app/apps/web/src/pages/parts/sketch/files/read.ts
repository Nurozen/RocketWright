/** A drawing somebody made elsewhere, by the name of its file. */
import { MOST, type FileDrawing } from "./curves.ts";
import { readDxf } from "./dxf.ts";
import { readSvg } from "./svg.ts";

/** What the file chooser offers. */
export const TAKES = ".dxf,.svg";

/** `unit`: what a length of 1 in it is to be taken for, mm, in place of what a DXF says. */
export function readDrawing(name: string, text: string, unit?: number): FileDrawing {
  const kind = /\.(\w+)$/.exec(name)?.[1]?.toLowerCase();
  if (kind !== "dxf" && kind !== "svg") throw new Error("Choose a DXF or an SVG file.");
  const got = kind === "dxf" ? readDxf(text, unit) : readSvg(text);
  if (got.curves.length === 0) throw new Error(`There is no curve in it a sketch can take${got.left.length === 0 ? "" : `, only ${got.left.join(", ")}`}.`);
  if (got.curves.length > MOST) throw new Error(`It has ${got.curves.length.toLocaleString("en-US")} curves, and a sketch takes ${MOST.toLocaleString("en-US")} at the most. Bring in a part of it.`);
  return got;
}
