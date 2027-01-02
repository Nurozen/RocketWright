/**
 * Who did what to a part: which features are the agent's, what each of its
 * steps changed, and what was expected and measured of it.
 *
 * A step says that itself where the session recorded it (`PartStepRecord`).
 * Where it did not, the page goes by what it saw: its own edits by their
 * answers, and an agent's by how the document differs from the one read
 * before (`noticed`). What neither tells stays unmarked; a feature is never
 * guessed to be the agent's.
 */
import type { HistoryStep, PartStepRecord, PartStepSize, PartStepValue, PartWriting, Revision, schema, WithPartSteps } from "@rw/contracts";
import { restoreTarget } from "../../shell/undo.ts";
import type { DeepReadonly, Units } from "../../state/index.ts";
import type { PartDoc, PartFeature } from "./model.ts";
import { angleText, lengthText, volumeText } from "./partUnits.ts";

export type Step = DeepReadonly<HistoryStep & WithPartSteps>;
type History = { readonly steps: readonly Step[]; readonly revisions: readonly DeepReadonly<Revision>[] } | null | undefined;
/** Records the page made itself, by step (`step:4`). */
export type SeenSteps = Readonly<Record<string, DeepReadonly<PartStepRecord>>>;

export const byAgent = (step: Pick<Step, "origin">): boolean => step.origin === "mcp";
export const stepKey = (seq: number): string => `step:${seq}`;

const inOrder = (steps: readonly Step[]): Step[] => [...steps].sort((a, b) => a.seq - b.seq);
const touches = (step: Step, part: string): boolean => step.parts?.some((p) => p.part === part) === true || step.files.some((f) => f.path === `parts/${part}.part.toml`);

/** The steps that changed the part, oldest first. A fill is nobody's: it writes down what the part came out as. */
export function stepsOn(history: History, part: string): Step[] {
  return inOrder(history?.steps ?? []).filter((s) => s.kind !== "fill" && touches(s, part));
}

/** What the step did to the part: the session's word, else what the page saw. The session says of an edit only the problems it made: none said is none. */
export function recordOf(step: Step, part: string, seen: SeenSteps): DeepReadonly<PartStepRecord> | null {
  const told = step.parts?.find((p) => p.part === part);
  if (told !== undefined) return told.problems === undefined && step.tool === "part_edit" ? { ...told, problems: [] } : told;
  const saw = seen[stepKey(step.seq)];
  return saw?.part === part ? saw : null;
}

// ---- whose each feature is ----------------------------------------------------------

export type Author = "agent" | "person";

/** Going back to a snapshot is the person's wish and nobody's work on the part: whose the features in it are, the step does not say. */
const fromSnapshot = (step: Step): boolean => step.tool === "snapshot_restore";

/** Whose work on a part the step is; null when nobody can tell. Not to be asked of a step that goes back to another (`restoreTarget`). */
export const authorOf = (step: Step): Author | null => (fromSnapshot(step) ? null : byAgent(step) ? "agent" : "person");

interface Made {
  by: Author | null;
  /** Who changed it last. */
  last: Author | null;
}
interface Work {
  of: ReadonlyMap<string, Made>;
  /** Whose every other feature is: one author's while nobody else has touched the part, null once that is not known. */
  rest: Author | null;
}

/** What the agent has to do with a feature; the person's own, and those nobody can tell of, are not in it. */
export type AgentMark = "made" | "changed";

/** The features that are the agent's: the last to make or change them was the agent. */
export function agentMarks(history: History, part: string, seen: SeenSteps, features: readonly Pick<PartFeature, "id">[]): ReadonlyMap<string, AgentMark> {
  const revisions = history?.revisions ?? [];
  let now: Work | null = null;
  const at = new Map<number, Work | null>();
  for (const step of inOrder(history?.steps ?? [])) {
    if (step.kind !== "fill" && touches(step, part)) {
      const back = restoreTarget(step, revisions);
      const rec = recordOf(step, part, seen);
      if (back !== null) now = at.get(back) ?? { of: new Map(), rest: null };
      else {
        const author = authorOf(step);
        const file = step.files.find((f) => f.path === `parts/${part}.part.toml`);
        const was: Work = now ?? { of: new Map(), rest: file?.status === "A" ? author : null };
        now = rec === null ? unsaid(was, author) : told(was, author, rec);
      }
    }
    at.set(step.seq, now);
  }
  const out = new Map<string, AgentMark>();
  for (const { id } of features) {
    const m: Made = now?.of.get(id) ?? { by: now?.rest ?? null, last: now?.rest ?? null };
    if (m.last === "agent") out.set(id, m.by === "agent" ? "made" : "changed");
  }
  return out;
}

