/**
 * What the Parts page says about custom parts: words for the kinds of
 * features and for where a part stands, ids and names for new ones, and the
 * state of the view. Pure, so it is tested without a page.
 */
import type { schema } from "@rw/contracts";
import type { IconName } from "../../shell/Icon.tsx";
import type { DeepReadonly } from "../../state/types.ts";

export type PartEntry = DeepReadonly<schema.PartEntry>;
export type PartDoc = DeepReadonly<schema.PartGetOut>;
export type PartFeature = PartDoc["features"][number];

const KINDS: Record<string, { label: string; icon: IconName }> = {
  sketch: { label: "Sketch", icon: "pencil" },
  extrude: { label: "Extrude", icon: "extrude" },
  revolve: { label: "Revolve", icon: "revolve" },
  hole: { label: "Hole", icon: "hole" },
  fillet: { label: "Fillet", icon: "fillet" },
  chamfer: { label: "Chamfer", icon: "chamfer" },
  linear_pattern: { label: "Linear pattern", icon: "linear-pattern" },
  circular_pattern: { label: "Circular pattern", icon: "circular-pattern" },
  mirror: { label: "Mirror", icon: "mirror" },
  boolean: { label: "Boolean", icon: "boolean" },
  shell: { label: "Shell", icon: "shell" },
  sweep: { label: "Sweep", icon: "sweep" },
  loft: { label: "Loft", icon: "loft" },
  helix: { label: "Helix", icon: "helix" },
  draft: { label: "Draft", icon: "draft" },
  variable_fillet: { label: "Variable fillet", icon: "variable-fillet" },
  thicken: { label: "Thicken", icon: "thicken" },
  offset_face: { label: "Offset face", icon: "offset-face" },
  thread: { label: "Thread", icon: "screw-thread" },
  emboss: { label: "Emboss", icon: "emboss" },
  split: { label: "Split", icon: "split" },
  transform: { label: "Transform", icon: "transform" },
  delete_body: { label: "Delete body", icon: "delete-body" },
  plane: { label: "Plane", icon: "plane" },
  axis: { label: "Axis", icon: "axis" },
  point: { label: "Point", icon: "point" },
  mate_frame: { label: "Mate frame", icon: "mate-frame" },
};

/** A kind the app does not know yet still reads as words. */
export function kindLabel(kind: string): string {
  return KINDS[kind]?.label ?? (kind.charAt(0).toUpperCase() + kind.slice(1)).replaceAll("_", " ");
}

export function kindIcon(kind: string): IconName {
  return KINDS[kind]?.icon ?? "part";
}

export const bodyCount = (n: number): string => (n === 1 ? "1 body" : `${n} bodies`);

/** Bodies of the part as last built; null until it is. */
export function bodiesOf(doc: PartDoc): number | null {
  return doc.numbers?.bodies ?? null;
}

/** The file id of a new part named `name`: lower-case letters, digits and `_`, opening with a letter, and free. */
export function partIdFor(name: string, taken: readonly string[]): string {
  const slug = name
    .normalize("NFKD")
    // An accent apart from its letter is not a gap between words.
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "_")
    .replace(/^_+|_+$/g, "")
    .slice(0, 48)
    .replace(/_+$/, "");
  const base = slug === "" ? "part" : /^[a-z]/.test(slug) ? slug : `part_${slug}`;
  if (!taken.includes(base)) return base;
  for (let n = 2; ; n++) if (!taken.includes(`${base}_${n}`)) return `${base}_${n}`;
}

/** "Part 1", or the next number no part is called by. */
export function newPartName(taken: readonly string[]): string {
  const used = new Set(taken.map((t) => t.trim().toLowerCase()));
  for (let n = 1; ; n++) if (!used.has(`part ${n}`)) return `Part ${n}`;
}

/** Why a name will not do, or null. */
export function nameProblem(name: string): string | null {
  return name.trim() === "" ? "Give the part a name." : null;
}

/** Still to be built: what is shown is not yet what the document says. */
export const unbuilt = (state: schema.PartBuildState): boolean => state === "pending" || state === "building";

/** A state to tell the person about, in words; null for a part that is as it should be. */
export function stateNote(part: Pick<PartEntry, "state" | "state_message">): { tone: "info" | "warning" | "danger"; text: string } | null {
  const why = part.state_message == null || part.state_message === "" ? "" : ` ${part.state_message}`;
  switch (part.state) {
    case "current":
      return null;
    case "pending":
    case "building":
      return why === "" ? null : { tone: "info", text: why.trim() };
    case "failed":
      return { tone: "danger", text: `This part could not be built.${why}` };
    case "cyclic":
      return { tone: "danger", text: `This part is made from itself, so it cannot be built.${why}` };
    case "differs":
      return { tone: "warning", text: `This version of RocketWright builds the part differently from the version that made it.${why}` };
    case "unreadable":
      return { tone: "danger", text: `The part's file has errors.${why}` };
  }
}

/** The features a filter leaves: by name or by kind. */
export function matchingFeatures(features: readonly PartFeature[], query: string): readonly PartFeature[] {
  const q = query.trim().toLowerCase();
  return q === "" ? features : features.filter((f) => f.name.toLowerCase().includes(q) || kindLabel(f.kind).toLowerCase().includes(q));
}

/** A parameter's value and unit for the table; an expression keeps what it comes to as its hint. */
export function paramHint(p: PartDoc["params"][number]): string | undefined {
  if (!String(p.value).trimStart().startsWith("=")) return p.description ?? undefined;
  const unit = p.kind === "length" ? " mm" : p.kind === "angle" ? " deg" : "";
  const now = p.resolved == null ? null : `Comes to ${Number(p.resolved.toPrecision(6))}${unit}.`;
  return [now, p.description ?? null].filter((x) => x !== null).join(" ") || undefined;
}
