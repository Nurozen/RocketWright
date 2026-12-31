/**
 * Which constraints and sizes fight. The solver names those it could not meet,
 * often only the last one said; what that one stands against is found by
 * leaving out others for as long as it still does not solve. What is then left
 * solves without any one of them. Pure but for `fails`, which asks the solver.
 */
import type { SketchFields } from "./model.ts";

const only = (f: SketchFields, ids: ReadonlySet<string>): SketchFields => ({ ...f, constraints: f.constraints.filter((c) => ids.has(c.id)), dimensions: f.dimensions.filter((d) => d.driven === true || ids.has(d.id)) });

/** `named` are the solver's own, and stay. `fails` answers null when it is no longer worth knowing; so does this. */
export async function fighting(fields: SketchFields, named: readonly string[], fails: (f: SketchFields) => Promise<boolean | null>): Promise<string[] | null> {
  let left = [...fields.constraints, ...fields.dimensions.filter((d) => d.driven !== true)].map((x) => x.id).filter((id) => !named.includes(id));
  for (let size = left.length, i = 0; left.length > 0; ) {
    const less = [...left.slice(0, i), ...left.slice(i + size)];
    const still = await fails(only(fields, new Set([...named, ...less])));
    if (still === null) return null;
    if (still) left = less;
    else i += size;
    if (i < left.length) continue;
    if (size === 1) break;
    size = Math.ceil(size / 2);
    i = 0;
  }
  return [...left, ...named];
}
