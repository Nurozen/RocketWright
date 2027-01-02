// @vitest-environment jsdom
/** A direct write from Components (Apply preset): Undo has to wait for the push that shows it. */
import type { ProjectSnapshot } from "@rw/contracts";
import { MockRpc } from "@rw/contracts/mock";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterAll, afterEach, expect, it, vi } from "vitest";
import { createStore } from "zustand/vanilla";
import { componentRef } from "../../state/index.ts";
import type { RpcLike } from "../../state/rpc.ts";
import { createAppStore, type AppStore } from "../../state/store.ts";
import type { AppState, DeepReadonly } from "../../state/types.ts";
import type { GlbDeps } from "../../viewport/glb-source.ts";
import { componentsSlots, createComponentsUi } from "./ComponentsPage.tsx";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
// jsdom has none, and the profile view measures itself.
globalThis.ResizeObserver ??= class {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
};

const mock = new MockRpc({ testHooks: false });
afterAll(() => mock.dispose());

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

function appStore(snap: ProjectSnapshot, id: string): AppStore {
  const base = createAppStore({ loadWasm: () => Promise.reject(new Error("no wasm in tests")) }).getState();
  const state: AppState = { ...base, project: { ...base.project, projectId: "research-vehicle", snapshot: snap as DeepReadonly<ProjectSnapshot> }, selection: { ...base.selection, refs: [componentRef(id)] } };
  return createStore<AppState>()(() => state);
}

it("Apply preset records the answered hash", async () => {
  const snap = structuredClone(mock.snapshot());
  const tube = snap.evaluated!.components.find((c) => c.shape.type === "body_tube")!;
  const patches: unknown[] = [];
  const client = {
    call: (method: string, params: unknown) => {
      if (method === "library.search") return Promise.resolve({ items: [{ id: "p1", name: "Preset", source: "builtin", kind: "preset", data: { type: "body_tube", length: "123 mm" } }] });
      if (method === "model.patch") {
        patches.push(params);
        return Promise.resolve({ model_hash: "h-after" });
      }
      return Promise.resolve({});
    },
    on: () => () => undefined,
    onClose: () => () => undefined,
  } as unknown as RpcLike;
  const store = appStore(snap, tube.id);
  const el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  const { content } = componentsSlots(store, client, {} as GlbDeps, createComponentsUi());
  await act(async () => root!.render(<>{content}</>));
  await act(async () => el.querySelector<HTMLButtonElement>('[data-testid="editor.parts-library"]')!.click());
  await act(async () => el.querySelector<HTMLButtonElement>('[data-testid="editor.library-item"]')!.click());
  expect(patches).toHaveLength(1);
  await expect(store.getState().draft.settled()).resolves.toBe("h-after");
});

vi.mock("@rw/rw-wasm", () => ({ loadRwWasm: () => Promise.resolve({ applyAndEval: () => Promise.reject(new Error("no wasm in tests")) }) }));

it("compares the steps of a project anew when another of the same name had as many", async () => {
  const snap = structuredClone(mock.snapshot());
  const id = snap.evaluated!.components.find((c) => c.shape.type === "body_tube")!.id;
  const asked: unknown[] = [];
  const client = {
    call: (method: string, params: unknown) => {
      if (method !== "history.compare") return Promise.resolve({});
      asked.push(params);
      return Promise.resolve({ model: { added: [], removed: [], changed: [] } });
    },
    on: () => () => undefined,
    onClose: () => () => undefined,
  } as unknown as RpcLike;
  const show = async (commit: string) => {
    const store = appStore({ ...snap, history: { ...snap.history, steps: [{ ...snap.history.steps[0]!, seq: 1, id: "first" }, { ...snap.history.steps[0]!, seq: 2, id: commit }] } }, id);
    store.setState((s) => ({ ...s, draft: { ...s.draft, engine: { ...s.draft.engine, state: "ready" } } }) as AppState);
    const el = document.createElement("div");
    document.body.append(el);
    root = createRoot(el);
    const ui = createComponentsUi();
    const { content } = componentsSlots(store, client, {} as GlbDeps, ui);
    await act(async () => root!.render(<>{content}</>));
    await act(async () => vi.waitFor(() => expect(ui.getState().proposal).toMatchObject({ key: expect.stringContaining(commit), state: "ready" })));
    await act(async () => root!.unmount());
    root = null;
  };
  await show("one");
  expect(asked).toEqual([{ projectId: "research-vehicle", a: "step:1", b: "step:2" }]);
  await show("one");
  expect(asked).toHaveLength(1);
  await show("two");
  expect(asked).toHaveLength(2);
});
