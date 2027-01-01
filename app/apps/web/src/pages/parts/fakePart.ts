/**
 * The plate behind a session that rebuilds it: it takes the edits the Parts
 * page makes, says what each does to every feature, and keeps none of a dry
 * run. What builds and what does not is for each test to say. Test data only.
 */
import type { schema } from "@rw/contracts";
import { RpcCallError } from "../../state/rpc.ts";
import { plate, refused } from "./fixtures.ts";

type Feature = schema.PartFeature;
type Outcome = Partial<Pick<Feature, "message" | "hint" | "lost">>;
type Op = Record<string, unknown>;

export interface FakePart {
  features: Feature[];
  /** Why a feature does not build, or null when it does. `before` are the features that stand before it. */
  judge: (f: Feature, before: readonly Feature[]) => Outcome | null;
  doc: () => schema.PartGetOut;
  edit: (p: Record<string, unknown>) => unknown;
  /** The edits that were kept, each one step of the history. */
  steps: string[];
}

const mm = (v: unknown): number => Number.parseFloat(String(v));
const SAID = { message: undefined, hint: undefined, lost: undefined };

/** The session's answer to an edit of a part that is no longer as it was read. */
export const changedSince = (part: string): RpcCallError =>
  new RpcCallError("api_error", `\`${part}\` was changed since that revision; nothing is written`, { code: "conflict", message: "", hint: "read the part again" });

export function fakePart(over: Partial<Pick<FakePart, "judge" | "features">> = {}): FakePart {
  let next = 10;
  let revision = 1;
  const me: FakePart = {
    features: plate().features as Feature[],
    judge: () => null,
    steps: [],
    doc: () => plate({ revision: `r${revision}`, features: me.features, meshes: meshesOf(me.features), numbers: { bodies: meshesOf(me.features).length } as never }),
    edit(p) {
      if (p["if_revision"] !== undefined && p["if_revision"] !== `r${revision}`) throw changedSince("plate");
      const list = me.features.map((f) => ({ ...f, fields: { ...f.fields } }));
      const first = next;
      for (const op of p["ops"] as Op[]) apply(list, op);
      const built = rebuild(list);
      const was = new Map(me.features.map((f) => [f.id, f]));
      const changes = built.flatMap((f) => {
        const old = was.get(f.id);
        if (old !== undefined && JSON.stringify({ ...old, ...SAID }) === JSON.stringify({ ...f, ...SAID }) && old.message === f.message) return [];
        return [{ ...f, change: old === undefined ? "added" : "changed", was: old?.status }];
      });
      const out = { applied: false, summary: "", features: changes, meshes: meshesOf(built), numbers: { bodies: meshesOf(built).length }, problems: [] };
      const refusal = refused(["a feature would fail"]) as { refused: object };
      const breaks = changes.some((f) => f.status === "failed" && f.was !== "failed");
      if (p["dry_run"] === true || (breaks && p["allow_errors"] !== true)) next = first;
      if (breaks && p["allow_errors"] !== true) return { ...out, refused: { ...refusal.refused, reason: "feature_errors" } };
      if (p["dry_run"] === true) return out;
      me.features = built;
      me.steps.push(String(p["label"]));
      revision++;
      return { ...out, applied: true, model_hash: `h${revision}` };
    },
    ...over,
  };

  function apply(list: Feature[], op: Op): void {
    const at = list.findIndex((f) => f.id === op["feature"]);
    const put = (f: Feature): void => {
      const place = op["after"] ?? op["before"];
      const to = place === undefined ? list.length : list.findIndex((x) => x.id === place) + (op["after"] === undefined ? 0 : 1);
      list.splice(to, 0, f);
    };
    switch (op["op"]) {
      case "add_feature": {
        const { kind, ...fields } = op["feature"] as Record<string, unknown>;
        put({ id: `f${next++}`, kind: kind as string, name: op["name"] as string, status: "ok", fields });
        return;
      }
      case "change_feature":
        for (const [key, value] of Object.entries(op["set"] as Record<string, unknown>)) {
          if (value === null) delete list[at]!.fields![key];
          else list[at]!.fields![key] = value as never;
        }
        return;
      case "suppress_feature":
        list[at] = { ...list[at]!, status: op["suppressed"] === false ? "ok" : "suppressed" };
        return;
      case "move_feature":
        put(list.splice(at, 1)[0]!);
        return;
      case "rename_feature":
        list[at] = { ...list[at]!, name: op["name"] as string };
        return;
      case "delete_feature":
        list.splice(at, 1);
        return;
      default:
        throw new Error(`the fake part does not know ${String(op["op"])}`);
    }
  }

  function rebuild(list: readonly Feature[]): Feature[] {
    const out: Feature[] = [];
    for (const f of list) {
      const { message: _m, hint: _h, lost: _l, ...plain } = f;
      const why = f.status === "suppressed" ? null : me.judge(f, out);
      out.push(why === null ? { ...plain, status: f.status === "suppressed" ? "suppressed" : "ok" } : { ...plain, status: "failed", ...why });
    }
    return out;
  }
  return me;
}

/** The slab as high as its extrusion, while that is built. */
function meshesOf(features: readonly Feature[]): schema.PartMesh[] {
  const slab = features.find((f) => f.id === "f4");
  return slab?.status === "ok" ? [{ body: "f4", key: `slab${mm(slab.fields?.["distance"])}`, bytes: 1 }] : [];
}

/** A round of up to 0.9 mm builds, as on a 1.8 mm wall; its answer to a larger one is the kernel's. */
export const upTo = (largest: number): FakePart["judge"] => (f) =>
  f.kind === "fillet" && mm(f.fields?.["radius"]) > largest
    ? { message: `the fillet is larger than the faces beside its edges allow, at the edge at (20.0, 0.0, 4.0): the kernel could not build it; it builds at a radius of ${largest} mm`, hint: `it builds with a radius of ${largest} mm` }
    : null;

/** A round fails when the slab it is on does not stand before it; what it was made on is then gone. */
export const needsSlab: FakePart["judge"] = (f, before) =>
  f.kind === "fillet" && !before.some((x) => x.id === "f4" && x.status === "ok")
    ? { message: "1 edge is gone", lost: (f.fields!["edges"] as { edge: string }[]).map((e) => ({ kind: "edge", name: e.edge })) }
    : null;
