/**
 * The export warnings (`RW-W300` to `RW-W307`, R6.2) in the product's voice.
 *
 * The engine words each warning for its CLI and agents: ids in backticks, a
 * lower-case sentence, a hint that names flags. The app says the same thing
 * to a person: a lead in the warning colour that names the parts as the
 * chips do ("Forward ring and Aft ring don't touch."), what the file will
 * hold, then what to do about it with the panel's own controls. Every number
 * in the copy is read out of the engine's message; nothing is worked out
 * here. A message this table does not recognise (a code it does not know,
 * or wording that has changed) falls back to the engine's message and hint
 * with its ids replaced by names, so a warning is never dropped.
 *
 * Files view, the result view, the panel's summary and quick export all read
 * the copy from here, so a warning reads the same everywhere.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";
import { bedFit, fitPartsText, looseWords, nameOf, ofPart, partSolidName, type ComponentIndex, type ExportOut, type FitPart, type PartNames } from "./model.ts";

export type ExportDiagnostic = DeepReadonly<schema.Diagnostic>;

/** A warning as the app shows it. */
export interface WarningCopy {
  code: string;
  /** The short name for a count line: `Loose parts`. */
  title: string;
  /** The first sentence, in the warning colour: `Forward ring and Aft ring don't touch.` */
  lead: string;
  /** What it means for the file: `The file will hold 2 separate pieces.` Null when the lead says it all. */
  detail: string | null;
  /** What to do: `Turn off Merge to write one file each.` */
  remedy: string | null;
  /** True when the table had no reading of the message and this is the engine's own wording. */
  fallback: boolean;
}

export const WARNING_TITLE: Readonly<Record<string, string>> = {
  "RW-W300": "Thin wall",
  "RW-W301": "Larger than the bed",
  "RW-W302": "Loose parts",
  "RW-W303": "Flat outline only",
  "RW-W304": "Sealed cavity",
  "RW-W305": "STEP volume differs",
  "RW-W306": "Row longer than the bed",
  "RW-W307": "Not as the rocket has it",
};

/** A warning's short name for the summary (`1 warning · Loose parts`); its code when there is none. */
export const warningTitle = (code: string): string => WARNING_TITLE[code] ?? code;

/** The names an export's ids read as: component ids by the model, solid names by the components they hold or the custom part they are. */
export interface WarningNames {
  index: ComponentIndex;
  out: ExportOut | null;
  /** The custom parts' names, for an export of one. */
  parts?: PartNames;
}

/** Where the bed's size is set: beside the placement for a custom part, which has no Advanced. */
const bedRemedy = (names: WarningNames): string => `Set your printer's bed size${ofPart(names.out) ? "" : " under Advanced"}`;

type OutSolid = NonNullable<ExportOut["solids"]>[number];

/** `a`, `a and b`, `a, b and c`. */
export function listWords(items: readonly string[]): string {
  if (items.length <= 1) return items[0] ?? "";
  return `${items.slice(0, -1).join(", ")} and ${items[items.length - 1]!}`;
}

/** What a solid name is called on screen: its component's name (with the instance or part), or the merged components' names. */
export function solidName(names: WarningNames, solid: string): string {
  const s: OutSolid | undefined = names.out?.solids?.find((x) => x.name === solid);
  if (s !== undefined) {
    const custom = partSolidName(s, names.parts ?? new Map());
    if (custom !== null) return custom;
    const ids = s.component_ids;
    if (ids.length > 1) return listWords(ids.map((id) => nameOf(names.index, id)));
    const name = nameOf(names.index, ids[0] ?? solid);
    if (s.instance != null) return `${name} ${s.instance}`;
    const part = /-part(\d+)$/.exec(s.name);
    return part === null ? name : `${name}, part ${part[1]}`;
  }
  return names.index.has(solid) ? nameOf(names.index, solid) : solid;
}

/** An id or solid name as shown: a component's name when it is one, else a solid's. */
function idName(names: WarningNames, id: string): string {
  // A part document and a component can have the same id: an export of a custom part speaks of the part.
  return names.index.has(id) && !ofPart(names.out) ? nameOf(names.index, id) : solidName(names, id);
}

