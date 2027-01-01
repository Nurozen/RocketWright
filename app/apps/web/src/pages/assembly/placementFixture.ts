/**
 * The night-launch rocket with its custom parts, for the placement tests: the
 * real preview core over the fixture's own files, and a session that takes
 * edits to them. The shapes are compared by a CAD worker, which is not here,
 * so a test says what was found (`solids`). Test data only.
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { CheckReport, EvaluatedModel, HistoryStep, PatchOp, schema } from "@rw/contracts";
import { MockRpc } from "@rw/contracts/mock";
import { loadRwWasm } from "@rw/rw-wasm";
import { parse, stringify } from "smol-toml";
import type { FaceSet } from "../../viewport/componentFaces.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { type AppStore, createAppStore } from "../../state/store.ts";
import { fromRwWasm, type PreviewCore } from "../../state/wasm.ts";

// By path: the bundler takes `new URL(…, import.meta.url)` for an asset of the page.
const repo = join(dirname(fileURLToPath(import.meta.url)), "../../../../../..");
const ROCKET = "rocket.rw.toml";
const MANIFEST = "rocketwright.toml";

export type Files = Record<string, string>;

export function litFiles(): Files {
  const root = join(repo, "fixtures/night-launch-lit");
  const out: Files = {};
  const walk = (dir: string, prefix: string): void => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p, `${prefix}${name}/`);
      else out[`${prefix}${name}`] = readFileSync(p, "utf8");
    }
  };
  walk(root, "");
  return out;
}

export async function litCore(): Promise<Required<PreviewCore>> {
  return fromRwWasm(await loadRwWasm(readFileSync(join(repo, "app/packages/rw-wasm/pkg/rw_wasm_bg.wasm")))) as Required<PreviewCore>;
}

/** The files with `ops` written into the rocket's, or the manifest's. Only what placing a part writes, and what is edited beside it. */
export function written(files: Files, ops: readonly PatchOp[]): Files {
  const doc = parse(files[ROCKET]!) as Record<string, unknown>;
  const manifest = parse(files[MANIFEST]!) as Record<string, unknown>;
  for (const op of ops) {
    const all = op.path.split("/").slice(1);
    const path = all[0] === "project" ? all.slice(1) : all;
    const root = all[0] === "project" ? manifest : doc;
    const at = path.slice(0, -1).reduce((t, k) => t[k] as Record<string, unknown>, root);
    if (op.op === "remove") delete at[path.at(-1)!];
    else at[path.at(-1)!] = (op as { value: unknown }).value;
  }
  return { ...files, [ROCKET]: stringify(doc), [MANIFEST]: stringify(manifest) };
}

export const DONE: schema.SolidsReport = {
  state: "done",
  meetings: [
    { a: { component: "carrier" }, b: { component: "light_strip", copy: 1 }, how: "contact" },
    { a: { component: "carrier" }, b: { component: "nose" }, how: "apart" },
  ],
  fits: [{ a: { component: "carrier" }, tube: "payload_tube", clearance: 0.01, wall: { component: "payload_coupler" }, tube_clearance: 0.0125 }],
};

export interface LitSession {
  store: AppStore;
  /** The files as written. */
  files(): Files;
  /** Each step that was written: its title and its edits. */
  steps: { label: string | null; ops: PatchOp[] }[];
  /** The worker's answer, or that it has not come, for the rocket as it is. */
  solids(report: schema.SolidsReport | null, diagnostics?: schema.Diagnostic[]): void;
  /** The comparison of the shapes of a draft: each is answered when `answer` is called. */
  asked: { ops: PatchOp[]; answer(report: schema.SolidsReport, found?: schema.Diagnostic[]): void }[];
  /** Goes back to how the rocket was before the step `n` counted from 1. */
  restore(n: number): void;
  list: schema.PartEntry[];
  /** The faces of a component, for a test that has any: there is no session here to list them. */
  faces: Record<string, FaceSet>;
  /** What a dry run answers for the rocket, when the session has parts built that the core can only wait for; held until `answer`. */
  built: { numbers: Record<string, number>; answer: Promise<void> } | null;
  /** Holds the answer to every write, as the CAD worker does when it has a face to measure. */
  writing: Promise<void> | null;
  /** How long after its answer a write is pushed (ms). */
  late: number;
  /** Somebody else writes `ops`. */
  other(ops: readonly PatchOp[]): void;
}

