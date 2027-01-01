/**
 * What the design check says of placed custom parts, in words: how each fits
 * its tube, what it touches or cuts into, and the flight numbers a placement
 * changes. Nothing is worked out here but units and labels.
 */
import type { CheckReport, schema } from "@rw/contracts";
import type { DeepReadonly, DraftSlice, DraftSolids, FlightNumbers, Placed, Units } from "../../state/index.ts";
import { lengthText, massText, volumeText } from "../parts/partUnits.ts";
import { treeLabel } from "./ComponentTree.tsx";
import type { Component } from "./placement.ts";

type Check = DeepReadonly<CheckReport>;

/** `wait`: the answer is on its way. `unknown`: it was not checked, which is never a pass. */
export type Tone = "good" | "bad" | "warn" | "wait" | "unknown";
export interface Verdict {
  tone: Tone;
  text: string;
  /** Said in full where there is room. */
  detail?: string;
}

const INTERFERENCE = "RW-E158";
const NO_FIT = "RW-E159";
const NOT_CHECKED = "RW-W158";
/** Less than this is contact (m). */
const TOUCH = 1e-6;

const mm = (m: number, units: Units) => lengthText(m * 1000, units);
const mm3 = (m3: number, units: Units) => volumeText(m3 * 1e9, units);
const list = (words: readonly string[]) => (words.length < 2 ? (words[0] ?? "") : `${words.slice(0, -1).join(", ")} and ${words.at(-1)!}`);
const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function namesOf(components: readonly Component[]): (r: DeepReadonly<schema.SolidRef>) => string {
  const by = new Map(components.map((c) => [c.id, c]));
  return ({ component, copy }) => {
    const c = by.get(component);
    if (c === undefined) return component;
    return copy != null ? `${c.name} ${copy}` : treeLabel(c);
  };
}

/** What the comparison of the shapes finds, by code. */
const OF_SOLIDS: ReadonlySet<string> = new Set([INTERFERENCE, NO_FIT, NOT_CHECKED, "RW-W154", "RW-W155", "RW-W156", "RW-W157"]);

/**
 * The check as it is with the draft: `check` has the preview's numbers and
 * says nothing of the shapes, or says it of where the part was. Until they are
 * compared as the draft has them, that is on its way; `fault` is why it cannot
 * be.
 */
export function draftedCheck(check: Check | null, saved: Check | null, solids: DeepReadonly<DraftSolids> | null, fault: string | null = null): Check | null {
  if (check === null) return null;
  const rest = check.diagnostics.filter((d) => !OF_SOLIDS.has(d.code));
  const unable = (message: string): Check => ({ ...check, solids: { state: "unavailable" }, diagnostics: [...rest, { code: NOT_CHECKED, severity: "warning", path: "", message } as schema.Diagnostic] });
  if (fault !== null) return unable("The shapes are compared once the placement works.");
  if (solids?.state === "failed") return unable(solids.message);
  if (solids?.state !== "done") return { ...check, solids: { state: "pending" }, diagnostics: rest };
  const key = (d: DeepReadonly<schema.Diagnostic>) => `${d.code}@${d.path ?? ""}`;
  const { new_diagnostics = [], resolved_diagnostics = [] } = solids.delta;
  const said = new Set([...resolved_diagnostics, ...new_diagnostics.map(key)]);
  // The answer names only what changed.
  const stays = (saved?.diagnostics ?? []).filter((d) => OF_SOLIDS.has(d.code) && !said.has(key(d)));
  return { ...check, solids: solids.report, diagnostics: [...rest, ...stays, ...new_diagnostics.filter((d) => OF_SOLIDS.has(d.code))] };
}

/** Why there are no results of the solids to show, or null when there are. */
function missing(check: Check | null): Verdict | null {
  const solids = check?.solids;
  if (check === null || solids?.state === "pending") return { tone: "wait", text: "Checking", detail: "The CAD worker is comparing the shapes." };
  if (solids == null || solids.state === "unavailable") {
    const why = check.diagnostics.find((d) => d.code === NOT_CHECKED && (d.path ?? "") === "") ?? check.diagnostics.find((d) => d.code === NOT_CHECKED);
    return { tone: "unknown", text: "Not checked", ...(why !== undefined ? { detail: why.message } : {}) };
  }
  return null;
}

const isOf = (d: DeepReadonly<schema.Diagnostic>, id: string) => d.path === `/c/${id}` || d.path?.startsWith(`/c/${id}/`) === true;

