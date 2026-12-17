/**
 * A line of ` · `-separated phrases (`100.0 × 84.0 × 3.0 mm · 17,520.0 mm³
 * each`) that wraps only between phrases: each phrase moves to the next line
 * whole, so a unit or an "each" never sits alone at the start of a line. A
 * phrase wider than the line still wraps inside itself rather than overflow.
 * The text is unchanged (`textContent` reads the same).
 */
import { Fragment } from "react";
import "./ui.css";

const PHRASE_SEPARATOR = " · ";

export function Phrases({ text }: { text: string }) {
  const parts = text.split(PHRASE_SEPARATOR);
  return (
    <>
      {parts.map((p, k) => (
        <Fragment key={k}>
          {k > 0 && PHRASE_SEPARATOR}
          <span className="rw-phrase">{p}</span>
        </Fragment>
      ))}
    </>
  );
}
