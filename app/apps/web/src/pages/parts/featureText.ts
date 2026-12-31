/**
 * What went wrong with a feature, in a person's terms: which size does not
 * build and which does, or how many of the picked faces and edges are gone.
 * The session writes for whoever sent the edit, so its messages carry lasting
 * names, field pointers and the names of its tools; none of that belongs here.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";
import { words } from "./featureForm.ts";
import type { PartDoc } from "./model.ts";

type Lost = DeepReadonly<schema.PartLostReference>;

export interface Failure {
  message?: string | null | undefined;
  hint?: string | null | undefined;
  lost?: readonly Lost[] | undefined;
}

export interface Explained {
  text: string;
  /** The same beside the field it is about, which gives the size and its name; where there is a shorter way. */
  short?: string;
  /** A size the kernel tried and could build. */
  fix: { field: string; value: string } | null;
}

/** What the page knows about the feature that failed. */
export interface About {
  /** The feature's fields as they were tried. */
  fields: Readonly<Record<string, unknown>>;
  title?: (field: string) => string;
  /** What is picked nearest to a point of the part (mm), in words. */
  near?: (at: readonly [number, number, number]) => string | null;
  /** The wall at a point of the part, and how thick it is, in words. */
  wall?: (at: readonly [number, number, number]) => { name: string; thick: string } | null;
}

const THINGS: Record<string, [string, string]> = { face: ["face", "faces"], edge: ["edge", "edges"], vertex: ["corner", "corners"], body: ["body", "bodies"] };

export const sentence = (s: string): string => {
  const t = s.trim();
  return t === "" ? "" : `${t.charAt(0).toUpperCase()}${t.slice(1)}${/[.!?]$/.test(t) ? "" : "."}`;
};

/** How many of each kind are gone, and which. */
export function lostText(lost: readonly Lost[]): string {
  const kinds = new Map<string, Lost[]>();
  for (const l of lost) kinds.set(l.kind, [...(kinds.get(l.kind) ?? []), l]);
  const counts = [...kinds].map(([kind, of]) => {
    const [one, many] = THINGS[kind] ?? [words(kind).toLowerCase(), `${words(kind).toLowerCase()}s`];
    return of.length === 1 ? `1 ${one}` : `${of.length} ${many}`;
  });
  const named = lost.map((l) => l.label ?? "").filter((l) => l !== "");
  return `${counts.join(" and ")} it was made on ${lost.length === 1 ? "is" : "are"} no longer there${named.length === 0 ? "" : `: ${named.map(plain).join("; ")}`}.`;
}

/** A label without the drawing ids that tell a program one curve from another. */
const plain = (label: string): string => label.replace(/ from `[^`]*`/g, "").replaceAll("`", "");

/** Clauses that tell a program which tool to call. */
const FOR_PROGRAMS = /\bpart_\w+|\ballow_errors\b|\bin the same call\b|\{"|\bset_\w+/;

/** A sentence of the session's, without lasting names, field pointers or tools. */
function tidy(message: string, about: About, doc: PartDoc | null): string {
  const title = about.title ?? words;
  return message
    .split("; ")
    .filter((c) => !FOR_PROGRAMS.test(c))
    .join("; ")
    .replace(/`([^`]*)`/g, (_, name: string) => {
      const f = doc?.features.find((x) => x.id === name || x.name === name);
      if (f !== undefined) return `“${f.name}”`;
      return /^f\d+$/.test(name) ? "a feature that was deleted" : /[:|#/]/.test(name) ? "something on the part" : `“${name}”`;
    })
    .replace(/\ba feature that was deleted, which is no longer there/g, "a feature that was deleted")
    .replace(/(^|\s)\/(\w+)(?:\/\S*)? (?=is |has |must )/g, (_, before: string, field: string) => `${before}${title(field)} `)
    .replace(/, at the edge at \([^)]*\)/g, "");
}

/** "it builds with a radius of 0.9 mm": the field and the value. */
function buildsWith(hint: string): Explained["fix"] {
  const m = /\bbuilds (?:with|at) an? (\w+) of ([-\d.eE+]+ ?\w*)/.exec(hint);
  return m === null ? null : { field: m[1]!, value: m[2]!.trim() };
}

export function explain(f: Failure, about: About, doc: PartDoc | null = null): Explained {
  if (f.lost !== undefined && f.lost.length > 0) return { text: lostText(f.lost), fix: null };
  const message = f.message ?? "";
  const fix = buildsWith(f.hint ?? "") ?? buildsWith(message);
  const large = /\bis larger than (.+?) allow\b/.exec(message);
  if (fix !== null && large !== null) {
    const title = (about.title ?? words)(fix.field);
    const typed = about.fields[fix.field];
    const at = /\bat \((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\)/.exec(message);
    const point = at === null ? null : ([Number(at[1]), Number(at[2]), Number(at[3])] as const);
    const wall = point === null ? null : (about.wall?.(point) ?? null);
    const near = point === null ? null : (about.near?.(point) ?? null);
    const where = large[1]!.replace(/\bits edges\b/, near === null ? "its edges" : `“${near}”`);
    const size = typed == null || String(typed).trimStart().startsWith("=") ? title : `${title} ${String(typed)}`;
    if (wall !== null) {
      const thin = `too large for ${wall.name}, ${wall.thick} thick. It builds at ${fix.value}.`;
      return { text: `${size} is ${thin}`, short: `T${thin.slice(1)}`, fix };
    }
    return { text: `${size} is too large for ${where}. It builds at ${fix.value}.`, fix };
  }
  const said = sentence(tidy(message, about, doc));
  const hint = fix === null ? sentence(tidy(f.hint ?? "", about, doc)) : `It builds at ${fix.value}.`;
  return { text: [said === "" ? "It could not be built." : said, said.includes(hint) ? "" : hint].filter((x) => x !== "").join(" "), fix };
}

/** Why an edit was refused, when the reasons are not about one feature. */
export function refusalText(refused: { messages: readonly string[]; hint?: string | null | undefined }, doc: PartDoc | null): { messages: string[]; hint: string | null } {
  const about: About = { fields: {} };
  const messages = refused.messages.map((m) => sentence(tidy(m, about, doc))).filter((m) => m !== "");
  const hint = sentence(tidy(refused.hint ?? "", about, doc));
  return { messages, hint: hint === "" ? null : hint };
}