export interface PartResults {
  fit: Verdict;
  interference: Verdict;
  /** Everything else the check has to say about the part. */
  findings: { code: string; severity: "error" | "warning"; message: string; hint: string | null }[];
}

/** The check's word on the custom part `id`; while it is being moved, `check` is from `draftedCheck`. */
export function partResults(id: string, components: readonly Component[], check: Check | null, units: Units): PartResults {
  const name = namesOf(components);
  const diagnostics = (check?.diagnostics ?? []).filter((d) => isOf(d, id));
  const findings = diagnostics
    .filter((d) => ![INTERFERENCE, NO_FIT].includes(d.code) && (d.severity === "error" || d.severity === "warning"))
    .map((d) => ({ code: d.code, severity: d.severity as "error" | "warning", message: d.message, hint: d.hint ?? null }));
  const none = missing(check);
  if (none !== null) return { fit: none, interference: none, findings };

  const solids = check!.solids!;
  const fits = (solids.fits ?? []).filter((f) => f.a.component === id);
  const tight = fits.filter((f) => f.clearance != null).sort((a, b) => a.clearance! - b.clearance!)[0];
  const refused = diagnostics.find((d) => d.code === NO_FIT);
  const skipped = fits.find((f) => f.clearance == null);
  const tube = (f: (typeof fits)[number]) => name({ component: f.tube });
  const wall = tight === undefined ? "" : name(tight.wall ?? { component: tight.tube });
  // The tube's own wall is often not the nearest: a coupler reaches in, or a ring is in the way.
  const bare = tight?.tube_clearance != null && tight.wall != null && tight.wall.component !== tight.tube ? ` ${mm(tight.tube_clearance, units)} to the bare ${tube(tight)}.` : "";
  const wide = Math.min(0, tight?.tube_clearance ?? tight?.clearance ?? 0);
  const fit: Verdict =
    refused !== undefined
      ? { tone: "bad", text: wide < 0 ? `Too wide by ${mm(-wide, units)}` : "Does not fit", detail: refused.message }
      : skipped !== undefined
        ? { tone: "unknown", text: "Not checked", detail: `In ${tube(skipped)}: ${skipped.why ?? "no reason given"}.` }
        : tight !== undefined && tight.clearance! < -TOUCH
          ? { tone: "bad", text: `Runs into ${wall}`, detail: `It is in the way inside ${tube(tight)}.${bare}` }
        : tight !== undefined
          ? { tone: diagnostics.some((d) => d.code === "RW-W154") ? "warn" : "good", text: `Fits, ${mm(Math.max(0, tight.clearance!), units)} to ${wall}`, detail: `From the part to ${wall}, where it is closest along its whole length.${bare}` }
          : { tone: "unknown", text: "Not inside a tube", detail: "It is in no bore that it could be too wide for." };

  const met = (solids.meetings ?? []).flatMap((m) => (m.a.component === id ? [{ ...m, other: m.b }] : m.b.component === id ? [{ ...m, other: m.a }] : []));
  const others = (how: schema.SolidMeets) => {
    const ids = [...new Set(met.filter((m) => m.how === how).map((m) => m.other.component))];
    return ids.map((component) => name({ component }));
  };
  const over = met.filter((m) => m.how === "overlap");
  const unknown = others("not_checked");
  const contact = others("contact");
  const interference: Verdict =
    over.length > 0
      ? { tone: "bad", text: `Overlaps ${list(others("overlap"))}`, detail: `They share ${mm3(over.reduce((s, m) => s + (m.volume ?? 0), 0), units)}.` }
      : unknown.length > 0
        ? { tone: "unknown", text: `Not checked with ${list(unknown)}`, detail: met.find((m) => m.how === "not_checked")?.why ?? "No reason given." }
        : { tone: "good", text: "None", ...(contact.length > 0 ? { detail: `Touches ${list(contact)}.` } : {}) };
  return { fit, interference, findings };
}

/** Why the rocket cannot be worked out with the part placed as it is drawn: a size that is no size, or a thing that is not there. Null when it can. */
export function placementFault(id: string, check: Check | null, answer: DeepReadonly<schema.CheckDelta> | null): string | null {
  const of = (d: DeepReadonly<schema.Diagnostic>) => d.severity === "error" && ["attach", "mount"].some((k) => d.path === `/c/${id}/${k}` || d.path?.startsWith(`/c/${id}/${k}/`) === true);
  return (check?.diagnostics.find(of) ?? answer?.new_diagnostics?.find(of))?.message ?? null;
}

