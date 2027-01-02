/**
 * A screw thread in words (`PartThread`), where the Parts page, Fabricate and
 * Quick export tell of one. A cosmetic thread is in no file: whoever makes the
 * part still has to tap or cut it, so that is never left unsaid.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly, Units } from "../../state/types.ts";
import { lengthText } from "./partUnits.ts";

export type PartThread = DeepReadonly<schema.PartThread>;

/** `M6 thread`, `1/4-20 UNC left-handed thread`. */
export const threadName = (t: PartThread): string => `${t.size}${t.left_handed === true ? " left-handed" : ""} thread`;

/** `pitch 1 mm, 12 mm long`. */
export const threadSize = (t: PartThread, units: Units = "mm"): string => `pitch ${lengthText(t.pitch_mm, units)}, ${lengthText(t.length_mm, units)} long`;

/** What is left to do for it; null when the shape has it. */
export const threadToDo = (t: PartThread): string | null => (t.modelled ? null : t.internal ? "still to be tapped" : "still to be cut");
