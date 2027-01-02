// @vitest-environment jsdom
/** The project's copies beside the design history (R12.1): listed, and restored in one action. */
import { MockRpc } from "@rw/contracts/mock";
import { act } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RpcCallError, type RpcLike } from "../state/rpc.ts";
import { createAppStore } from "../state/store.ts";
import { byTestId as q, allByTestId as qa, renderInto, unmountAll } from "../testing/render.tsx";
import { ConnectedShell } from "./ConnectedShell.tsx";

afterEach(unmountAll);

const COPIES = [
  { id: "c2", ts: "2026-12-30T11:00:00Z", thread: "t1", step: 2 },
  { id: "c1", ts: "2026-12-30T10:00:00Z", thread: "t1", step: null },
];

async function setup(list: () => Promise<unknown>, files: readonly { path: string; status: string }[] = [], warnings: readonly string[] = []) {
  const store = createAppStore();
  const snapshot = new MockRpc().snapshot();
  const step = (seq: number, title: string) => ({ seq, id: `s${seq}`, title, tool: "model_patch", origin: "ui", ts: "2026-12-30T09:00:00Z", files: [] });
  const show = (...titles: string[]) =>
    store.setState((x) => ({ ...x, project: { ...x.project, projectId: "p", connection: "open", snapshot: { ...snapshot, history: { ...snapshot.history, steps: titles.map((t, i) => step(i + 1, t)) } } as never } }));
  show("Body tube", "Fins");
  const sidecar = (state: string) => store.setState((x) => ({ ...x, project: { ...x.project, snapshot: { ...x.project.snapshot, sidecar: { state, version: "0" } } as never } }));
  const sent: { method: string; params: unknown }[] = [];
  const client = {
    call: (method: string, params: unknown) => {
      sent.push({ method, params });
      return method === "snapshot.list" ? list() : Promise.resolve({ files, parts: [{ id: "ring", name: "Ring" }], ...(method.endsWith(".restore") && (params as { dry_run?: boolean }).dry_run !== true ? { model_hash: "h9", warnings } : {}) });
    },
    on: () => () => undefined,
  } as unknown as RpcLike;
  const onError = vi.fn<(message: string) => void>();
  const onFileNotes = vi.fn<(notes: readonly string[]) => void>();
  await renderInto(<ConnectedShell store={store} client={client} onError={onError} onFileNotes={onFileNotes} />);
  return { show, sidecar, onError, onFileNotes, of: (method: string) => sent.filter((s) => s.method === method).map((s) => s.params) };
}
const click = (el: Element | null) => act(async () => (el as HTMLElement).click());

