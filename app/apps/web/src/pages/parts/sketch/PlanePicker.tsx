/** A new sketch asks where it lies: a flat face is picked in the view, a plane by name here or in the list. */
import { useEffect, useRef } from "react";
import { useAppState, type AppStore } from "../../../state/store.ts";
import { Icon } from "../../../shell/Icon.tsx";
import { overlayOpen } from "../../assembly/partOps.ts";
import { barIndex } from "../../../state/slices/partFeatures.ts";
import type { PartDoc } from "../model.ts";
import { pageKey } from "../PartPicking.tsx";
import { refOptions } from "../refWords.ts";

export function PlanePicker({ store, doc }: { store: AppStore; doc: PartDoc }) {
  const bar = useAppState(store, (s) => s.parts.bar);
  const first = useRef<HTMLButtonElement>(null);
  const above = doc.features.slice(0, barIndex(doc.features, bar) + 1);
  const options = refOptions(["plane", "frame"], false, { doc, above, bodies: [], components: [], parts: [], naming: null });
  useEffect(() => first.current?.focus(), []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key !== "Escape" || e.defaultPrevented || !pageKey(e) || overlayOpen(document)) return;
      e.preventDefault();
      store.getState().parts.cancelSketch();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [store]);
  return (
    <section className="rw-sketch__planes" data-testid="sketch.planes" aria-label="Where the sketch goes">
      <h3>Choose where to draw</h3>
      <p>{doc.features.length === 0 ? "Pick one of the planes the part starts from." : "Pick a flat face of the part, or a plane:"}</p>
      <ul>
        {options.map((o, i) => (
          <li key={o.label}>
            <button ref={i === 0 ? first : undefined} type="button" className="rw-button" data-testid="sketch.planes.item" onClick={() => store.getState().parts.sketchOn(o.refs[0]!)}>
              <Icon name={"frame" in o.refs[0]! ? "mate-frame" : "plane"} size={18} />
              {o.label}
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
