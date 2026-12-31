/**
 * What the agent did to the open part, over its chat: a card for each of its
 * latest steps, with what the step was expected to give and what was measured
 * of it. The numbers are the session's; nothing here is worked out. A step the
 * open conversation tells of has its card there, in its place, and none here.
 */
import { useMemo } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { stepLabel } from "../../shell/model.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { agentMarks, agentSteps, expectedText, measuredText, type AgentMark, type AgentStep } from "./coedit.ts";
import { openThreadSteps } from "../components/thread-history.ts";
import type { PartDoc } from "./model.ts";

/** As many as the pane has room for beside the chat; the history has them all. */
const SHOWN = 3;
const NO_MARKS: ReadonlyMap<string, AgentMark> = new Map();
const NO_STEPS: readonly AgentStep[] = [];

/** Whose the features of the open part are, and the agent's steps on it, newest first. */
export function useAgentWork(store: AppStore, doc: PartDoc | null): { marks: ReadonlyMap<string, AgentMark>; steps: readonly AgentStep[] } {
  const history = useAppState(store, (s) => s.project.snapshot?.history ?? null);
  const seen = useAppState(store, (s) => s.parts.seen);
  const part = doc?.part ?? null;
  const features = doc?.features;
  return useMemo(
    () => (part === null || history === null ? { marks: NO_MARKS, steps: NO_STEPS } : { marks: agentMarks(history, part, seen, features ?? []), steps: agentSteps(history, part, seen) }),
    [history, seen, part, features],
  );
}

/** The steps the open conversation shows itself. */
function useTold(store: AppStore): ReadonlySet<number> {
  const history = useAppState(store, (s) => s.project.snapshot?.history?.steps ?? null);
  const lecturn = useAppState(store, (s) => s.chat.lecturn);
  return useMemo(() => new Set(openThreadSteps(history ?? [], { lecturn }, null).flatMap((i) => (i.baseline ? [] : [i.seq]))), [history, lecturn]);
}

export function AgentSteps({ store }: { store: AppStore }) {
  const open = useAppState(store, (s) => s.parts.open);
  const read = useAppState(store, (s) => s.parts.doc);
  const doc = read?.part === open ? read : null;
  const work = useAgentWork(store, doc);
  const told = useTold(store);
  const steps = work.steps.filter((s) => !told.has(s.step.seq));
  if (doc === null || steps.length === 0) return null;
  return (
    <section className="rw-agent-steps" data-testid="parts.agent-steps" aria-label={`What the agent did to ${doc.name}`}>
      {steps.slice(0, SHOWN).map((s, i) => (
        <StepCard key={s.step.id} store={store} of={s} doc={doc} open={i === 0} />
      ))}
    </section>
  );
}

function StepCard({ store, of: { step, record, newest }, doc, open }: { store: AppStore; of: AgentStep; doc: PartDoc; open: boolean }) {
  const units = useAppState(store, (s) => s.ui.units);
  const expect = record?.expect ?? null;
  // The part has not been changed since the newest step, so its numbers are the step's.
  const numbers = record?.numbers ?? (newest && doc.state === "current" ? (doc.numbers ?? null) : null);
  const expected = expect === null ? "" : expectedText(expect, units);
  const failed = (record?.problems ?? []).length > 0;
  return (
    <details className="rw-agent-step" data-testid="parts.agent-step" data-step={step.seq} open={open}>
      <summary className="rw-agent-step__head">
        <Icon name={failed ? "alert" : "check-circle"} size={18} className={failed ? "rw-agent-step__alert" : "rw-agent-step__done"} />
        <span className="rw-agent-step__title">{step.title}</span>
        <span className="rw-agent-step__number">Step {stepLabel(step.seq)}</span>
      </summary>
      <dl className="rw-agent-step__rows">
        {expected !== "" && <Row id="expected" title="Expected" text={expected} />}
        {numbers !== null ? <Row id="measured" title="Measured" text={measuredText(numbers, expect, units)} /> : newest && doc.state !== "current" && doc.state !== "failed" ? <Row id="measured" title="Measured" text="Building the part…" /> : null}
        {record?.problems != null && <Row id="problems" title="New issues" text={failed ? record.problems.map((p) => p.message).join(" ") : "None"} />}
      </dl>
    </details>
  );
}

function Row({ id, title, text }: { id: string; title: string; text: string }) {
  return (
    <div className="rw-agent-step__row" data-row={id}>
      <dt>{title}</dt>
      <dd>{text}</dd>
    </div>
  );
}