const entry = (id: string, name: string, over: Partial<schema.PartEntry> = {}): schema.PartEntry => ({ id, name, state: "current", features: 3, numbers: null, ...over });

/** A connected store over the fixture, whose edits are evaluated by the real core. */
export async function litSession(core: Required<PreviewCore>): Promise<LitSession> {
  let files = litFiles();
  let report: schema.SolidsReport | null = DONE;
  let extra: schema.Diagnostic[] = [];
  const steps: LitSession["steps"] = [];
  const before: Files[] = [];
  const asked: LitSession["asked"] = [];
  const list = [entry("carrier", "Light carrier"), entry("light_strip", "Light strip"), entry("sled", "Electronics sled"), entry("led", "LED light")];
  const history: Pick<HistoryStep, "seq" | "title" | "origin" | "kind" | "files">[] = [];
  const read = (of: Files, ops: PatchOp[] = []) => {
    const { evaluated, check } = core.applyAndCheck({ files: of, ops });
    return { evaluated, check: { ...check, solids: report, diagnostics: [...check.diagnostics, ...extra] } as CheckReport };
  };
  const rest = { ...new MockRpc().snapshot(), runs: { runs: [] }, sidecar: { state: "ready" as const, version: core.coreVersion() } };
  const snapshot = () => {
    const now = read(files);
    return { ...rest, evaluated: now.evaluated as EvaluatedModel, check: now.check, files: { files, model_hash: now.evaluated.model_hash }, history: { steps: [...history], revisions: [] } };
  };
  const heard = new Map<string, (p: unknown) => void>();
  const show = (): void => heard.get("project.snapshot")!({ subscriptionId: "s", snapshot: snapshot() });
  const client = {
    hello: { coreVersion: core.coreVersion() },
    on: (topic: string, handler: (p: unknown) => void) => {
      heard.set(topic, handler);
      return () => undefined;
    },
    onClose: () => () => undefined,
    close: () => undefined,
    call: async (method: string, params: { ops?: PatchOp[]; dry_run?: boolean; solids?: boolean; label?: string }) => {
      if (method === "project.subscribe") return { subscriptionId: "s", snapshot: snapshot() };
      if (method === "part.list") return { parts: structuredClone(list) };
      if (method !== "model.patch") throw new Error(`no answer for ${method}`);
      const old = read(files).check;
      const now = read(files, params.ops);
      const changed = { "mass.liftoff": [old.mass.liftoff, now.check.mass.liftoff], "mass.cg": [old.mass.cg, now.check.mass.cg], "stability.liftoff": [old.stability.liftoff, now.check.stability.liftoff] };
      if (params.dry_run === true && params.solids !== true && session.built !== null) {
        for (const [k, v] of Object.entries(session.built.numbers)) (changed as Record<string, number[]>)[k] = [(changed as Record<string, number[]>)[k]![0]!, v];
        await session.built.answer;
      }
      const out = { model_hash: now.evaluated.model_hash, dry_run: params.dry_run === true, files: [], delta: { changed, new_diagnostics: [], resolved_diagnostics: [] } };
      if (params.dry_run === true && params.solids === true) return new Promise((done) => asked.push({ ops: params.ops!, answer: (r, found = []) => done({ ...out, solids: r, diagnostics: [...now.check.diagnostics.filter((d) => !extra.includes(d)), ...found] }) }));
      if (params.dry_run === true) return out;
      if (session.writing !== null) await session.writing;
      before.push(files);
      files = written(files, params.ops!);
      steps.push({ label: params.label ?? null, ops: params.ops! });
      history.push({ seq: history.length + 1, title: params.label ?? "", origin: "ui", kind: "mutation", files: [] });
      report = { state: "pending" };
      extra = [];
      // The push comes after the answer.
      setTimeout(show, session.late);
      return out;
    },
  } as unknown as RpcLike;
  const store = createAppStore({ loadWasm: async () => core });
  await store.getState().project.connect(client, "p");
  const session: LitSession = {
    store,
    built: null,
    writing: null,
    late: 0,
    other(ops) {
      files = written(files, ops);
      show();
    },
    files: () => files,
    steps,
    list,
    asked,
    faces: {},
    solids(next, diagnostics = []) {
      report = next;
      extra = diagnostics;
      show();
    },
    restore(n) {
      files = before[n - 1]!;
      report = DONE;
      show();
    },
  };
  return session;
}
