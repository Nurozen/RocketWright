/**
 * A bed verdict as its phrases (`FitPart`), joined by ` · `, each with its
 * own icon and tone: `Size fits` with a check in the good tone, `1 of 2
 * pieces hangs above the bed` with an alert in the warning tone. Each phrase
 * wraps whole, like `Phrases`. The text is the verdict's words
 * (`textContent` reads `fitPartsText`). How strongly a tone colours its
 * phrase is the host's to say (`fitPhrases.css`).
 */
import { Fragment } from "react";
import { Icon } from "../../shell/Icon.tsx";
import type { FitPart } from "./model.ts";
import "./fitPhrases.css";

export function FitPhrases({ parts, iconSize = 16 }: { parts: readonly FitPart[]; iconSize?: number }) {
  return (
    <>
      {parts.map((p, k) => (
        <Fragment key={k}>
          {k > 0 && " · "}
          <span className="rw-fit-part rw-phrase" data-tone={p.tone} data-testid="fit.part">
            <Icon name={p.tone === "good" ? "check-circle" : "alert"} size={iconSize} />
            {p.text}
          </span>
        </Fragment>
      ))}
    </>
  );
}