/** A step that does not say what it changed: what another author had may be theirs now, or not. */
function unsaid(was: Work, author: Author | null): Work {
  if (was.rest === author && [...was.of.values()].every((m) => m.last === author)) return was;
  return { of: new Map([...was.of].map(([id, m]) => [id, { by: m.by, last: m.last === author ? author : null }])), rest: was.rest === author ? author : null };
}

function told(was: Work, author: Author | null, rec: DeepReadonly<PartStepRecord>): Work {
  const of = new Map(was.of);
  for (const f of rec.features) {
    if (f.change === "added") of.set(f.id, { by: author, last: author });
    else if (f.change === "changed") of.set(f.id, { by: of.get(f.id)?.by ?? was.rest, last: author });
    else if (f.change === "deleted") of.delete(f.id);
  }
  return { of, rest: was.rest };
}

// ---- what the page saw for itself -----------------------------------------------------

/** The part as the page last read it, and the history it was read with. */
export interface Seen {
  doc: PartDoc;
  seq: number;
}

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
const off = (f: PartFeature): boolean => f.status === "suppressed";

/** What a person would say was done to the features between two readings; not what merely came out otherwise. */
export function changesBetween(was: PartDoc, now: PartDoc): PartStepRecord["features"] {
  const old = new Map(was.features.map((f) => [f.id, f]));
  const there = new Set(now.features.map((f) => f.id));
  return [
    ...now.features.flatMap((f): PartStepRecord["features"] => {
      const o = old.get(f.id);
      if (o === undefined) return [{ id: f.id, name: f.name, change: "added" }];
      return o.name === f.name && off(o) === off(f) && same(o.fields ?? {}, f.fields ?? {}) ? [] : [{ id: f.id, name: f.name, change: "changed" }];
    }),
    ...was.features.filter((f) => !there.has(f.id)).map((f) => ({ id: f.id, name: f.name, change: "deleted" as const })),
  ];
}

/**
 * The record of what an agent did since `was`, under the last of its steps;
 * null when it did nothing, when the session says it itself, or when somebody
 * whose changes are not known wrote in between.
 */
export function noticed(was: Seen, doc: PartDoc, history: History, seen: SeenSteps): { step: number; record: PartStepRecord } | null {
  const since = stepsOn(history, doc.part).filter((s) => s.seq > was.seq);
  const known = since.filter((s) => recordOf(s, doc.part, seen) !== null);
  const agents = since.filter((s) => !known.includes(s));
  const last = agents.at(-1);
  if (last === undefined || !agents.every(byAgent)) return null;
  // What the page's own edit did since then is not the agent's.
  const later = new Set(known.filter((s) => s.seq > last.seq).flatMap((s) => recordOf(s, doc.part, seen)!.features.map((f) => f.id)));
  return { step: last.seq, record: { part: doc.part, features: changesBetween(was.doc, doc).filter((f) => !later.has(f.id)) } };
}

/** The one number a step changed of a feature, as the document writes it: `15 mm`. */
export interface Resized {
  was: string;
  now: string;
}
/** The numbers the page saw change, by step (`step:4`) and then by feature. A step's record has none of them. */
export type SeenSizes = Readonly<Record<string, Readonly<Record<string, Resized>>>>;

const QUANTITY = /^-?\d+(\.\d+)?( ?(mm|cm|m|in|deg|°))?$/;
type Item = Readonly<Record<string, unknown>>;

