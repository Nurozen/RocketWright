/** The Parts page's slice over a fake session: what it asks for, what it shows, and what it says when an edit is refused. */
import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { entry, fakeSession, partsStore, plate, refused, took } from "../../pages/parts/fixtures.ts";
import { RpcCallError } from "../rpc.ts";
import type { AppStore } from "../store.ts";

/** A project whose list and documents the edits change. */
function project(parts: schema.PartEntry[] = [entry("plate"), entry("sled")]) {
  const world = { parts, edit: (_: Record<string, unknown>): unknown => took() };
  const session = fakeSession({
    "part.list": () => ({ parts: world.parts }),
    "part.get": ({ part }) => plate({ part: part as string, name: world.parts.find((p) => p.id === part)?.name ?? "?" }),
    "part.edit": (p) => world.edit(p),
  });
  return { ...session, world };
}

const slice = (store: AppStore) => store.getState().parts;
const settled = () => new Promise((r) => setTimeout(r, 0));

describe("reading", () => {
  it("opens the first part, keeps the one that is open, and falls back when it is gone", async () => {
    const { client, world } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(slice(store)).toMatchObject({ open: "plate", doc: { part: "plate" } });
    slice(store).show("sled");
    expect(slice(store)).toMatchObject({ open: "sled", doc: null });
    await settled();
    await slice(store).refresh();
    expect(slice(store)).toMatchObject({ open: "sled", doc: { part: "sled" } });
    world.parts = [entry("plate")];
    await slice(store).refresh();
    expect(slice(store)).toMatchObject({ open: "plate", doc: { part: "plate" } });
    world.parts = [];
    await slice(store).refresh();
    expect(slice(store)).toMatchObject({ list: [], open: null, doc: null });
  });

  it("keeps the chosen feature over a re-read, and drops it with its part or when it is deleted", async () => {
    let features = plate().features;
    const { client } = fakeSession({ "part.list": () => ({ parts: [entry("plate"), entry("sled")] }), "part.get": ({ part }) => plate({ part: part as string, features }) });
    const store = await partsStore(client);
    await slice(store).refresh();
    slice(store).selectFeature("f4");
    await slice(store).refresh();
    expect(slice(store).feature).toBe("f4");
    features = features.filter((f) => f.id !== "f4");
    await slice(store).refresh();
    expect(slice(store).feature).toBeNull();
    slice(store).selectFeature("f1");
    slice(store).show("sled");
    expect(slice(store).feature).toBeNull();
  });

  it("does not read a document again that the list says is as it was read", async () => {
    let row: Partial<schema.PartEntry> = { revision: "r1", state: "pending" };
    let doc: Partial<schema.PartGetOut> = { state: "pending", meshes: [] };
    const { client, sent } = fakeSession({ "part.list": () => ({ parts: [entry("plate", row)] }), "part.get": () => plate(doc), "part.names": () => ({ part: "plate", revision: "r1", total: 0, names: [] }) });
    const store = await partsStore(client);
    const gets = () => sent.filter((s) => s.method === "part.get").length;
    const read = async (more: { row?: Partial<schema.PartEntry>; doc?: Partial<schema.PartGetOut> } = {}) => {
      row = { ...row, ...more.row };
      doc = { ...doc, ...more.doc };
      await slice(store).refresh();
      return gets();
    };
    expect([await read(), await read()]).toEqual([1, 1]);
    // Built since, and then with no mesh at hand until one was made, then changed, then looked at by another CAD version.
    expect(await read({ row: { state: "current" }, doc: { state: "current" } })).toBe(2);
    expect(await read({ doc: { meshes: [{ body: "f4", key: "k", bytes: 1 }] } })).toBe(3);
    expect(await read()).toBe(3);
    expect(await read({ row: { revision: "r2" }, doc: { revision: "r2" } })).toBe(4);
    const upgrade = { built_with: "a", now: "b", result: "waiting" } as const;
    expect(await read({ row: { upgrade }, doc: { upgrade } })).toBe(5);
    expect(await read()).toBe(5);
    expect(await read({ row: { upgrade: { ...upgrade, result: "agrees" } } })).toBe(6);
  });

  it("shows the later of two answers, whichever arrives last", async () => {
    const waiting: ((v: unknown) => void)[] = [];
    const { client } = fakeSession({ "part.list": () => new Promise((r) => waiting.push(r)), "part.get": ({ part }) => plate({ part: part as string }) });
    const store = await partsStore(client);
    const first = slice(store).refresh();
    const second = slice(store).refresh();
    waiting[1]!({ parts: [entry("new_one")] });
    await second;
    waiting[0]!({ parts: [entry("old_one")] });
    await first;
    expect(slice(store).list!.map((p) => p.id)).toEqual(["new_one"]);
  });

  it("says why the list or a document could not be read", async () => {
    let list: () => unknown = () => ({ parts: [entry("plate", { state: "unreadable" })] });
    const { client } = fakeSession({
      "part.list": () => list(),
      "part.get": () => {
        throw new Error("line 4: expected a name");
      },
    });
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(slice(store)).toMatchObject({ open: "plate", doc: null, docError: "line 4: expected a name", listError: null });
    list = () => {
      throw new Error("the session went away");
    };
    await slice(store).refresh();
    expect(slice(store).listError).toBe("the session went away");
    // What was read before stays on screen.
    expect(slice(store).list).toHaveLength(1);
  });

  it("forgets the parts when the project closes, and ignores an answer that was on its way", async () => {
    let answer: (v: unknown) => void = () => undefined;
    const { client } = fakeSession({ "part.list": () => new Promise((r) => (answer = r)), "part.get": () => plate() });
    const store = await partsStore(client);
    const read = slice(store).refresh();
    store.getState().project.disconnect();
    answer({ parts: [entry("plate")] });
    await read;
    expect(slice(store)).toMatchObject({ list: null, open: null, doc: null, feature: null, problem: null });
    await slice(store).refresh();
    expect(slice(store).list).toBeNull();
  });
});

