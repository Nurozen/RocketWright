/**
 * A person and an agent on one project: what the app shows of who did what,
 * and of what is going on. The Session is the only one that knows (an agent's
 * calls never pass through the app server), and it says none of this yet: each
 * type here is what the app reads when it does, so all of it is optional or
 * behind a call that may be refused.
 */
import type { Diagnostic, Origin, PartExpect, PartFeatureChange, PartNumbers } from "./generated/types.ts";

/** What one step of the history did to one custom part (`HistoryStep.parts`). */
export interface PartStepRecord {
  part: string;
  /** Features the call added, changed or deleted; not those that only came out otherwise. */
  features: Pick<PartFeatureChange, "id" | "name" | "change">[];
  /** The part once the step was written. */
  numbers?: PartNumbers | null;
  /** The call's `expect`, as it was sent. */
  expect?: PartExpect | null;
  /** Problems that were not there before the step. */
  problems?: Diagnostic[];
}

/** A history step with what it did to the parts. */
export interface WithPartSteps {
  parts?: PartStepRecord[] | null;
}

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
