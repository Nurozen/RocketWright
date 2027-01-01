/**
 * Which step of the Parts workspace asserts which item of the interaction
 * checklist (`tests/bar/cad/checklist-map.json`). The checklist gives no part
 * marks, so an item belongs to exactly one step: the one that builds the last
 * control it needs. The map is a list rather than an object, since JSON would
 * keep one of two entries for the same item without a word.
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { BAR_DATA_DIR } from "./paths.ts";

export const CHECKLIST_PATH = join(BAR_DATA_DIR, "cad/interaction-checklist.md");
export const CHECKLIST_MAP_PATH = join(BAR_DATA_DIR, "cad/checklist-map.json");

/** The steps that build controls of the workspace and so can own an item. */
export const CHECKLIST_STEPS = ["5.1", "5.2", "5.3", "5.4", "5.5", "6.1", "6.2", "6.3", "6.4", "6.5", "7.1", "7.2", "7.3"] as const;
export type ChecklistStep = (typeof CHECKLIST_STEPS)[number];

export interface ChecklistMap {
  about: string;
  /** `spec`: the one of `app/e2e` that holds the item with the real CAD worker. */
  items: { item: string; step: ChecklistStep; spec: string; last_control: string }[];
  /** Controls an earlier phase adds to what an item covers once they exist; the item's owner stays. */
  added_later: { item: string; step: string; control: string }[];
}

/** The ids of the checklist's items, in its order. */
export function checklistItems(markdown: string = readFileSync(CHECKLIST_PATH, "utf8")): string[] {
  return [...markdown.matchAll(/^- \*\*(K\d{2})\*\* /gm)].map((m) => m[1]!);
}

export function loadChecklistMap(path = CHECKLIST_MAP_PATH): ChecklistMap {
  return JSON.parse(readFileSync(path, "utf8")) as ChecklistMap;
}

/** The items a spec says it holds: each by itself, or the first and the last of some. */
export function itemsNamed(text: string): string[] {
  return [...text.matchAll(/\bK(\d{2})(?: to K(\d{2}))?\b/g)].flatMap(([, from, to]) => Array.from({ length: Number(to ?? from) - Number(from) + 1 }, (_, i) => `K${String(Number(from) + i).padStart(2, "0")}`));
}

/** What is wrong with a map, one line each; empty when every item has one owner. */
export function checklistMapProblems(map: Pick<ChecklistMap, "items">, items: readonly string[] = checklistItems()): string[] {
  const problems: string[] = [];
  for (const id of items) {
    const owners = map.items.filter((e) => e.item === id).map((e) => e.step);
    if (owners.length === 0) problems.push(`${id} has no step`);
    if (owners.length > 1) problems.push(`${id} has ${owners.length} steps: ${owners.join(", ")}`);
  }
  for (const e of map.items) {
    if (!items.includes(e.item)) problems.push(`${e.item} is not an item of the checklist`);
    if (!(CHECKLIST_STEPS as readonly string[]).includes(e.step)) problems.push(`${e.item}: ${e.step} is not a step that builds the workspace`);
    if (e.last_control.trim() === "") problems.push(`${e.item}: name the last control it needs`);
  }
  return problems;
}

/** The items one step asserts, in checklist order. */
export function itemsOf(step: ChecklistStep, map: ChecklistMap = loadChecklistMap()): string[] {
  return map.items.filter((e) => e.step === step).map((e) => e.item);
}