describe("editing", () => {
  it("makes a blank part with one edit, under a free id, and opens it", async () => {
    const { client, world, edits } = project([entry("tail_block", { name: "Tail block" })]);
    world.edit = (p) => {
      world.parts = [...world.parts, entry(p["part"] as string, { name: "Tail block" })];
      return took();
    };
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(await slice(store).create(" Tail block ")).toBe(true);
    expect(edits()).toEqual([{ projectId: "p", part: "tail_block_2", ops: [{ op: "create_part", name: "Tail block" }], label: "New part Tail block" }]);
    expect(slice(store)).toMatchObject({ open: "tail_block_2", busy: false, problem: null });
  });

  it("opens the new part though news of it had the list read again meanwhile", async () => {
    const waiting: (() => void)[] = [];
    const world = { parts: [entry("plate")] };
    const { client } = fakeSession({
      "part.list": () => new Promise((r) => waiting.push(() => r({ parts: world.parts }))),
      "part.get": ({ part }) => plate({ part: part as string }),
      "part.edit": () => ((world.parts = [entry("plate"), entry("clip")]), took()),
    });
    const store = await partsStore(client);
    void slice(store).refresh();
    waiting[0]!();
    await settled();
    void slice(store).create("Clip");
    await settled();
    void slice(store).refresh();
    for (const answer of waiting.slice(1).toReversed()) answer();
    await settled();
    expect(slice(store)).toMatchObject({ open: "clip", doc: { part: "clip" } });
  });

  it("renames, and sends nothing when the name is the same", async () => {
    const { client, edits } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(await slice(store).rename("plate", " Plate ")).toBe(true);
    expect(edits()).toEqual([]);
    expect(await slice(store).rename("plate", "Lid")).toBe(true);
    expect(edits()).toEqual([{ projectId: "p", part: "plate", ops: [{ op: "describe_part", name: "Lid" }], label: "Rename Plate to Lid" }]);
  });

  it("deletes, and opens the part beside the one that went", async () => {
    const { client, world, edits } = project([entry("a"), entry("b"), entry("c")]);
    world.edit = (p) => {
      world.parts = world.parts.filter((x) => x.id !== p["part"]);
      return took();
    };
    const store = await partsStore(client);
    await slice(store).refresh();
    slice(store).show("b");
    await settled();
    await slice(store).remove("b");
    expect(edits()[0]).toMatchObject({ part: "b", ops: [{ op: "delete_part" }] });
    expect(slice(store).open).toBe("c");
    await slice(store).remove("c");
    expect(slice(store).open).toBe("a");
    await slice(store).remove("a");
    expect(slice(store)).toMatchObject({ list: [], open: null });
  });

  it("keeps a refusal until it is dismissed or another edit is tried", async () => {
    const { client, world } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    world.edit = () => refused(["`plate` is placed in the rocket"], "take it out first");
    expect(await slice(store).remove("plate")).toBe(false);
    expect(slice(store)).toMatchObject({ busy: false, open: "plate", problem: { title: "The part was not deleted", messages: ["`plate` is placed in the rocket"], hint: "take it out first" } });
    slice(store).dismissProblem();
    expect(slice(store).problem).toBeNull();
    world.edit = () => {
      throw new Error("the session went away");
    };
    expect(await slice(store).create("X")).toBe(false);
    expect(slice(store).problem).toEqual({ title: "The part was not made", messages: ["the session went away"], hint: null });
    world.edit = () => took();
    expect(await slice(store).rename("plate", "Lid")).toBe(true);
    expect(slice(store).problem).toBeNull();
  });

  it("does not take an edit for written that another program's save came before, and reads the part again", async () => {
    const { client, world, sent } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    world.edit = () => ({ applied: false, summary: "parts/plate.part.toml was saved by another program while this was written. Read the part again (part_get) and send the edit once more.", step: "step:4", model_hash: "h2" });
    const lists = () => sent.filter((s) => s.method === "part.list").length;
    const before = lists();
    expect(await slice(store).rename("plate", "Lid")).toBe(false);
    expect(slice(store).problem).toEqual({ title: "The part was not renamed", messages: [expect.stringContaining("Another program saved the part's file")], hint: "Look at the part as it is now, and make the change again." });
    expect(await slice(store).setParam("plate", "width", "54 mm")).toContain("Another program saved");
    expect(lists()).toBe(before + 2);
    // Nor is the feature's change, which goes by another way.
    expect(await slice(store).renameFeature("f4", "Base")).toBe(false);
    expect(slice(store).problem).toMatchObject({ title: "The feature was not renamed", messages: [expect.stringContaining("Another program saved")] });
  });

  it("says of a file with mistakes in it which it is, what they are, and what waits for it", async () => {
    const { client, world } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    world.edit = () => {
      throw new RpcCallError("api_error", "parts/plate.part.toml has errors, so it cannot be changed; nothing is written", { code: "invalid_input", message: "", hint: "mend the file; project_validate lists what is wrong and where", diagnostics: [{ code: "RW-E001", severity: "error", message: "expected a name", line: 4 }] });
    };
    expect(await slice(store).rename("plate", "Lid")).toBe(false);
    expect(slice(store).problem).toEqual({ title: "The part was not renamed", messages: ["`parts/plate.part.toml` has errors, so it cannot be changed.", "Line 4: expected a name."], hint: expect.stringContaining("Mend the file") });
    world.edit = () => {
      throw new RpcCallError("api_error", "`parts/plate.part.toml` was changed on disk and is not read yet, because `sims.toml` has errors; nothing is written", { code: "conflict", message: "", hint: "mend `sims.toml` first (project_validate lists what is wrong and where), then read the project again" });
    };
    expect(await slice(store).rename("plate", "Lid")).toBe(false);
    expect(slice(store).problem).toMatchObject({ messages: ["`parts/plate.part.toml` was changed on disk and is not read yet, because `sims.toml` has errors. Nothing was written."], hint: "Mend `sims.toml` first." });
  });

  it("changes a parameter, and hands back why a value was not taken", async () => {
    const { client, world, edits } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(await slice(store).setParam("plate", "width", "54 mm")).toBeNull();
    expect(edits()).toEqual([{ projectId: "p", part: "plate", ops: [{ op: "set_param", name: "width", value: "54 mm" }], label: "Set width to 54 mm", if_revision: "r1" }]);
    world.edit = () => refused(["`params.nope` is not a parameter"]);
    expect(await slice(store).setParam("plate", "width", "= params.nope")).toBe("`params.nope` is not a parameter");
    // The row says it; no banner does.
    expect(slice(store)).toMatchObject({ problem: null, busy: false });
    world.edit = () => {
      throw new Error("the session went away");
    };
    expect(await slice(store).setParam("plate", "width", "1 mm")).toBe("the session went away");
  });
});

