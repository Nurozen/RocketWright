/**
 * What went wrong with a feature, in a person's terms: which size does not
 * build and which does, or how many of the picked faces and edges are gone.
 * The session writes for whoever sent the edit, so its messages carry lasting
 * names, field pointers and the names of its tools; none of that belongs here.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly, Units } from "../../state/types.ts";
import { words } from "./featureForm.ts";
import type { PartDoc } from "./model.ts";
import { lengthText } from "./partUnits.ts";
import { curvesWords, outlineWords } from "./sketch/constrain.ts";
import { sketchFields } from "./sketch/model.ts";
import type { Tight } from "./topoWords.ts";

type Lost = DeepReadonly<schema.PartLostReference>;

export interface Failure {
  message?: string | null | undefined;
  hint?: string | null | undefined;
  lost?: readonly Lost[] | undefined;
}

export interface Explained {
  text: string;
  /** The same beside the field it is about and the offer of the size that builds; where there is a shorter way. */
  short?: string;
  /** A size the kernel tried and could build, or the two of a feature that has two. */
  fix: Fix | null;
  /** It builds as it is where it may run over a neighbouring edge. */
  past?: boolean;
}

export interface Fix {
  field: string;
  value: string;
  second?: { field: string; value: string };
}

/** What a fix puts in the form. */
export const fixed = (fix: Fix): Record<string, string> => ({ [fix.field]: fix.value, ...(fix.second === undefined ? {} : { [fix.second.field]: fix.second.value }) });
export const fixText = (fix: Fix): string => (fix.second === undefined ? fix.value : `${fix.value} and ${fix.second.value}`);

/** The offer of a fix after `said`, which says what builds unless that was said: the same size can be there as the width of a face. */
export const offerText = (fix: Fix, said: string): string => `Use ${fixText(fix)}${said.includes(`builds at ${fixText(fix)}`) ? "" : ", which builds"}`;

/** The field that lets a round or a cut run over the edges beside it. */
export const ROLL_PAST = { overflow: "roll_past" } as const;

/** What the page knows about the feature that failed. */
export interface About {
  /** The feature's fields as they were tried. */
  fields: Readonly<Record<string, unknown>>;
  title?: (field: string) => string;
  /** What is picked nearest to a point of the part (mm), in words. */
  near?: (at: readonly [number, number, number]) => string | null;
  /** What a size at a point of the part runs out of, in words, where that comes to about the size that builds: "the top face is 2 mm wide". */
  tight?: (at: readonly [number, number, number], builds: string) => string | null;
}

const THINGS: Record<string, [string, string]> = { face: ["face", "faces"], edge: ["edge", "edges"], vertex: ["corner", "corners"], body: ["body", "bodies"] };

/** What is wrong with an expression, as the one who typed it would say it. */
const ofExpression = (s: string): string =>
  s
    .replace(/^[`“]?(?:params\.)?([\w.]+)[`”]? is not a ref\.?$/, (_, name: string) => `there is no parameter ${name}`)
    .replace(/^cannot (add|subtract) a (\w+) and a dimensionless\.?$/, (_, what: string, kind: string) => `the number to ${what} needs a unit, as the ${kind} has one`);

export const sentence = (s: string): string => {
  const t = ofExpression(s.trim());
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

/** Places in the part's numbers, which nobody reads off a view. */
const PLACE = /\((?:-?[\d.]+, ){2}-?[\d.]+\)/;

/** The worker names an outline by the ids of its curves, and says where in the sketch's numbers. */
const LOOP = /\bthe loop of ([\w.]+(?:, [\w.]+)*) (is not closed|encloses no area|crosses itself)(?: where ((?:`\w+` and `\w+`(?:, )?)+) meet)?(?:, at \[[^\]]*\](?: and \[[^\]]*\])*)?/g;
const WHAT: Readonly<Record<string, string>> = { "is not closed": "open", "crosses itself": "crossing", "encloses no area": "empty" };

function loops(message: string, about: About, doc: PartDoc | null): string {
  const of = (about.fields["profiles"] as { sketch?: string } | null | undefined)?.sketch;
  const drawn = doc?.features.find((f) => f.id === of);
  if (drawn === undefined) return message;
  const fields = sketchFields(drawn.fields ?? {});
  return message
    .replace(/\bthe sketch has no closed region: (?:nothing in it goes round)?/, (all) => (all.endsWith("round") ? `“${drawn.name}” has no closed outline` : `“${drawn.name}” has no closed outline: `))
    .replace(LOOP, (_, ids: string, what: string, where: string | undefined) => {
      const met = [...(where ?? "").matchAll(/`(\w+)`/g)].map((m) => m[1]!);
      return `${outlineWords(fields, WHAT[what]!, ids.split(", "))}${met.length === 0 ? "" : ` where ${curvesWords(fields, met)} meet`}`;
    });
}

