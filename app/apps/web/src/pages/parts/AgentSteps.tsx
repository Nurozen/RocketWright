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
import type { Units } from "../../state/types.ts";
import { agentMarks, agentSteps, expectedText, measuredText, pickedUp, pickedUpText, type AgentMark, type AgentStep, type PickedUp } from "./coedit.ts";
import { openThreadSteps } from "../components/thread-history.ts";
import type { PartDoc } from "./model.ts";
import { usePartsUi, type PartsUi } from "./partsUi.ts";
import { lengthText } from "./partUnits.ts";
import { sectionPicture, type SectionPicture } from "./section.ts";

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

/** The person's change the agent went on from, while its step after it is the newest. */
export function usePickedUp(store: AppStore, part: string | null): PickedUp | null {
  const history = useAppState(store, (s) => s.project.snapshot?.history ?? null);
  const seen = useAppState(store, (s) => s.parts.seen);
  return useMemo(() => (part === null || history === null ? null : pickedUp(history, part, seen)), [history, seen, part]);
}

/** The section through what the newest step made, once that shape is on the canvas. */
function useSection(ui: PartsUi, doc: PartDoc | null, step: AgentStep | undefined): SectionPicture | null {
  const { whole } = usePartsUi(ui);
  const made = step?.newest === true ? (step.record?.features ?? []).flatMap((f) => (f.change === "added" || f.change === "changed" ? [f.id] : [])).join() : "";
  const ready = whole !== null && doc !== null && whole.part === doc.part && doc.state === "current" ? whole : null;
  return useMemo(() => {
    const own = new Set(made.split(","));
    return ready === null || made === "" ? null : sectionPicture(ready.bodies, (body, face) => own.has(ready.makerOf(body, face) ?? ""));
  }, [ready, made]);
}

export function AgentSteps({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const open = useAppState(store, (s) => s.parts.open);
  const read = useAppState(store, (s) => s.parts.doc);
  const doc = read?.part === open ? read : null;
  const work = useAgentWork(store, doc);
  const told = useTold(store);
  const units = useAppState(store, (s) => s.ui.units);
  const steps = work.steps.filter((s) => !told.has(s.step.seq));
  const newest = work.steps[0];
  const picture = useSection(ui, doc, newest);
  const picked = usePickedUp(store, doc?.part ?? null);
  // Its card is in the conversation, which cannot show the part: the picture goes over it.
  const apart = picture !== null && newest !== undefined && told.has(newest.step.seq);
  if (doc === null || (steps.length === 0 && !apart && picked === null)) return null;
  return (
    <section className="rw-agent-steps" data-testid="parts.agent-steps" aria-label={`What the agent did to ${doc.name}`}>
      {steps.slice(0, SHOWN).map((s, i) => (
        <StepCard key={s.step.id} store={store} of={s} doc={doc} open={i === 0} picture={s === newest ? picture : null} />
      ))}
      {apart && (
        <figure className="rw-agent-section" data-testid="parts.agent-section">
          <Section of={picture} name={doc.name} />
          <figcaption>
            <span className="rw-agent-section__title">{newest!.step.title}</span>
            <span>{sectionText(picture, units)}</span>
          </figcaption>
        </figure>
      )}
      {picked !== null && (
        <p className="rw-agent-picked" data-testid="parts.agent-picked" data-step={picked.step.seq}>
          <Icon name="hand" size={18} />
          <span>{pickedUpText(picked)}. The agent picked up your change.</span>
        </p>
      )}
    </section>
  );
}

const sectionText = (p: SectionPicture, units: Units): string => `Section across ${p.axis} at ${lengthText(Number(p.at.toFixed(1)), units)}`;

/** The cut part, what the step made of it in the agent's colour. */
function Section({ of, name }: { of: SectionPicture; name: string }) {
  const { min, max } = of.box;
  const pad = 0.04 * Math.max(max[0] - min[0], max[1] - min[1]);
  const at = (p: readonly [number, number]): string => `${p[0].toFixed(3)} ${(-p[1]).toFixed(3)}`;
  const path = (lines: readonly (readonly [readonly [number, number], readonly [number, number]])[]): string => lines.map(([a, b]) => `M${at(a)}L${at(b)}`).join("");
  return (
    <svg className="rw-agent-section__drawing" viewBox={`${min[0] - pad} ${-max[1] - pad} ${max[0] - min[0] + 2 * pad} ${max[1] - min[1] + 2 * pad}`} role="img" aria-label={`Section of ${name}, across ${of.axis}`} data-testid="parts.agent-section.drawing">
      <path className="rw-agent-section__hatch" d={path(of.hatch)} />
      <path className="rw-agent-section__line" d={path(of.lines.filter((l) => !l.own).map((l) => [l.a, l.b]))} />
      <path className="rw-agent-section__own" d={path(of.lines.filter((l) => l.own).map((l) => [l.a, l.b]))} />
    </svg>
  );
}

function StepCard({ store, of: { step, record, newest }, doc, open, picture }: { store: AppStore; of: AgentStep; doc: PartDoc; open: boolean; picture: SectionPicture | null }) {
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
        {picture !== null && (
          <div className="rw-agent-step__picture">
            <Section of={picture} name={doc.name} />
            <span>{sectionText(picture, units)}</span>
          </div>
        )}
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
