/** Above the view while a sketch is open: which it is, where it lies, and the way out of it. After one was cancelled, the way back. */
import { Icon } from "../../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../../state/store.ts";
import { byAgent, stepsOn } from "../coedit.ts";
import { Banner } from "../../../ui/Banner.tsx";
import { DiagnosticText } from "../../../ui/DiagnosticText.tsx";
import type { Ref } from "../featureForm.ts";
import { refWords } from "../refWords.ts";
import { confirm } from "./commands.ts";
import { usePartsUi, type PartsUi } from "../partsUi.ts";
import { kindIcon, type PartDoc } from "../model.ts";
import { isShut } from "./model.ts";

/** What a sketch lies on, in words. */
export const planeWords = (on: Ref, doc: PartDoc, naming: ReturnType<PartsUi["get"]>["naming"]): string => refWords(on, { doc, above: doc.features, bodies: [], components: [], parts: [], naming });

export function SketchBar({ store, ui, doc }: { store: AppStore; ui: PartsUi; doc: PartDoc | null }) {
  const sketch = useAppState(store, (s) => s.parts.sketch);
  const cancelled = useAppState(store, (s) => s.parts.cancelled);
  const busy = useAppState(store, (s) => s.parts.busy);
  const last = useAppState(store, (s) => (s.parts.sketch === null ? undefined : stepsOn(s.project.snapshot?.history, s.parts.sketch.part).at(-1)));
  const { naming } = usePartsUi(ui);
  const parts = () => store.getState().parts;
  if (sketch === null) {
    if (cancelled === null || cancelled.part !== doc?.part) return null;
    return (
      <Banner
        testId="sketch.cancelled"
        className="rw-part-docs__banner"
        onDismiss={() => parts().dismissCancelled()}
        action={
          <button type="button" className="rw-button rw-button--small" data-testid="sketch.restore" onClick={() => parts().restoreSketch()}>
            Restore
          </button>
        }
      >
        What you drew in {cancelled.name} was not saved.
      </Banner>
    );
  }
  const { refused } = sketch;
  const fresh = sketch.feature === null;
  const shut = isShut(sketch);
  const gone = !fresh && doc !== null && !doc.features.some((f) => f.id === sketch.feature);
  return (
    <>
      <div className="rw-sketch-bar" data-testid="sketch.bar" data-feature={sketch.feature ?? undefined} role="group" aria-label={`Editing ${sketch.name}`}>
        <h2 className="rw-sketch-bar__title" title={sketch.name}>
          <Icon name={kindIcon("sketch")} size={20} />
          <span>{sketch.name}</span>
        </h2>
        {sketch.fields !== null && doc !== null && (
          <span className="rw-sketch-bar__on" data-testid="sketch.plane" title={planeWords(sketch.fields.on, doc, naming)}>
            on {planeWords(sketch.fields.on, doc, naming).replace(/^(Top|Front|Right) plane/, (s) => `the ${s.toLowerCase()}`)}
          </span>
        )}
        <span className="rw-sketch-bar__steps">
          <button type="button" className="rw-icon-button" data-testid="sketch.undo" aria-label="Undo in the sketch" title="Undo in the sketch" disabled={sketch.past.length === 0 || shut} onClick={() => parts().undoDraw()}>
            <Icon name="undo" size={18} />
          </button>
          <button type="button" className="rw-icon-button" data-testid="sketch.redo" aria-label="Redo in the sketch" title="Redo in the sketch" disabled={sketch.future.length === 0 || shut} onClick={() => parts().redoDraw()}>
            <Icon name="redo" size={18} />
          </button>
        </span>
        <span className="rw-sketch-bar__end">
          <span className="rw-sketch-bar__mode">{fresh ? "New sketch" : "Editing"}</span>
          <button type="button" className="rw-button rw-button--primary" data-testid="sketch.confirm" title="Save the drawing (Ctrl+Enter)" disabled={busy || sketch.fields === null || shut} onClick={() => void confirm({ store, ui: ui.sketch })}>
            <Icon name={busy ? "spinner" : "check"} size={16} className={busy ? "rw-spin" : undefined} />
            Confirm
          </button>
          <button type="button" className="rw-button" data-testid="sketch.cancel" title={sketch.saving ? "The sketch is being saved" : "Leave the sketch as it was"} disabled={sketch.saving} onClick={() => parts().cancelSketch()}>
            <Icon name="close" size={16} />
            Cancel
          </button>
        </span>
      </div>
      {sketch.stale && (
        <Banner
          tone="warning"
          urgent
          testId="sketch.stale"
          className="rw-part-docs__banner"
          action={
            <>
              <button type="button" className="rw-button rw-button--small" data-testid="sketch.reapply" onClick={() => parts().reapplySketch()}>
                Re-apply
              </button>
              <button type="button" className="rw-button rw-button--quiet rw-button--small" data-testid="sketch.discard" onClick={() => parts().cancelSketch()}>
                Discard
              </button>
            </>
          }
        >
          <strong>Out of date.</strong> {last !== undefined && byAgent(last) ? "The agent changed this part" : "This part changed"} while this was open{gone ? `, and ${sketch.name} is gone. What you drew can be made as a new sketch.` : ". What you drew is kept."}
        </Banner>
      )}
      {refused !== null && (
        <Banner tone="danger" testId="sketch.refused" className="rw-part-docs__banner" onDismiss={() => parts().clearSketchError()}>
          {refused.would.length > 0 ? (
            <>
              <strong>It would leave {refused.would.length === 1 ? "a later feature" : `${refused.would.length} later features`} broken.</strong> <DiagnosticText text={refused.would.join(" ")} />
            </>
          ) : (
            <strong>The sketch was not saved.</strong>
          )}
          {refused.force && (
            <button type="button" className="rw-part-link rw-part-docs__force" data-testid="sketch.force" onClick={() => void parts().confirmSketch(true)}>
              Save it with the {refused.would.length > 1 ? "errors" : "error"}
            </button>
          )}
        </Banner>
      )}
    </>
  );
}
