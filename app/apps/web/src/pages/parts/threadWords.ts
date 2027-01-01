/**
 * A screw thread in words (`PartThread`), where the Parts page, Fabricate and
 * Quick export tell of one. A cosmetic thread is in no file: whoever makes the
 * part still has to tap or cut it, so that is never left unsaid.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";

export type PartThread = DeepReadonly<schema.PartThread>;

const mm = (v: number): string => `${Number(v.toFixed(3))} mm`;

/** `M6 thread`, `1/4-20 UNC left-handed thread`. */
export const threadName = (t: PartThread): string => `${t.size}${t.left_handed === true ? " left-handed" : ""} thread`;

/** `Pitch 1 mm · 12 mm long`. */
export const threadSize = (t: PartThread): string => `Pitch ${mm(t.pitch_mm)} · ${mm(t.length_mm)} long`;

/** What is left to do for it; null when the shape has it. */
export const threadToDo = (t: PartThread): string | null => (t.modelled ? null : t.internal ? "still to be tapped" : "still to be cut");
