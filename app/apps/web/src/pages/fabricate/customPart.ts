/**
 * Fabricate and the project's custom parts (R6.11). A custom part is exported
 * by itself, as its document has it: it is chosen instead of components, not
 * among them, and one that no component places can be chosen too.
 */
import type { schema } from "@rw/contracts";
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
  if (typed.length > 0) return { components: typed, part: null, leftOut: custom };
  const part = documents.get(custom[0] ?? "") ?? null;
  return { components: [], part, leftOut: custom.filter((id) => documents.get(id) !== part) };
}

/** Why some of what was picked is not in the export; null when all of it is. */
export function leftOutLine(names: readonly string[], part: boolean): string | null {
  if (names.length === 0) return null;
  return `${listWords(names)} ${names.length === 1 ? "is" : "are"} left out: ${part ? "custom parts are exported one at a time" : "a custom part is exported by itself"}.`;
}

/** The custom parts' names by id. */
export const partNames = (list: PartList): PartNames => new Map((list ?? []).map((p) => [p.id, p.name]));

/** The rocket's name for a part, where it gives the part values of its own: those are not in the file. */
export function ownValues(part: string, components: readonly EvalComponent[] | null | undefined): string[] {
  return (components ?? []).flatMap((c) => (c.shape.type === "part" && c.shape.document === part && Object.keys(c.shape.params ?? {}).length > 0 ? [c.name] : []));
}

/**
 * What an answer about an export is an answer about. The rocket's hash says
 * nothing of a part that no component places, so for a part the newest step
 * of the history goes with it.
 */
export function exportBasis(s: Pick<AppState, "project">, part: string | null): string | null {
  const hash = s.project.snapshot?.evaluated?.model_hash ?? null;
  if (part === null || hash === null) return hash;
  return `${hash}@${(s.project.snapshot?.history?.steps ?? []).reduce((n, step) => Math.max(n, step.seq), 0)}`;
}
