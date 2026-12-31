/**
 * A person and an agent on one project: what the app shows of who did what,
 * and of what is going on. The Session is the only one that knows (an agent's
 * calls never pass through the app server), and it says none of this yet: each
 * type here is what the app reads when it does, so all of it is optional or
 * behind a call that may be refused.
 */
import type { HistoryStep, Origin } from "./generated/types.ts";

/** What one step of the history did to one custom part (`HistoryStep.parts`), as the session records it. */
export type { PartStepFeature, PartStepRecord } from "./generated/types.ts";

/** A history step with what it did to the parts. */
export type WithPartSteps = Pick<HistoryStep, "parts">;

/** A write to a part that is on its way: from when its call begins until it is written or refused. */
export interface PartWriting {
  part: string;
  origin: Origin;
  thread?: string | null;
}

/** A copy of the project's files from before an agent's turn wrote its first (R12.1). */
export interface ProjectCopy {
  id: string;
  /** RFC 3339. */
  ts: string;
  thread?: string | null;
  /** The last step of the history when it was taken; absent before the first. */
  step?: number | null;
}
