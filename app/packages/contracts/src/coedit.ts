/**
 * A person and an agent on one project: what the app shows of who did what,
 * and of what is going on. The Session is the only one that knows (an agent's
 * calls never pass through the app server), so every type here is one of its
 * own.
 */
import type { HistoryStep } from "./generated/types.ts";

/**
 * `PartStepRecord`, `PartStepFeature`: what one step of the history did to one custom part (`HistoryStep.parts`).
 * `PartStepSize`, `PartStepValue`: a size the step set, and what it was.
 * `PartWriting`: a write to a part that is on its way (`rw://project/writing`).
 * `ProjectCopy`: a copy of the project from before an agent's turn wrote its first (R12.1).
 */
export type { PartStepFeature, PartStepRecord, PartStepSize, PartStepValue, PartWriting, ProjectCopy } from "./generated/types.ts";

/** A history step with what it did to the parts. */
export type WithPartSteps = Pick<HistoryStep, "parts">;
