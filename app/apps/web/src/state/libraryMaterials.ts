/**
 * The materials of the project's `lib/` for the preview core, which is given
 * the model's own files and none of the library's. Without them a part in such
 * a material is previewed with no mass and with an error that the material is
 * not defined, and the save then adds the mass. The session merges them into
 * the model as defaults (`Library::eval_sources`), and so do these edits.
 */
import type { EvaluatedModel, PatchOp, schema } from "@rw/contracts";
import { sourceMaterialIds } from "../pages/components/source.ts";
import type { DeepReadonly } from "./deepReadonly.ts";

type Files = Readonly<Record<string, string | undefined>>;

const UNITS = { density: "kg/m^3", surface_density: "kg/m^2", line_density: "kg/m", yield_strength: "Pa" } as const;

/** Reading the files again for every key that is typed would take longer than the preview does. */
const written = new WeakMap<Files, ReadonlySet<string>>();

export function libraryMaterials(files: Files, committed: DeepReadonly<EvaluatedModel> | null | undefined): PatchOp[] {
  const all = Object.entries(committed?.materials ?? {});
  if (all.length === 0) return [];
  let own = written.get(files);
  if (own === undefined) written.set(files, (own = new Set(sourceMaterialIds(files))));
  return all.flatMap(([id, m]): PatchOp[] => {
    if (m === undefined || own.has(id)) return [];
    const value: schema.Material = Object.fromEntries(Object.entries(UNITS).flatMap(([k, unit]) => (m[k as keyof typeof UNITS] == null ? [] : [[k, `${m[k as keyof typeof UNITS]!} ${unit}`]])));
    return [{ op: "add", path: `/materials/${id}`, value } as PatchOp];
  });
}