/** The number that is all a person would say is other in the feature; null when it is more than one, or something else. */
export function resized(was: PartFeature, now: PartFeature): Resized | null {
  // A drawing's points move with its dimensions: what was done to it is the dimension.
  const sizes = (f: PartFeature): Map<string, unknown> =>
    f.kind === "sketch"
      ? new Map(((f.fields?.["dimensions"] ?? []) as Item[]).map((d, i) => [String(d["id"] ?? d["name"] ?? i), d["value"]]))
      : new Map(Object.entries(f.fields ?? {}));
  if (was.kind !== now.kind || was.name !== now.name || off(was) !== off(now)) return null;
  const [old, all] = [sizes(was), sizes(now)];
  const other = [...new Set([...old.keys(), ...all.keys()])].filter((k) => !same(old.get(k), all.get(k)));
  const [a, b] = [old.get(other[0] ?? ""), all.get(other[0] ?? "")];
  return other.length === 1 && typeof a === "string" && typeof b === "string" && QUANTITY.test(a) && QUANTITY.test(b) ? { was: a, now: b } : null;
}

/** What the one step since `was` changed in number; null when there were more, or none. */
export function sizesSince(was: Seen, doc: PartDoc, history: History): { step: number; sizes: Record<string, Resized> } | null {
  const [step, ...more] = stepsOn(history, doc.part).filter((s) => s.seq > was.seq);
  if (step === undefined || more.length > 0) return null;
  const old = new Map(was.doc.features.map((f) => [f.id, f]));
  const sizes = Object.fromEntries(
    doc.features.flatMap((f): [string, Resized][] => {
      const o = old.get(f.id);
      const size = o === undefined ? null : resized(o, f);
      return size === null ? [] : [[f.id, size]];
    }),
  );
  return Object.keys(sizes).length === 0 ? null : { step: step.seq, sizes };
}

/** What the person did to the part that the agent then went on from. */
export interface PickedUp {
  step: Step;
  features: DeepReadonly<PartStepRecord>["features"];
  /** The parameters, where no feature was changed itself. */
  params?: readonly string[];
  /** The number that was changed, where it is one and is known. */
  size?: Resized;
}

/** The one size of a record, in the project's units; null for none, several, or an expression that came to nothing. */
function saidSize(sizes: DeepReadonly<PartStepSize[]> | undefined, units: Units): Resized | null {
  const [s, ...more] = sizes ?? [];
  if (s === undefined || more.length > 0) return null;
  const text = ({ value: v }: DeepReadonly<PartStepValue>): string | null => (v == null ? null : s.kind === "length" ? lengthText(v, units) : s.kind === "angle" ? angleText(v) : String(Number(v.toFixed(4))));
  const [was, now] = [text(s.from), text(s.to)];
  return was === null || now === null ? null : { was, now };
}

/**
 * The person's last step on the part when the agent's came after it and
 * nothing has since. What they only added counts where the agent had already
 * been at work: before that there was nothing of the agent's to change.
 */
export function pickedUp(history: History, part: string, seen: SeenSteps, sizes: SeenSizes = {}, units: Units = "mm"): PickedUp | null {
  const steps = stepsOn(history, part);
  const at = steps.findLastIndex((s) => !byAgent(s));
  const step = steps[at];
  if (step?.origin !== "ui" || at === steps.length - 1 || fromSnapshot(step) || restoreTarget(step, history?.revisions ?? []) !== null) return null;
  const record = recordOf(step, part, seen);
  const all = (record?.features ?? []).filter((f) => f.change !== "rebuilt" && f.change !== "moved");
  const changed = all.filter((f) => f.change !== "added");
  const features = changed.length > 0 ? changed : steps.slice(0, at).some(byAgent) ? all : [];
  const params = record?.params ?? [];
  if (features.length === 0) {
    if (params.length === 0) return null;
    const size = saidSize(params, units);
    return { step, features, params: params.map((p) => p.name), ...(size === null ? {} : { size }) };
  }
  // The session's word; of a step it says no sizes of, what the page saw.
  const [only] = features;
  const size = features.length > 1 ? null : only!.sizes === undefined ? sizes[stepKey(step.seq)]?.[only!.id] : saidSize(only!.sizes, units);
  return { step, features, ...(size == null ? {} : { size }) };
}

