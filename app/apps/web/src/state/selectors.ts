/** Derived views over the store (pure; safe for `useAppState`). */
import type { CheckReport } from "@rw/contracts";
import { unsavedParts } from "./slices/partFeatures.ts";
import { selectedComponentIds } from "./slices/selection.ts";
import type { DeepReadonly } from "./deepReadonly.ts";
import { statusOf, type StatusView } from "./status.ts";
import type { AppState, DraftSlice } from "./types.ts";

export { followRerun, rowKey, runRows, type RunRow } from "./slices/runs.ts";

/** The current model hash (evaluated, else files). */
export function modelHash(s: AppState): string | null {
  const snap = s.project.snapshot;
  return snap?.evaluated?.model_hash ?? snap?.files.model_hash ?? null;
}

/** Header `Check model` status. */
export function checkStatus(s: AppState): StatusView {
  return statusOf({ kind: "check", report: (s.project.snapshot?.check ?? null) as CheckReport | null, modelHash: modelHash(s), partCount: s.project.snapshot?.evaluated?.components.length });
}

/** The project evaluated and has no parts (R0.3a). False while the model is unknown: a broken model is not an empty one. */
export function hasNoParts(s: AppState): boolean {
  return s.project.snapshot?.evaluated?.components.length === 0;
}

/** Header save state: Modified while a draft is pending or a custom part has a feature or a sketch that is only open, else Saved. */
export function saveStatus(s: AppState): StatusView {
  return statusOf({ kind: "draft", ops: s.draft.ops, open: unsavedParts(s.parts, s.ui.units).length });
}

/**
 * The check of the rocket as the draft has it: the preview's own, or the saved
 * one with what the session's dry run says the draft changes. The saved one
 * until there is either.
 */
export function draftedReport(check: DeepReadonly<CheckReport> | null, draft: DeepReadonly<Pick<DraftSlice, "ops" | "previewCheck" | "delta">>): DeepReadonly<CheckReport> | null {
  if (check === null || draft.ops.length === 0) return check;
  if (draft.previewCheck !== null) return draft.previewCheck;
  const out: Record<string, unknown> = { ...check };
  for (const [path, change] of Object.entries(draft.delta?.changed ?? {})) {
    const now = change?.[1];
    const [group, key] = path.split(".") as [string, string];
    const was = out[group];
    if (now != null && typeof was === "object" && was !== null) out[group] = { ...was, [key]: now };
  }
  return out as unknown as DeepReadonly<CheckReport>;
}

export interface ExportRunChoice {
  /** `<sim>/<run-id>`, what `export.file` takes. */
  ref: string;
  sim: string;
  label: string;
}

export interface ExportChoices {
  noParts: boolean;
  /** Flown runs with a series to write as CSV, outdated ones included: the file is still what flew. */
  runs: ExportRunChoice[];
  /** The components' names by id, for what a file is without. */
  names: Readonly<Record<string, string>>;
}

export function exportChoices(s: AppState): ExportChoices {
  const runs = (s.project.snapshot?.runs.runs ?? []).flatMap((r): ExportRunChoice[] => (r.kind === "flight" && (r.status === "complete" || r.status === "outdated") && r.run_id != null ? [{ ref: `${r.sim}/${r.run_id}`, sim: r.sim, label: `${r.sim_name} (${r.run_id})` }] : []));
  return { noParts: hasNoParts(s), runs, names: Object.fromEntries((s.project.snapshot?.evaluated?.components ?? []).map((c) => [c.id, c.name])) };
}

export function selectedComponents(s: AppState): string[] {
  return selectedComponentIds(s.selection.refs);
}