/** The whole rocket's verdict for the status line; of a draft, with its `draftedCheck`. */
export function rocketVerdict(components: readonly Component[], check: Check | null, units: Units): Verdict {
  const none = missing(check);
  if (none !== null) {
    return { ...none, text: none.tone === "wait" ? "Checking interference" : "Interference not checked" };
  }
  const name = namesOf(components);
  const solids = check!.solids!;
  const over = (solids.meetings ?? []).filter((m) => m.how === "overlap");
  if (over.length > 0) {
    // One part that is in the way of several is what to move.
    const one = [over[0]!.a, over[0]!.b].find((r) => over.every((m) => [m.a.component, m.b.component].includes(r.component)));
    const text = over.length === 1 ? `${name(over[0]!.a)} overlaps ${name(over[0]!.b)}` : one !== undefined ? `${name({ component: one.component })} overlaps ${over.length} parts` : `${over.length} overlaps`;
    return { tone: "bad", text, detail: over.map((m) => `${name(m.a)} and ${name(m.b)}${m.volume != null ? `: ${mm3(m.volume, units)}` : ""}`).join("\n") };
  }
  const refused = check!.diagnostics.filter((d) => d.code === NO_FIT);
  if (refused.length > 0) return { tone: "bad", text: count(refused.length, "part does not fit its tube", "parts do not fit their tubes"), detail: refused.map((d) => d.message).join("\n") };
  const skipped = [...(solids.meetings ?? []).filter((m) => m.how === "not_checked").map((m) => `${name(m.a)} and ${name(m.b)}: ${m.why ?? "no reason given"}`), ...(solids.fits ?? []).filter((f) => f.clearance == null).map((f) => `${name(f.a)} in ${name({ component: f.tube })}: ${f.why ?? "no reason given"}`)];
  if (skipped.length > 0) return { tone: "unknown", text: `No interference found, ${count(skipped.length, "check", "checks")} not made`, detail: skipped.join("\n") };
  return { tone: "good", text: "No interference" };
}

// ---- what it does to the flight -------------------------------------------------------

export const flightNumbers = (check: Check): FlightNumbers => ({ mass: check.mass.liftoff, cg: check.mass.cg, stability: check.stability.liftoff });

/** The numbers of the rocket as drawn, and those from before the placement that is open or was just made; null before there is a check. */
export function flightNow(check: Check | null, draft: DeepReadonly<Pick<DraftSlice, "ops" | "previewCheck" | "delta">>, placed: Placed | null): { now: FlightNumbers; before: FlightNumbers | null } | null {
  if (check === null) return null;
  const saved = flightNumbers(check);
  if (draft.ops.length === 0) return { now: saved, before: placed !== null && placed.modelHash === check.model_hash ? placed.before : null };
  if (draft.previewCheck !== null) return { now: flightNumbers(draft.previewCheck), before: saved };
  const after = (key: string, old: number) => draft.delta?.changed[key]?.[1] ?? old;
  return draft.delta === null ? { now: saved, before: null } : { now: { mass: after("mass.liftoff", saved.mass), cg: after("mass.cg", saved.cg), stability: after("stability.liftoff", saved.stability) }, before: saved };
}

export interface FlightRow {
  key: keyof FlightNumbers;
  label: string;
  value: string;
  /** What the placement did to it; absent when it did nothing anybody would see. */
  change?: string;
}

export function flightRows({ now, before }: { now: FlightNumbers; before: FlightNumbers | null }, units: Units): FlightRow[] {
  const by = (a: number, b: number, least: number, say: (d: number) => string) => (Math.abs(a - b) < least ? {} : { change: say(a - b) });
  const signed = (s: string, d: number) => `${d > 0 ? "+" : "−"}${s}`;
  return [
    { key: "mass", label: "Mass", value: massText(now.mass, units), ...(before === null ? {} : by(now.mass, before.mass, 5e-5, (d) => signed(massText(Math.abs(d), units), d))) },
    { key: "cg", label: "CG", value: `${mm(Math.round(now.cg * 1e4) / 1e4, units)} from the nose`, ...(before === null ? {} : by(now.cg, before.cg, 5e-5, (d) => `${mm(Math.round(Math.abs(d) * 1e4) / 1e4, units)} ${d > 0 ? "aft" : "forward"}`)) },
    { key: "stability", label: "Stability", value: `${now.stability.toFixed(2)} cal`, ...(before === null ? {} : by(now.stability, before.stability, 5e-3, (d) => signed(Math.abs(d).toFixed(2), d))) },
  ];
}