describe("duplicating", () => {
  const IDS = { Outline: "f1", "f1/p2": "p2", "f1/c3": "c3", Slab: "f4", "Rounded edge": "f5" };

  it("tries the copy, then writes the same ops as one step and opens it", async () => {
    const { client, world, edits } = project();
    world.edit = (p) => {
      if (p["dry_run"] === true) return { applied: false, ids: IDS };
      world.parts = [...world.parts, entry("plate_copy", { name: "Plate copy" })];
      return took({ ids: IDS });
    };
    const store = await partsStore(client);
    await slice(store).refresh();
    expect(await slice(store).duplicate("plate")).toBe(true);
    const [tried, written, ...more] = edits();
    expect(more).toEqual([]);
    expect(tried).toMatchObject({ part: "plate_copy", dry_run: true });
    expect(written).toEqual({ projectId: "p", part: "plate_copy", ops: tried!["ops"], label: "Duplicate Plate" });
    expect(slice(store)).toMatchObject({ open: "plate_copy", busy: false, problem: null });
  });

  it("writes nothing when the copy is refused or its ids come out otherwise", async () => {
    const { client, world, edits } = project();
    const store = await partsStore(client);
    await slice(store).refresh();
    world.edit = () => refused(["the part has no edge x"]);
    expect(await slice(store).duplicate("plate")).toBe(false);
    expect(slice(store).problem).toEqual({ title: "Plate was not duplicated", messages: ["A copy could not be made the same: the part has no edge x."], hint: null });
    world.edit = () => ({ applied: false, ids: { ...IDS, "f1/c3": "c7" } });
    expect(await slice(store).duplicate("plate")).toBe(false);
    expect(slice(store).problem!.messages[0]).toContain("same faces and edges");
    expect(edits().every((e) => e["dry_run"] === true)).toBe(true);
    expect(slice(store).busy).toBe(false);
  });
});

