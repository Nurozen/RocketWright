/** A small project of custom parts, the definitions of a few kinds of feature as `part.help` gives them (`featureDefs.json`), and a session that takes edits to it, for the Parts page's tests. Test data only. */
import type { schema } from "@rw/contracts";
import type { RpcLike } from "../../state/rpc.ts";
import { type AppStore, createAppStore } from "../../state/store.ts";
import definitions from "./featureDefs.json";
import { featureForm, type FeatureForm } from "./featureForm.ts";

export function entry(id: string, over: Partial<schema.PartEntry> = {}): schema.PartEntry {
  return { id, name: id.charAt(0).toUpperCase() + id.slice(1), state: "current", features: 3, numbers: null, ...over };
}

const feature = (id: string, name: string, kind: string, over: Partial<schema.PartFeature> = {}): schema.PartFeature => ({ id, name, kind, status: "ok", fields: {}, ...over });

/** A plate with a hole and a rounded edge, as `part.get` answers it. */
export function plate(over: Partial<schema.PartGetOut> = {}): schema.PartGetOut {
  return {
    part: "plate",
    name: "Plate",
    revision: "r1",
    state: "current",
    params: [
      { name: "width", value: "40 mm" as never, kind: "length", description: "Across the plate", resolved: 40 },
      { name: "half", value: "= params.width / 2" as never, kind: "length", resolved: 20 },
    ],
    features: [
      feature("f1", "Outline", "sketch", {
        fields: {
          on: { plane: "xy" },
          entities: [
            { id: "p2", type: "point", at: [0, 0] },
            { id: "c3", type: "circle", center: "p2", radius: 20 },
          ],
        },
        frame: { origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 1, 0], normal: [0, 0, 1] },
      }),
      feature("f4", "Slab", "extrude", { fields: { profiles: { sketch: "f1", pick: "material" }, distance: "4 mm" } }),
      feature("f5", "Rounded edge", "fillet", { fields: { edges: [{ edge: "Slab/ex01" }], radius: "1 mm" } }),
    ],
    numbers: { bodies: 1 } as never,
    ...over,
  };
}

/** `part.help`: the list of kinds, or one kind's definition. */
export function helpOf(topic?: string): Partial<schema.PartHelpOut> {
  if (topic === undefined) return { summary: "", kinds: definitions.map((d) => ({ name: d.topic, summary: d.summary })) };
  const found = definitions.find((d) => d.topic === topic);
  if (found === undefined) throw new Error(`no kind ${topic}`);
  return found as never;
}
export const formOf = (kind: string): FeatureForm => {
  const { schema, example } = helpOf(kind);
  return featureForm(kind, schema, example);
};

export interface Sent {
  method: string;
  params: Record<string, unknown>;
}

type Answer = (params: Record<string, unknown>) => unknown;

/** A client that answers each method with `answers[method]` and records what it was sent. */
export function fakeSession(answers: Record<string, Answer>): { client: RpcLike; sent: Sent[]; edits: () => Record<string, unknown>[] } {
  const sent: Sent[] = [];
  const client = {
    hello: { coreVersion: "0.0.0-test" },
    on: () => () => undefined,
    onClose: () => () => undefined,
    close: () => undefined,
    call: async (method: string, params: Record<string, unknown>) => {
      sent.push({ method, params });
      const answer = answers[method];
      if (answer === undefined) throw new Error(`no answer for ${method}`);
      return answer(params);
    },
  } as unknown as RpcLike;
  return { client, sent, edits: () => sent.filter((s) => s.method === "part.edit").map((s) => s.params) };
}

/** `part.edit`'s answer to a change it took. */
export const took = (over: Partial<schema.PartEditOut> = {}): Partial<schema.PartEditOut> => ({ applied: true, summary: "done", model_hash: "h2", ...over });
export const refused = (messages: string[], hint: string | null = null): Partial<schema.PartEditOut> => ({ applied: false, summary: "refused", refused: { messages, hint } as never });

/** A connected store whose slices call `client`. */
export async function partsStore(client: RpcLike): Promise<AppStore> {
  const store = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-test" }) as never });
  await store.getState().project.connect(client, "p").catch(() => undefined);
  store.setState((s) => ({ ...s, project: { ...s.project, projectId: "p", connection: "open", snapshot: { history: null, evaluated: { model_hash: "h1", components: [{ id: "bay", name: "Payload bay" }] } } as never } }));
  return store;
}
