/**
 * The calls that make a second part like the first. The session has no copy
 * op, and the page never writes a file, so the copy is made as a person would
 * make it: the same features, one `part_edit`, all or none.
 *
 * A face or an edge is remembered by a name made of the ids of the features
 * and lines it came from, so the copy only means the same when every id is the
 * same. Ids are handed out in one sequence, a feature's before those of the
 * things drawn in it. The copy is therefore built in the order of the ids, and
 * an id the original no longer uses is spent on a sketch that is deleted
 * again. `sameIds` checks the answer: a copy that came out otherwise is not
 * kept.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/deepReadonly.ts";

type Json = Record<string, unknown>;
type Part = DeepReadonly<Pick<schema.PartGetOut, "name" | "description" | "params" | "features" | "appearances">>;

/** The sketch's lists, in the order the session reads them. */
const ITEMS = ["entities", "constraints", "dimensions", "shapes"] as const;

/** `f18` is 18; null for something that is no id of the sequence. */
export function idNumber(id: string): number | null {
  const m = /^[a-z]+([1-9][0-9]*)$/.exec(id);
  return m === null ? null : Number(m[1]);
}

/** A name for the copy that no part has yet: "Sled copy", "Sled copy 2". */
export function copyName(name: string, taken: readonly string[]): string {
  const used = new Set(taken.map((t) => t.toLowerCase()));
  for (let n = 1; ; n++) {
    const candidate = n === 1 ? `${name} copy` : `${name} copy ${n}`;
    if (!used.has(candidate.toLowerCase())) return candidate;
  }
}

interface Made {
  n: number;
  ops: Json[];
}

/** The ops, or why this part cannot be copied. */
export function duplicateOps(part: Part, name: string): { ok: true; ops: Json[] } | { ok: false; reason: string } {
  const made: Made[] = [];
  for (const f of part.features) {
    const n = idNumber(f.id);
    if (n === null) return { ok: false, reason: `its feature "${f.name}" has the id ${f.id}, which a copy cannot be given` };
    const fields: Json = { ...f.fields };
    const items: { n: number; list: string; item: unknown }[] = [];
    if (f.kind === "sketch") {
      for (const list of ITEMS) {
        for (const item of (fields[list] as Json[] | undefined) ?? []) {
          const at = idNumber(String(item["id"]));
          if (at === null) return { ok: false, reason: `"${f.name}" holds something with the id ${String(item["id"])}, which a copy cannot be given` };
          items.push({ n: at, list, item });
        }
        delete fields[list];
      }
    }
    made.push({ n, ops: [{ op: "add_feature", name: f.name, feature: { kind: f.kind, ...fields } }] });
    for (const i of items) made.push({ n: i.n, ops: [{ op: "edit_sketch", feature: f.id, [i.list]: [i.item] }] });
  }
  made.sort((a, b) => a.n - b.n);

  const ops: Json[] = [{ op: "create_part", name, ...(part.description == null ? {} : { description: part.description }) }];
  for (const p of part.params ?? []) ops.push({ op: "set_param", name: p.name, value: p.value, kind: p.kind, add: true, ...(p.description == null ? {} : { description: p.description }) });
  let next = 1;
  for (const m of made) {
    if (m.n < next) return { ok: false, reason: `two things in it have the number ${m.n}` };
    if (m.n > next) {
      const spare = `f${next}`;
      const points = Array.from({ length: m.n - next - 1 }, () => ({ type: "point", at: [0, 0] }));
      ops.push({ op: "add_feature", name: "Unused", feature: { kind: "sketch", on: { plane: "xy" }, entities: points } }, { op: "delete_feature", feature: spare });
    }
    ops.push(...m.ops);
    next = m.n + 1;
  }

  // Back into the original's order, where a feature was moved after it was made.
  const order = made.flatMap((m) => m.ops.filter((o) => o["op"] === "add_feature").map(() => `f${m.n}`));
  const wanted = part.features.map((f) => f.id);
  for (let i = 1; i < wanted.length; i++) {
    const id = wanted[i]!;
    const after = wanted[i - 1]!;
    if (order[order.indexOf(after) + 1] === id) continue;
    order.splice(order.indexOf(id), 1);
    order.splice(order.indexOf(after) + 1, 0, id);
    ops.push({ op: "move_feature", feature: id, after });
  }
  // Written in their order: a later look wins.
  for (const a of part.appearances ?? []) {
    const { on, ...look } = a as Json;
    ops.push({ op: "set_appearance", on, look });
  }
  for (const f of part.features) if (f.status === "suppressed") ops.push({ op: "suppress_feature", feature: f.id });
  return { ok: true, ops };
}

/** Every id of the copy is the original's: `ids` is the reply's, from what the call named to what it became. */
export function sameIds(part: Part, ids: DeepReadonly<Record<string, string>>): boolean {
  const features = new Set(part.features.map((f) => f.id));
  const items = part.features.flatMap((f) => (f.kind === "sketch" ? ITEMS.flatMap((l) => ((f.fields?.[l] as readonly DeepReadonly<Json>[] | undefined) ?? []).map((i) => `${f.id}/${String(i["id"])}`)) : []));
  if (items.some((key) => ids[key] !== key.slice(key.indexOf("/") + 1))) return false;
  return Object.entries(ids).every(([key, id]) => key.includes("/") || features.has(id) || key === "Unused");
}