describe("picking", () => {
  const face = (name: string, index = 0) => ({ kind: "face" as const, body: "f4", index, name });

  it("toggles one thing at a time, and gives way to the feature chosen in the list", async () => {
    const store = await partsStore(project().client);
    await slice(store).refresh();
    slice(store).selectFeature("f4");
    slice(store).pick(face("top"));
    slice(store).pick(face("end", 1));
    expect(slice(store)).toMatchObject({ feature: null, picks: [{ name: "top" }, { name: "end" }] });
    slice(store).pick(face("top"));
    expect(slice(store).picks.map((p) => p.name)).toEqual(["end"]);
    slice(store).selectFeature("f1");
    expect(slice(store)).toMatchObject({ feature: "f1", picks: [] });
    slice(store).setPicks([]);
    expect(slice(store).feature).toBe("f1");
    slice(store).clearSelection();
    expect(slice(store)).toMatchObject({ feature: null, picks: [] });
  });

  it("keeps the picks over a re-read and drops them with their part", async () => {
    const store = await partsStore(project().client);
    await slice(store).refresh();
    slice(store).pick(face("top"));
    await slice(store).refresh();
    expect(slice(store).picks).toHaveLength(1);
    slice(store).show("sled");
    expect(slice(store).picks).toEqual([]);
  });

  it("asks once for each build which feature made each face, over as many pages as it takes", async () => {
    const pages: Record<string, unknown>[] = [];
    let revision = "r1";
    const { client } = fakeSession({
      "part.list": () => ({ parts: [entry("plate")] }),
      "part.get": () => plate({ revision, meshes: [{ body: "f4", key: "k" }] as never }),
      "part.names": (p) => {
        pages.push(p);
        return p["offset"] === 0 ? { part: "plate", revision, names: [{ name: "top", feature: "f4" }], next_offset: 1000 } : { part: "plate", revision, names: [{ name: "copy", feature: "f5" }, { name: "stray" }], next_offset: null };
      },
    });
    const store = await partsStore(client);
    await slice(store).refresh();
    await settled();
    expect(slice(store).makers).toEqual({ part: "plate", revision: "r1", of: { top: "f4", copy: "f5" } });
    await slice(store).refresh();
    await settled();
    expect(pages).toHaveLength(2);
    revision = "r2";
    await slice(store).refresh();
    await settled();
    expect(pages).toHaveLength(4);
    expect(slice(store).makers?.revision).toBe("r2");
  });

  it("hands back the session's measurements, or why there are none", async () => {
    let answer: () => unknown = () => ({ part: "plate", bodies: [] });
    const { client, sent } = fakeSession({ "part.measure": () => answer() });
    const store = await partsStore(client);
    expect(await slice(store).measure("plate", { faces: ["top"] } as never)).toEqual({ part: "plate", bodies: [] });
    expect(sent.at(-1)).toEqual({ method: "part.measure", params: { projectId: "p", part: "plate", faces: ["top"] } });
    answer = () => {
      throw new Error("no such face");
    };
    expect(await slice(store).measure("plate", {})).toEqual({ error: "no such face" });
  });
});