describe("snapshots", () => {
  it("are listed with the design history, newest first, and one press restores the project", async () => {
    const { of } = await setup(() => Promise.resolve({ snapshots: COPIES }));
    await click(q("history.snapshots"));
    expect(qa("history.snapshot").map((s) => s.querySelector(".rw-snapshots__name")!.textContent)).toEqual(["After step 02 · Fins", "Before the first step"]);
    const [restore] = qa("history.snapshot.restore");
    expect(restore!.getAttribute("aria-label")).toBe("Restore the project as it was after step 02 · Fins");
    await click(restore!);
    await vi.waitFor(() => expect(of("snapshot.restore")).toEqual([{ projectId: "p", id: "c2", dry_run: true }, { projectId: "p", id: "c2" }]));
    expect(q("history.snapshots-list")).toBeNull();
    expect(of("history.restore")).toEqual([]);
  });

  it("ask before a restore deletes the parts made since, and name them", async () => {
    const { of } = await setup(() => Promise.resolve({ snapshots: COPIES }), [
      { path: "parts/ring.part.toml", status: "D" },
      { path: "parts/plate.part.toml", status: "M" },
      { path: "sims.toml", status: "D" },
    ]);
    const restored = () => of("snapshot.restore").filter((p) => (p as { dry_run?: boolean }).dry_run !== true);
    const ask = async () => {
      await click(q("history.snapshots"));
      await click(qa("history.snapshot.restore")[0]!);
      await vi.waitFor(() => expect(q("snapshot-restore")).not.toBeNull());
    };
    await ask();
    expect(q("snapshot-restore")!.textContent).toContain("Delete Ring?");
    await click([...q("snapshot-restore")!.querySelectorAll("button")].find((b) => b.textContent === "Cancel")!);
    expect(q("snapshot-restore")).toBeNull();
    expect(restored()).toEqual([]);
    await ask();
    await click(q("snapshot-restore.confirm"));
    await vi.waitFor(() => expect(restored()).toEqual([{ projectId: "p", id: "c2" }]));
  });

  it("ask before a restore replaces library files, which Undo does not bring back, and pass on what it says of files", async () => {
    const { of, onFileNotes } = await setup(
      () => Promise.resolve({ snapshots: COPIES }),
      [
        { path: "lib/materials/print.rw.toml", status: "M" },
        { path: "lib/motors/new.eng", status: "A" },
      ],
      ["lib/materials/print.rw.toml is replaced, and undo does not bring library files back; what was in it is kept in `.rw/conflicts/t/lib/materials/print.rw.toml`"],
    );
    await click(q("history.snapshots"));
    await click(qa("history.snapshot.restore")[0]!);
    await vi.waitFor(() => expect(q("snapshot-restore")).not.toBeNull());
    expect(q("snapshot-restore")!.textContent).toContain("Replace a library file?");
    expect(q("snapshot-restore.library")!.textContent).toMatch(/^lib\/materials\/print\.rw\.toml is replaced .* Undo does not bring library files back/);
    expect(q("snapshot-restore.confirm")!.textContent).toBe("Restore");
    await click(q("snapshot-restore.confirm"));
    await vi.waitFor(() => expect(onFileNotes).toHaveBeenCalledWith(["`lib/materials/print.rw.toml` is replaced, and undo does not bring library files back; what was in it is kept in `.rw/conflicts/t/lib/materials/print.rw.toml`."]));
    expect(of("snapshot.restore")).toHaveLength(2);
  });

  it("say which file was left as it is, where the copy has it with mistakes in it", async () => {
    const left = "`parts/led.part.toml` had errors when the copy was made and is left as it is";
    const { onFileNotes } = await setup(() => Promise.resolve({ snapshots: COPIES }), [{ path: "rocket.rw.toml", status: "M" }], [left]);
    await click(q("history.snapshots"));
    await click(qa("history.snapshot.restore")[0]!);
    await vi.waitFor(() => expect(onFileNotes).toHaveBeenCalledWith([`${left}.`]));
    expect(q("snapshot-restore")).toBeNull();
  });

  it("are asked for again with each step, and closed by Escape", async () => {
    let list = COPIES.slice(1);
    const { show, of } = await setup(() => Promise.resolve({ snapshots: list }));
    const asked = of("snapshot.list").length;
    list = COPIES;
    await act(async () => show("Body tube", "Fins", "Nose"));
    expect(of("snapshot.list")).toHaveLength(asked + 1);
    await click(q("history.snapshots"));
    expect(qa("history.snapshot")).toHaveLength(2);
    await act(async () => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })));
    expect(q("history.snapshots-list")).toBeNull();
  });

  it("are asked for again after a failure, when the list is opened and once the engine is back", async () => {
    let list: () => Promise<unknown> = () => Promise.reject(new RpcCallError("internal", "the sidecar went away"));
    const { sidecar, of, onError } = await setup(() => list());
    expect(q("history.snapshots")).toBeNull();
    await act(async () => sidecar("restarting"));
    list = () => Promise.resolve({ snapshots: COPIES.slice(1) });
    await act(async () => sidecar("ready"));
    await click(q("history.snapshots"));
    expect(qa("history.snapshot")).toHaveLength(1);
    await click(q("history.snapshots"));
    // The list stays through a failure, and the next look at it has the copy made since.
    list = () => Promise.reject(new RpcCallError("sidecar_unavailable", "sidecar not ready after 15000 ms"));
    await click(q("history.snapshots"));
    expect(qa("history.snapshot")).toHaveLength(1);
    await click(q("history.snapshots"));
    list = () => Promise.resolve({ snapshots: COPIES });
    const asked = of("snapshot.list").length;
    await click(q("history.snapshots"));
    expect(of("snapshot.list")).toHaveLength(asked + 1);
    expect(qa("history.snapshot")).toHaveLength(2);
    expect(onError).not.toHaveBeenCalled();
  });

  it("have no button where the session keeps none, and it is asked once", async () => {
    const { show, of, onError } = await setup(() => Promise.reject(new RpcCallError("internal", "MCP error -32602: unknown tool `snapshot_list`")));
    expect(q("history.snapshots")).toBeNull();
    const asked = of("snapshot.list").length;
    await act(async () => show("Body tube", "Fins", "Nose"));
    expect(of("snapshot.list")).toHaveLength(asked);
    expect(onError).not.toHaveBeenCalled();
  });
});