/** "from 15 to 23 mm", and both units where they are not the same. */
export function sizeText({ was, now }: Resized): string {
  const unit = (s: string): string => s.replace(/^-?[\d.,]+ ?/, "");
  return `from ${unit(was) === unit(now) ? was.slice(0, was.length - unit(was).length).trimEnd() : was} to ${now}`;
}

/** "You changed Wire hole position", and "…, from 15 to 23 mm" where that is all it was. */
export function pickedUpText({ features, params = [], size }: PickedUp): string {
  const [first, ...rest] = [...features.map((f) => f.name), ...params];
  const verb = { added: "added", changed: "changed", deleted: "deleted" }[features[0]?.change as string] ?? "changed";
  return `You ${verb} ${first!}${rest.length === 0 ? "" : ` and ${rest.length} more`}${size === undefined ? "" : `, ${sizeText(size)}`}`;
}

type Problems = NonNullable<PartStepRecord["problems"]>;
/** The problems of `now` that `was` did not have. */
export function newProblems(was: PartDoc, now: PartDoc): Problems {
  const key = (d: { code: string; message: string; path?: string | null | undefined }): string => `${d.code} ${d.path ?? ""} ${d.message}`;
  const had = new Set((was.diagnostics ?? []).map(key));
  return (now.diagnostics ?? []).filter((d) => !had.has(key(d))) as Problems;
}

// ---- in words -------------------------------------------------------------------------

/** An agent's call on the part is on its way to be written. */
export const agentWriting = (writing: readonly DeepReadonly<PartWriting>[] | undefined, part: string | null): boolean => (writing ?? []).some((w) => w.part === part && w.origin === "mcp");

const bodies = (n: number): string => `${n} ${n === 1 ? "body" : "bodies"}`;
const sizes = (v: readonly number[], units: Units): string => `${v.map((x) => lengthText(x, units).replace(` ${units}`, "")).join(" × ")} ${units}`;
const corner = (v: readonly number[], units: Units): string => `(${v.map((x) => lengthText(x, units).replace(` ${units}`, "")).join(", ")}) ${units}`;

/** "1 body · about 42400 mm³" */
export function expectedText(e: DeepReadonly<schema.PartExpect>, units: Units): string {
  const out: string[] = [];
  if (e.bodies != null) out.push(bodies(e.bodies));
  if (e.volume_mm3 != null) out.push(`about ${volumeText(e.volume_mm3, units)}`);
  if (e.size_mm != null) out.push(sizes(e.size_mm, units));
  if (e.min_mm != null) out.push(`from ${corner(e.min_mm, units)}`);
  if (e.max_mm != null) out.push(`to ${corner(e.max_mm, units)}`);
  return out.join(" · ");
}

/** The same quantities as measured: always the bodies and the volume, and the rest where it was expected. */
export function measuredText(n: DeepReadonly<schema.PartNumbers>, e: DeepReadonly<schema.PartExpect> | null, units: Units): string {
  const out = [bodies(n.bodies)];
  if (n.bodies > 0) {
    out.push(volumeText(n.volume_mm3, units));
    if (e?.size_mm != null) out.push(sizes(n.max_mm.map((x, i) => x - n.min_mm[i]!), units));
    if (e?.min_mm != null) out.push(`from ${corner(n.min_mm, units)}`);
    if (e?.max_mm != null) out.push(`to ${corner(n.max_mm, units)}`);
  }
  return out.join(" · ");
}

export interface AgentStep {
  step: Step;
  record: DeepReadonly<PartStepRecord> | null;
  /** Nothing has changed the part since. */
  newest: boolean;
  /** Nobody but the agent has changed the part since, so what the step made can still be seen as its work. */
  unanswered: boolean;
}

/** The agent's steps on the part, newest first. */
export function agentSteps(history: History, part: string, seen: SeenSteps): AgentStep[] {
  const steps = stepsOn(history, part);
  const last = steps.at(-1);
  const person = steps.findLast((s) => !byAgent(s))?.seq ?? 0;
  return steps
    .filter(byAgent)
    .map((step) => ({ step, record: recordOf(step, part, seen), newest: step === last, unanswered: step.seq > person }))
    .reverse();
}