const cap = (s: string): string => (s === "" ? s : s[0]!.toUpperCase() + s.slice(1));
const sentence = (s: string): string => {
  const t = cap(s.trim());
  return t === "" || /[.!?]$/.test(t) ? t : `${t}.`;
};
/** `98 x 98 x 240.5` as the app writes sizes: `98 × 98 × 240.5`. */
const times = (s: string): string => s.replace(/ x /g, " × ");
const possessive = (name: string): string => (name.endsWith("s") ? `${name}'` : `${name}'s`);
/** `x and z` -> `X and Z`. */
const axes = (s: string): string => s.replace(/\b([xyz])\b/g, (a) => a.toUpperCase());
const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

/** The engine's text with its quoted ids (backticks) named as the chips name them. */
export function namedText(text: string, names: WarningNames): string {
  return text.replace(/`([^`]+)`/g, (_, id: string) => idName(names, id));
}

/** The ids quoted in a message, in order. */
const quoted = (text: string): string[] => [...text.matchAll(/`([^`]+)`/g)].map((m) => m[1]!);

/** The pieces of one code's message the copy needs, or null when the message does not read as expected. */
type Reader = (d: ExportDiagnostic, names: WarningNames) => Omit<WarningCopy, "code" | "title" | "fallback"> | null;

const NUM = String.raw`(-?\d+(?:\.\d+)?)`;
const SIZE = String.raw`(${NUM.slice(1, -1)}(?: x ${NUM.slice(1, -1)})*)`;

