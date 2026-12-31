/**
 * What the components tree says of custom parts: that a row is one, whose work
 * it is, whether it is built, and which of the project's parts are not in the
 * rocket. The session's list says how each part's build went; until it has
 * answered, the evaluated model tells built from not built.
 */
import { useEffect } from "react";
import type { schema } from "@rw/contracts";
import { useAppState, type AppStore, type DeepReadonly } from "../../state/index.ts";
import { byAgent, stepsOn, type Step } from "../parts/coedit.ts";
import { stateNote, unbuilt } from "../parts/model.ts";
import type { Component } from "./placement.ts";

export interface PartMark {
  document: string;
  /** Null when the history does not say who made it. */
  author: "agent" | "person" | null;
  build: "built" | "building" | "failed" | "differs";
  /** All of it in words, for the row's tooltip and for a reader who cannot see the icons. */
  title: string;
}

export interface LoosePart {
  document: string;
  name: string;
  mark: PartMark;
}

type Entry = DeepReadonly<schema.PartEntry>;
type Model = DeepReadonly<Pick<schema.EvaluatedModel, "components" | "parts">>;
type History = Parameters<typeof stepsOn>[0];

/** Whose the part is: who changed it last, told apart from who made it. */
function authorship(steps: readonly Step[]): { author: PartMark["author"]; words: string | null } {
  const last = steps.at(-1);
  if (last === undefined) return { author: null, words: null };
  const agent = byAgent(last);
  const all = steps.every((s) => byAgent(s) === agent);
  return { author: agent ? "agent" : "person", words: all ? (agent ? "made by the agent" : "made by hand") : agent ? "last changed by the agent" : "last changed by hand" };
}

function markOf(document: string, entry: Entry | undefined, status: schema.PartStatus | undefined, history: History): PartMark {
  const { author, words } = authorship(stepsOn(history, document));
  const state = entry?.state ?? (status === "cyclic" ? "cyclic" : status === "pending" ? "pending" : "current");
  const said = stateNote({ state, ...(entry?.state_message != null ? { state_message: entry.state_message } : {}) })?.text ?? null;
  const build = unbuilt(state) ? "building" : state === "current" ? "built" : state === "differs" ? "differs" : "failed";
  const note = said ?? (build === "building" ? "Its shape is still being built, so its mass is missing from the rocket." : null);
  return { document, author, build, title: [`Custom part${words === null ? "" : `, ${words}`}.`, note].filter((x) => x !== null).join(" ") };
}

/** The mark of every component that is a custom part, by its id. */
export function partMarks(model: Model | null, list: readonly Entry[] | null, history: History): ReadonlyMap<string, PartMark> {
  const by = new Map((list ?? []).map((p) => [p.id, p]));
  return new Map(
    (model?.components ?? []).flatMap((c) => {
      if (c.shape.type !== "part") return [];
      const { document, status } = c.shape;
      const mark = markOf(document, by.get(document), model?.parts?.[document]?.status ?? status, history);
      const held = c.shape.mount?.status === "invalid" ? " It is not where its placement says: open Placement to put it right." : "";
      return [[c.id, held === "" ? mark : { ...mark, title: mark.title + held }] as const];
    }),
  );
}

/** The project's parts that are neither in the rocket nor used by another part. Only the list knows the second. */
export function looseParts(components: readonly Component[], list: readonly Entry[] | null, history: History): LoosePart[] {
  const placed = new Set(components.flatMap((c) => (c.shape.type === "part" ? [c.shape.document] : [])));
  return (list ?? []).filter((p) => !placed.has(p.id) && (p.used_by ?? []).length === 0).map((p) => ({ document: p.id, name: p.name, mark: markOf(p.id, p, undefined, history) }));
}

/** How often a part that is being built is asked for again, in case its last push was missed (ms). */
const BUILD_POLL_MS = 3000;

/** Keeps the list of parts as the project has it, for a page that shows where they are and not what is in them. A project without parts asks nothing. */
export function usePartList(store: AppStore): void {
  const wanted = useAppState(store, (s) => s.project.connection === "open" && Object.keys(s.project.snapshot?.evaluated?.parts ?? {}).length > 0);
  const history = useAppState(store, (s) => s.project.snapshot?.history ?? null);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated ?? null);
  const waiting = useAppState(store, (s) => (s.parts.list ?? []).some((p) => unbuilt(p.state)));
  useEffect(() => {
    if (wanted) void store.getState().parts.readList();
  }, [store, wanted, history, evaluated]);
  useEffect(() => {
    if (!wanted || !waiting) return;
    const timer = setInterval(() => void store.getState().parts.readList(), BUILD_POLL_MS);
    return () => clearInterval(timer);
  }, [store, wanted, waiting]);
}
