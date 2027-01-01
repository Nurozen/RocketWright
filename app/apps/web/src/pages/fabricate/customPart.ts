/**
 * Fabricate and the project's custom parts (R6.11). A custom part is exported
 * by itself, as its document has it: it is chosen instead of components, not
 * among them, and one that no component places can be chosen too.
 */
import type { schema } from "@rw/contracts";
import { unsavedParts } from "../../state/slices/partFeatures.ts";
import type { AppState, DeepReadonly } from "../../state/types.ts";
import type { PartNames } from "./model.ts";
import { listWords } from "./warningCopy.ts";

type EvalComponent = DeepReadonly<schema.EvalComponent>;
type PartList = DeepReadonly<schema.PartEntry[]> | null;

/** What Fabricate exports: components of the rocket, or one custom part. */
export interface ExportChoice {
  components: string[];
  /** The part document's id. */
  part: string | null;
  /** The component whose values of the part the file has; null for those of its document. */
  at: string | null;
  /** Components that were picked too and cannot go in the same export. */
  leftOut: string[];
}

/** The document a component places, or null for a component of a kind of its own. */
export const documentOf = (c: EvalComponent | undefined): string | null => (c?.shape.type === "part" ? c.shape.document : null);

/** What picked components stand for: those the engine exports together, else the first one's custom part. */
export function choiceOf(ids: readonly string[], components: readonly EvalComponent[] | null | undefined): ExportChoice {
  const documents = new Map((components ?? []).map((c) => [c.id, documentOf(c)]));
  const picked = [...new Set(ids)];
  const custom = picked.filter((id) => documents.get(id) != null);
  const typed = picked.filter((id) => !custom.includes(id));
  if (typed.length > 0) return { components: typed, part: null, at: null, leftOut: custom };
  const part = documents.get(custom[0] ?? "") ?? null;
  // What was pointed at is the part as the rocket has it there. Two places of one part are two sizes of it, and the warning says so.
  const here = custom.filter((id) => documents.get(id) === part);
  const at = part !== null && here.length === 1 ? (ownValues(part, components).find((c) => c.id === here[0])?.id ?? null) : null;
  return { components: [], part, at, leftOut: custom.filter((id) => documents.get(id) !== part) };
}

/** Why some of what was picked is not in the export; null when all of it is. */
export function leftOutLine(names: readonly string[], part: boolean): string | null {
  if (names.length === 0) return null;
  return `${listWords(names)} ${names.length === 1 ? "is" : "are"} left out: ${part ? "custom parts are exported one at a time" : "a custom part is exported by itself"}.`;
}

/** What is open on the Parts page for this part and not saved, which a file of the part is without; null when nothing is. */
export function unsavedLine(s: DeepReadonly<Pick<AppState, "parts" | "ui">>, part: string | null): string | null {
  const names = part === null ? [] : unsavedParts(s.parts, s.ui.units).flatMap((d) => (d.part === part ? [d.name] : []));
  if (names.length === 0) return null;
  const [is, it] = names.length === 1 ? ["is", "it is"] : ["are", "they are"];
  return `${listWords(names)} ${is} open on the Parts page and not saved, so ${it} not in the file.`;
}

/** The custom parts' names by id, and those of the components that place one: a file with a component's values is named after it. */
export const partNames = (list: PartList, components: readonly EvalComponent[] | null | undefined): PartNames =>
  new Map([...(components ?? []).filter((c) => documentOf(c) !== null), ...(list ?? [])].map((p) => [p.id, p.name]));

/** The components that give the part values of their own: another part than the one of its document. */
export function ownValues(part: string, components: readonly EvalComponent[] | null | undefined): { id: string; name: string }[] {
  return (components ?? []).flatMap((c) => (c.shape.type === "part" && c.shape.document === part && Object.keys(c.shape.params ?? {}).length > 0 ? [{ id: c.id, name: c.name }] : []));
}

/** What an export of a custom part is called: `Carrier`, or `Carrier as Light carrier has it`. */
export function partSubject(part: string, at: string | null, names: PartNames): string {
  const name = names.get(part) ?? part;
  return at === null ? name : `${name} as ${names.get(at) ?? at} has it`;
}

/**
 * What an answer about an export is an answer about. The rocket's hash says
 * nothing of a part that no component places, so for a part the newest step
 * of the history goes with it, by its own id: answers are kept for longer than
 * a project is open, and a copy of one, or the next with the same name of a
 * folder, can have the same rocket and as many steps.
 */
export function exportBasis(s: Pick<AppState, "project">, part: string | null): string {
  const { projectId, snapshot } = s.project;
  const rocket = `${projectId ?? ""}/${snapshot?.evaluated?.model_hash ?? ""}`;
  if (part === null) return rocket;
  const [first, ...rest] = snapshot?.history?.steps ?? [];
  const head = rest.reduce((a, b) => (b.seq > a!.seq ? b : a), first);
  return `${rocket}@${head === undefined ? "" : `${head.seq}.${head.id}`}`;
}