const READERS: Readonly<Record<string, Reader>> = {
  // `ring_fwd`: ring width 0.5 mm is under the minimum wall of 0.8 mm
  "RW-W300": (d, names) => {
    const m = new RegExp(String.raw`^\`([^\`]+)\`: (.+) ${NUM} mm is under the minimum wall of ${NUM} mm$`).exec(d.message);
    if (m === null) return null;
    const [, id, what, size, min] = m as unknown as [string, string, string, string, string];
    return {
      lead: `${idName(names, id)} may be too thin to print.`,
      detail: `Its ${what} is ${size} mm, under the ${min} mm minimum wall.`,
      remedy: "Thicken it in the model, or set Minimum wall under Advanced (0 turns the check off).",
    };
  },
  // `body` is 98 x 98 x 240 mm, larger than the 200 x 200 x 200 mm bed along z
  "RW-W301": (d, names) => {
    const m = new RegExp(String.raw`^\`([^\`]+)\` is ${SIZE} mm, larger than the ${SIZE} mm bed along (.+)$`).exec(d.message);
    if (m === null) return null;
    const solid = m[1]!;
    const size = m[2]!;
    const bed = m[3]!;
    const along = m[4]!;
    return {
      lead: `${solidName(names, solid)} is larger than the print bed.`,
      detail: `It is ${times(size)} mm; the bed is ${times(bed)} mm, so it is too long along ${axes(along)}.`,
      remedy: `${bedRemedy(names)}, or split the part in the model. The file is still written.`,
    };
  },
  "RW-W302": (d, names) => {
    // A component the producer wrote as separate bodies: `nose` is 2 separate pieces, written one per solid (...): its shell (nose-part1) and ...
    const split = new RegExp(String.raw`^\`([^\`]+)\` is (\d+) separate pieces, written one per solid \(([^)]*)\): (.+)$`).exec(d.message);
    if (split !== null) {
      const id = split[1]!;
      const n = Number(split[2]);
      const joints = [...split[4]!.matchAll(/its (.+?) \([^)]*\) and (.+?) \([^)]*\) meet at (.+?) with no material joining them/g)].map((j) => `Its ${j[1]} and ${j[2]} meet at ${j[3]} with no material joining them.`);
      return {
        lead: `${idName(names, id)} comes out as ${n} separate pieces.`,
        detail: [`Each piece is written as its own solid.`, ...joints].join(" "),
        remedy: "Glue them on assembly, or make them overlap in the model.",
      };
    }
    // In print placement the pieces keep their places, so some hang: `…; the pieces keep their places in the design, so 1 of them hangs above the bed`
    const hangs = /; the pieces keep their places in the design, so (\d+) of them hangs? above the bed$/.exec(d.message);
    const message = hangs === null ? d.message : d.message.slice(0, hangs.index);
    const hanging = hangs === null ? "" : ` ${hangs[1]!} of them ${Number(hangs[1]) === 1 ? "hangs" : "hang"} above the bed: the pieces keep their places in the design.`;
    const supports = hangs === null ? "" : " To print it as it is, add supports.";
    // One part its own cuts go right through: `ring_fwd` is 2 separate pieces because its cuts go right through it; the pieces are written together in one file
    const cut = /^`([^`]+)` is (\d+) separate pieces because its cuts go right through it\b/.exec(message);
    if (cut !== null) {
      return {
        lead: `${solidName(names, cut[1]!)} comes out as ${Number(cut[2])} separate pieces.`,
        detail: `Its cuts go right through it, so the file holds the pieces together.${hanging}`,
        remedy: `Move or shrink the cut in the model if it should stay in one piece.${supports}`,
      };
    }
    // A merge whose parts do not touch: `ring_fwd-merged` is 2 separate pieces because `ring_fwd` and `ring_aft` do not touch
    const m = /^`([^`]+)` is (\d+) separate pieces(?: because (.+) do not (all )?touch)?$/.exec(message);
    if (m === null) return null;
    const n = Number(m[2]);
    const apart = m[3] === undefined ? [] : quoted(m[3]);
    const pieces = `The file will hold ${n} separate pieces.${hanging}`;
    if (apart.length >= 2) {
      const who = listWords(apart.map((id) => idName(names, id)));
      return {
        lead: m[4] === undefined ? `${who} don't touch.` : `${who} don't all touch.`,
        detail: pieces,
        remedy: "Turn off Merge to write one file each.",
      };
    }
    return {
      lead: `${solidName(names, m[1]!)} comes out as ${n} separate pieces.`,
      detail: pieces,
      remedy: `Change the model so the pieces overlap if it should print as one.${supports}`,
    };
  },
  // `fins`: the DXF outline holds the planform only, not its airfoil section
  "RW-W303": (d, names) => {
    const m = /^`([^`]+)`: the (\w+) outline holds the planform only, not its (.+) section$/.exec(d.message);
    if (m === null) return null;
    return {
      lead: `${possessive(idName(names, m[1]!))} ${m[3]} section is not in the drawing.`,
      detail: `The ${m[2]} outline holds the fin's flat shape only.`,
      remedy: "Shape the section after cutting, or export STL, 3MF or STEP for the shaped fin.",
    };
  },
  // `nose` encloses 1 sealed cavity
  "RW-W304": (d, names) => {
    const m = /^`([^`]+)` encloses (\d+) sealed cavit(?:y|ies)$/.exec(d.message);
    if (m === null) return null;
    const n = Number(m[2]);
    return {
      lead: `${solidName(names, m[1]!)} has ${n === 1 ? "a sealed cavity" : plural(n, "sealed cavity", "sealed cavities")}.`,
      detail: "A printer fills it with infill or traps support inside it.",
      remedy: "Print it in parts, or add a drain hole as a cut in the model.",
    };
  },
  // the exact solid of `nose` measures 110002.4 mm^3 and its mesh 110000 mm^3, 2.4 mm^3 apart (0.00% of the mesh volume; the tolerance allows 1.2 mm^3)
  "RW-W305": (d, names) => {
    const m = new RegExp(String.raw`^the exact solid of \`([^\`]+)\` measures ${NUM} mm\^3 and its mesh ${NUM} mm\^3, ${NUM} mm\^3 apart \(${NUM}% of the mesh volume; the tolerance allows ${NUM} mm\^3\)$`).exec(d.message);
    if (m === null) return null;
    return {
      lead: `${possessive(solidName(names, m[1]!))} STEP solid differs from its mesh.`,
      detail: `The exact solid measures ${m[2]} mm³ and the mesh ${m[3]} mm³, ${m[4]} mm³ apart (${m[5]}%); the tolerance allows ${m[6]} mm³.`,
      remedy: "The STEP file is still written. Check it in your CAD program, or export at a finer tolerance.",
    };
  },
  // the 7 solids of body.3mf lie in one row 670 mm long along X, longer than the 256 x 256 x 256 mm bed
  "RW-W306": (d, names) => {
    const m = new RegExp(String.raw`^the (\d+) solids of (.+) lie in one row ${NUM} mm long along X, longer than the ${SIZE} mm bed$`).exec(d.message);
    if (m === null) return null;
    return {
      lead: `Side by side, the ${m[1]!} parts in ${m[2]!} make a row ${m[3]!} mm long, longer than the print bed.`,
      detail: `The file lays its parts in one row along X; the bed is ${times(m[4]!)} mm.`,
      remedy: `${bedRemedy(names)}, move some parts to another plate in your slicer, or export ${ofPart(names.out) ? "STL, one file a body" : "fewer parts per file"}. The file is still written.`,
    };
  },
  // the file has the part `a` with the values of its document; in the rocket `far` has a (length = 0.03 m); `aft` has a (length = 0.04 m)
  "RW-W307": (d, names) => {
    const m = /^the file has the part `([^`]+)` with the values of its document; in the rocket (`.+)$/.exec(d.message);
    if (m === null) return null;
    const each = m[2]!.split(/; (?=`)/).map((s) => /^`([^`]+)` has .+? \((.+)\)$/.exec(s));
    if (each.some((e) => e === null)) return null;
    const has = each.map((e) => ({ name: nameOf(names.index, e![1]!), values: e![2]! }));
    return {
      lead: `The rocket has ${solidName(names, m[1]!)} at other values than this file.`,
      detail: `${has.map((h) => `${h.name} has it with ${h.values}`).join("; ")}.`,
      remedy: `Under Values, choose ${has.length === 1 ? has[0]!.name : "the component"} to export it as it is there.`,
    };
  },
};

/**
 * A warning in the product's voice: the code's reading of the engine's
 * message, else the engine's message and hint with ids named.
 */
export function warningCopy(d: ExportDiagnostic, names: WarningNames): WarningCopy {
  const read = READERS[d.code]?.(d, names) ?? null;
  const title = warningTitle(d.code);
  if (read !== null) return { code: d.code, title, ...read, fallback: false };
  const hint = d.hint == null || d.hint.trim() === "" ? null : sentence(namedText(d.hint, names));
  return { code: d.code, title, lead: sentence(namedText(d.message, names)), detail: null, remedy: hint, fallback: true };
}

/** The whole warning as one line of plain text (a `title`, a test). */
export function warningText(c: WarningCopy): string {
  return [c.lead, c.detail, c.remedy].filter((s): s is string => s !== null).join(" ");
}

/**
 * The bed caption's verdict (R6.2): "Fits" where the engine checked the bed
 * and raised no bed warning (`RW-W301`, `RW-W306`), else each one's lead; null where the
 * engine does not check (design position, an outline). Never the app's own
 * comparison of sizes. A solid of loose pieces is never a bare "Fits": its
 * size fits, and the caption says what is known of the pieces (`hanging`,
 * read from the preview meshes, `pieces.ts`; null when not read).
 * `state` is `fits`, `loose` (the size fits; pieces hang, or may) or `over`.
 */
export function bedVerdict(out: ExportOut | null, names: WarningNames, hanging: number | null = null): { fits: boolean; state: "fits" | "loose" | "over"; text: string; parts: FitPart[] } | null {
  const fit = bedFit(out);
  if (fit === null) return null;
  const verdict = (fits: boolean, state: "fits" | "loose" | "over", parts: FitPart[]) => ({ fits, state, text: fitPartsText(parts), parts });
  if (!fit.fits) return verdict(false, "over", [{ text: fit.warnings.map((d) => warningCopy(d, names).lead).join(" "), tone: "warning" }]);
  const loose = looseWords(fit, hanging);
  const lead: FitPart = { text: fit.solids > 1 ? "Every part fits" : "Fits", tone: "good" };
  if (loose === null) return verdict(true, "fits", [lead]);
  if (loose.hangs === false) return verdict(true, "fits", [lead, { text: loose.text, tone: "good" }]);
  // The size fits whatever the pieces do: only the pieces that hang, or may, are the warning.
  return verdict(false, "loose", [{ text: "Size fits", tone: "good" }, { text: loose.text, tone: "warning" }]);
}
