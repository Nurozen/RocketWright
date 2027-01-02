/** Over a 3D view: which custom parts are not drawn as themselves, and why. */
import type { UndrawnPart } from "./assembly-model.ts";
import "./undrawnParts.css";

/** Lines shown before the rest are counted. */
const SHOWN = 3;

export function undrawnText(p: Pick<UndrawnPart, "name" | "why" | "box">): string {
  const why = p.why === "pending" ? "is not built yet" : p.why === "cyclic" ? "is made from itself and cannot be built" : "is built, but its shape is not on this computer";
  return `${p.name} ${why}. ${p.box ? `The box is its ${p.why === "missing" ? "" : "last "}size.` : "It is not drawn."}`;
}

/** DOM attributes for a viewport: the parts a box stands in for, and those with nothing to draw. */
export function undrawnAttrs(parts: readonly UndrawnPart[]): Record<string, string> {
  if (parts.length === 0) return {};
  const ids = (box: boolean): string => parts.filter((p) => p.box === box).map((p) => p.id).sort().join(",");
  return { "data-stand-ins": ids(true), "data-not-drawn": ids(false) };
}

export function UndrawnParts({ parts }: { parts: readonly UndrawnPart[] }) {
  if (parts.length === 0) return null;
  const rest = parts.length - SHOWN;
  return (
    <ul className="rw-undrawn" data-testid="vp.undrawn" role="status">
      {parts.slice(0, SHOWN).map((p) => (
        <li key={p.id} data-part={p.id} data-box={String(p.box)}>
          {undrawnText(p)}
        </li>
      ))}
      {rest > 0 && <li>{rest === 1 ? "One more is not drawn as itself." : `${rest} more are not drawn as themselves.`}</li>}
    </ul>
  );
}