/** A sentence of the session's, without lasting names, field pointers or tools. */
function tidy(message: string, about: About, doc: PartDoc | null): string {
  const title = about.title ?? words;
  return loops(message, about, doc)
    // What the kernel tried first, and why that failed.
    .replace(/ \(the operation failed: (?:[^()]|\([^()]*\))*\)/g, "")
    .split("; ")
    .filter((c) => !FOR_PROGRAMS.test(c) && !/^(?:a point on each: )?\([-\d., ]+\)\.?$/.test(c))
    .join("; ")
    .replace(/`([^`]*)`/g, (_, name: string) => {
      const f = doc?.features.find((x) => x.id === name || x.name === name);
      if (f !== undefined) return `“${f.name}”`;
      return /^f\d+$/.test(name) ? "a feature that was deleted" : /[:|#/]/.test(name) ? "something on the part" : `“${name}”`;
    })
    .replace(/\ba feature that was deleted, which is no longer there/g, "a feature that was deleted")
    .replace(/(^|\s)\/(\w+)(?:\/\S*)? (?=is |has |must )/g, (_, before: string, field: string) => `${before}${title(field)} `)
    .replace(/, at the edge at \([^)]*\)/g, "")
    .replace(new RegExp(`(?: at)? ${PLACE.source}`, "g"), "");
}

/** The worker's other way out, by itself or after the size. */
const PAST = /(?:^it builds|,? or) with `overflow` set to `roll_past`\.?/;

/** "it builds with a radius of 0.9 mm": the field and the value; "it builds when they are 2 mm and 3 mm": both. */
function buildsWith(hint: string, fields: About["fields"]): Explained["fix"] {
  const both = /\bbuilds when they are ([\d.eE+-]+ \w+) and ([\d.eE+-]+ \w+)/.exec(hint);
  if (both !== null) {
    const [first, second] = fields["second_distance"] == null ? (["radius", "end_radius"] as const) : (["distance", "second_distance"] as const);
    return { field: first, value: both[1]!, second: { field: second, value: both[2]! } };
  }
  const m = /\bbuilds (?:with|at) an? (\w+) of ([-\d.eE+]+ ?\w*)/.exec(hint);
  return m === null ? null : { field: m[1]!, value: m[2]!.trim() };
}

export function explain(f: Failure, about: About, doc: PartDoc | null = null): Explained {
  if (f.lost !== undefined && f.lost.length > 0) return { text: lostText(f.lost), fix: null };
  const message = f.message ?? "";
  const past = PAST.test(f.hint ?? "");
  const way = (f.hint ?? "").replace(PAST, "");
  const fix = buildsWith(way, about.fields) ?? buildsWith(message, about.fields);
  const other = past ? { past } : {};
  const over = !past ? "" : ` It ${fix === null ? "" : "also "}builds where it may roll past the edge beside it.`;
  const large = /\bis larger than (.+?) allow\b/.exec(message);
  if (fix !== null && fix.second === undefined && large !== null) {
    const title = (about.title ?? words)(fix.field);
    const typed = about.fields[fix.field];
    const at = /\bat \((-?[\d.]+), (-?[\d.]+), (-?[\d.]+)\)/.exec(message);
    const point = at === null ? null : ([Number(at[1]), Number(at[2]), Number(at[3])] as const);
    const tight = point === null ? null : (about.tight?.(point, fix.value) ?? null);
    const near = point === null ? null : (about.near?.(point) ?? null);
    const where = large[1]!.replace(/\bits edges\b/, near === null ? "its edges" : `“${near}”`);
    const size = typed == null || String(typed).trimStart().startsWith("=") ? title : `${title} ${String(typed)}`;
    if (tight !== null) {
      return { text: `${size} is too large: ${tight}. It builds at ${fix.value}.${over}`, short: `Too large: ${tight}.`, fix, ...other };
    }
    return { text: `${size} is too large for ${where}. It builds at ${fix.value}.${over}`, fix, ...other };
  }
  const said = sentence(tidy(message, about, doc));
  const hint = fix === null ? sentence(tidy(way, about, doc)) : `It builds at ${fixText(fix)}.`;
  return { text: [said === "" ? "It could not be built." : said, said.includes(hint) ? "" : hint].filter((x) => x !== "").join(" ") + over, fix, ...other };
}

/**
 * Why a round or a cut beside a narrow face is too large for it. Null where
 * the face is not what stopped it: the size that builds is then well under
 * what the face has, or over it.
 */
export function tightText(face: DeepReadonly<Tight> | null, builds: number, held: (edge: string) => boolean, units: Units): string | null {
  if (face === null) return null;
  // A round on each side of it: they share it.
  const shared = face.across !== null && held(face.across);
  const room = shared ? face.wide / 2 : face.wide;
  if (builds > 1.01 * room || builds < 0.8 * room) return null;
  const wide = lengthText(Number(face.wide.toFixed(2)), units);
  if (shared) return `the ${face.noun} is ${wide} wide, and both its edges are picked`;
  return face.beside === null ? `the ${face.noun} is ${wide} wide` : `“${face.beside}” leaves ${wide} of the ${face.noun}`;
}

/** Why an edit was refused, when the reasons are not about one feature. */
export function refusalText(refused: { messages: readonly string[]; hint?: string | null | undefined }, doc: PartDoc | null): { messages: string[]; hint: string | null } {
  const about: About = { fields: {} };
  const messages = refused.messages.map((m) => sentence(tidy(m, about, doc))).filter((m) => m !== "");
  const hint = sentence(tidy(refused.hint ?? "", about, doc));
  return { messages, hint: hint === "" ? null : hint };
}
