// @vitest-environment jsdom
/**
 * R7.4's Fabricate shell (plan step 7.4, deviation 19): the Export parts panel
 * over the agent pane, the page it goes back to, the approval badge, the
 * thread rule, the tree selection staying on Fabricate, and Undo, Redo and
 * Delete off while the chat is covered.
 */
import type { EmbedThread, ProjectSnapshot, RwRef } from "@rw/contracts";
import { MockRpc } from "@rw/contracts/mock";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { PaneBridge } from "../embed/bridge.ts";
import { awaitingApproval, ensurePageThread, newPageThread, railThreads, threadPageOf, uncoverChat } from "../embed/rail.ts";
import { appDataOf, setPane } from "../embed/threads.ts";
import { partMenuItems, treeMenuItems } from "../pages/assembly/PartActions.tsx";
import { deleteKeyTarget, TREE_PAGES } from "../pages/assembly/partOps.ts";
import { openRef } from "../state/navigation.ts";
import type { RpcLike } from "../state/rpc.ts";
import { chatCovered } from "../state/slices/fabricate.ts";
import { createAppStore, type AppStore } from "../state/store.ts";
import { useCloseCover } from "./AgentCover.tsx";
import { ConnectedShell, type PageSlots } from "./ConnectedShell.tsx";
import { DESIGN_TABS, PAGE_TABS } from "./model.ts";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const ROOT = "/mock/p";
function lt(threadId: string, page: string | null, updatedAt: string, state: EmbedThread["state"] = "idle"): EmbedThread {
  return { threadId, projectId: "lp", workspaceRoot: ROOT, title: `Thread ${threadId}`, createdAt: updatedAt, updatedAt, historyRevision: 1, state, appData: page === null ? null : appDataOf({ page: page as never }), subtitle: null };
}
const THREADS = [lt("t-comp", "components", "2026-12-15T10:00:00Z"), lt("t-asm", "assembly", "2026-12-15T09:00:00Z"), lt("t-res", "results", "2026-12-15T08:00:00Z")];

function fakeBridge() {
  const opened: string[] = [];
  const bridge: PaneBridge = { insertMention: () => undefined, setDraft: () => undefined, openThread: (id) => void opened.push(id), openProviders: () => undefined, on: () => () => undefined };
  return { bridge, opened };
}

/** A connected store over a fake client: two history steps, the mock rocket, the threads above. */
async function connected() {
  const snapshot = new MockRpc().snapshot();
  const history = { ...snapshot.history, steps: [{ seq: 1, title: "One", tool: "model_patch" }, { seq: 2, title: "Two", tool: "model_patch" }] };
  const snap = { ...snapshot, history } as unknown as ProjectSnapshot;
  const calls: { method: string; params: Record<string, unknown> }[] = [];
  const client = {
    hello: { coreVersion: "0.0.0-mock" },
    on: () => () => undefined,
    onClose: () => () => undefined,
    call: async (method: string, params: Record<string, unknown>) => {
      calls.push({ method, params });
      if (method === "project.subscribe") return { subscriptionId: "s", snapshot: snap };
      if (method === "embed.createThread") return { threadId: "t-new" };
      if (method === "project.list") return { projects: [] };
      return {};
    },
  } as unknown as RpcLike;
  const store = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-mock" }) as never, now: () => 1000 });
  await store.getState().project.connect(client, "p");
  store.getState().chat.setEmbedded(true);
  store.setState((x) => ({ ...x, chat: { ...x.chat, lecturn: { ...x.chat.lecturn, threads: THREADS.map((t) => ({ ...t })) } } }));
  return { store, client, calls };
}

function Cancel() {
  const close = useCloseCover();
  return (
    <button type="button" data-testid="fabricate.cancel" onClick={close}>
      Cancel
    </button>
  );
}

const slots = (p: string): PageSlots | null =>
  p === "fabricate"
    ? {
        agentCover: {
          title: "Export parts",
          testId: "fabricate.panel",
          body: <p>panel</p>,
          footer: <Cancel />,
        },
      }
    : null;

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

async function mount(page: "assembly" | "components" | "results" = "assembly", active = "t-asm") {
  const c = await connected();
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    root = createRoot(host);
    root.render(<ConnectedShell store={c.store} client={c.client} pageSlots={slots} renderPage={(p) => <div data-testid={`page.${p}`} />} />);
  });
  // The embed's own bridge is replaced by one that records what the shell asks the chat to show.
  const pane = fakeBridge();
  setPane(c.store, pane.bridge);
  await act(async () => {
    c.store.getState().chat.setLecturnThread(active);
    await c.store.getState().ui.goToPage(page);
  });
  return { ...c, pane };
}

const q = (sel: string) => document.querySelector<HTMLElement>(sel);
const click = (el: HTMLElement | null) => act(async () => void el!.click());
const headerTab = (label: string) => [...document.querySelectorAll<HTMLElement>('[data-testid="header.tab"]')].find((t) => t.textContent === label) ?? null;
const localTab = (label: string) => [...document.querySelectorAll<HTMLElement>('[data-testid="workspace.local-tab"]')].find((t) => t.textContent === label) ?? null;

describe("the Fabricate tab", () => {
  it("is a fourth Design tab, a page of its own under Design", () => {
    expect(DESIGN_TABS.map((t) => t.label)).toEqual(["Assembly", "Components", "Configurations", "Fabricate"]);
    expect(PAGE_TABS.fabricate).toEqual({ tab: "design", local: "fabricate" });
  });

  it("puts the Export parts panel over the agent pane, which stays mounted under it", async () => {
    const { store } = await mount("assembly");
    expect(q('[data-testid="fabricate.panel"]')).toBeNull();
    await click(localTab("Fabricate"));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("fabricate"));
    const pane = q('[data-testid="agent-pane"]')!;
    const panel = q('[data-testid="fabricate.panel"]')!;
    expect(pane.contains(panel)).toBe(true);
    expect(pane.dataset.covered).toBe("true");
    // Reported as a host overlay, so main hides the native chat view and shows its snapshot.
    expect(panel.hasAttribute("data-rw-overlay")).toBe(true);
    expect(q('[data-testid="agent.embed"]')).not.toBeNull();
    expect(panel.querySelector("h2")?.textContent).toBe("Export parts");
  });
});

describe("leaving Fabricate (close, Cancel)", () => {
  it("close returns to the previous tab and the chat as it was", async () => {
    const { store, pane } = await mount("components", "t-comp");
    await click(localTab("Fabricate"));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("fabricate"));
    expect(store.getState().fabricate.previous).toBe("components");
    // Entering does not switch the covered chat to an Assembly thread.
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-comp");
    await click(q('[aria-label="Close Export parts"]'));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("components"));
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-comp");
    expect(pane.opened).toEqual([]);
    expect(q('[data-testid="fabricate.panel"]')).toBeNull();
    expect(q('[data-testid="agent-pane"]')!.dataset.covered).toBe("false");
  });

  it("Cancel does the same", async () => {
    const { store } = await mount("results", "t-res");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    await click(q('[data-testid="fabricate.cancel"]'));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("results"));
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-res");
  });

  it("with no page to go back to, goes to Assembly", async () => {
    const { store } = await mount("assembly");
    store.setState((x) => ({ ...x, fabricate: { ...x.fabricate, previous: null }, ui: { ...x.ui, page: "fabricate" } }));
    await act(async () => uncoverChat(store));
    expect(store.getState().ui.page).toBe("assembly");
  });

  it("the Design tab does not reopen Fabricate", async () => {
    const { store } = await mount("components", "t-comp");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    await click(headerTab("Results"));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("results"));
    await click(headerTab("Design"));
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("components"));
  });
});

describe("the approval badge", () => {
  const waiting = (store: AppStore, id: string, page: string | null) =>
    act(async () => store.setState((x) => ({ ...x, chat: { ...x.chat, lecturn: { ...x.chat.lecturn, threads: [...THREADS, lt(id, page, "2026-12-15T11:00:00Z", "awaiting-approval")] } } })));
  const badge = () => q('[data-testid="agent.cover-approval"]');

  it("appears in the panel header while a thread waits on an approval, from the embed's thread state", async () => {
    const { store } = await mount("assembly");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(badge()).toBeNull();
    await waiting(store, "t-wait", "assembly");
    expect(badge()?.textContent).toContain("Approval needed");
    expect(q('[data-testid="fabricate.panel"]')!.contains(badge())).toBe(true);
    // Answered: the badge goes.
    await act(async () => store.setState((x) => ({ ...x, chat: { ...x.chat, lecturn: { ...x.chat.lecturn, threads: THREADS } } })));
    expect(badge()).toBeNull();
  });

  it("opens the chat on that thread, back on the page Fabricate came from", async () => {
    const { store, pane } = await mount("assembly");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    await waiting(store, "t-wait", "assembly");
    await click(badge());
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("assembly"));
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-wait");
    expect(pane.opened).toEqual(["t-wait"]);
    expect(q('[data-testid="fabricate.panel"]')).toBeNull();
  });

  it("a waiting thread bound elsewhere opens on its own page, so the page change keeps it", async () => {
    const { store } = await mount("components", "t-comp");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    await waiting(store, "t-wait", "results");
    await click(badge());
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("results"));
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-wait");
  });

  it("prefers the open thread when it is the one waiting", async () => {
    const { store } = await mount("assembly");
    const two = [lt("t-a", "assembly", "2026-12-15T11:00:00Z", "awaiting-approval"), lt("t-b", "assembly", "2026-12-15T12:00:00Z", "awaiting-approval")];
    store.setState((x) => ({ ...x, chat: { ...x.chat, lecturn: { ...x.chat.lecturn, threads: two, activeThreadId: "t-a" } } }));
    expect(awaitingApproval(store.getState())?.threadId).toBe("t-a");
    store.getState().chat.setLecturnThread("t-x");
    expect(awaitingApproval(store.getState())?.threadId).toBe("t-b");
  });
});

describe("the thread rule (deviation 19)", () => {
  it("Fabricate lists and binds Assembly's threads", async () => {
    const { store, calls } = await mount("assembly");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(threadPageOf("fabricate")).toBe("assembly");
    expect(railThreads(store.getState()).map((t) => t.threadId)).toEqual(railThreads(store.getState(), "assembly").map((t) => t.threadId));
    await act(async () => newPageThread(store));
    expect(calls.find((c) => c.method === "embed.createThread")?.params.appData).toBe(appDataOf({ page: "assembly" }));
  });

  it("does not switch the covered chat to another thread", async () => {
    const { store, pane } = await mount("results", "t-res");
    store.setState((x) => ({ ...x, ui: { ...x.ui, page: "fabricate" } }));
    await ensurePageThread(store);
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-res");
    expect(pane.opened).toEqual([]);
  });

  it("a thread picked in the rail while covered shows the chat", async () => {
    const { store } = await mount("components", "t-comp");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    // Fabricate lists Assembly's threads; the Components thread the chat shows is not among them.
    const rows = [...document.querySelectorAll<HTMLElement>('[data-testid="rail.thread"]')];
    expect(rows.map((r) => r.querySelector(".rw-thread__title")?.textContent)).toEqual(["Thread t-asm"]);
    const row = rows[0] ?? null;
    await click(row ?? null);
    await vi.waitFor(() => expect(store.getState().ui.page).toBe("assembly"));
    expect(store.getState().chat.lecturn.activeThreadId).toBe("t-asm");
  });
});

describe("the tree selection on Fabricate", () => {
  it("stays on Fabricate, as it stays on Components", async () => {
    const { store } = await mount("assembly");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(TREE_PAGES.has("fabricate")).toBe(true);
    await act(async () => openRef(store, "rw:c/fins" as RwRef, "tree"));
    expect(store.getState().ui.page).toBe("fabricate");
    expect(store.getState().selection.refs).toEqual(["rw:c/fins"]);
    // From a page without the tree a part still opens Assembly.
    await act(async () => store.getState().ui.goToPage("results"));
    await act(async () => openRef(store, "rw:c/nose" as RwRef));
    expect(store.getState().ui.page).toBe("assembly");
  });

  it("preselects the panel's components from the tree selection when Fabricate opens", async () => {
    const { store } = await mount("assembly");
    store.getState().selection.select(["rw:c/airframe", "rw:c/fins"], "tree");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(store.getState().fabricate.components).toEqual(["airframe", "fins"]);
    // Nothing selected: the last choice stays.
    await act(async () => store.getState().ui.goToPage("assembly"));
    store.getState().selection.select([], "tree");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(store.getState().fabricate.components).toEqual(["airframe", "fins"]);
  });
});

describe("Undo, Redo and Delete while the panel covers the chat", () => {
  const key = (init: KeyboardEventInit) => act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init })));
  const restores = (calls: { method: string }[]) => calls.filter((c) => c.method === "history.restore");

  it("the header's undo and redo are disabled, and Cmd-Z does nothing", async () => {
    const { store, calls } = await mount("assembly");
    const undo = () => q('[data-testid="header.undo-redo"] button')! as HTMLButtonElement;
    expect(undo().disabled).toBe(false);
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(undo().disabled).toBe(true);
    await key({ key: "z", metaKey: true });
    await key({ key: "z", metaKey: true, shiftKey: true });
    await new Promise((r) => setTimeout(r, 5));
    expect(restores(calls)).toEqual([]);
    // Back on Assembly they work again.
    await act(async () => store.getState().ui.goToPage("assembly"));
    expect(undo().disabled).toBe(false);
    await key({ key: "z", metaKey: true });
    await vi.waitFor(() => expect(restores(calls)).toHaveLength(1));
  });

  it("the Delete key and the tree menu's Delete do nothing", async () => {
    const { store } = await mount("assembly");
    store.getState().selection.select(["rw:c/fins"], "tree");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(chatCovered(store.getState())).toBe(true);
    await key({ key: "Delete" });
    expect(store.getState().ui.partDialog).toBeNull();
    const components = store.getState().project.snapshot!.evaluated!.components;
    const del = (items: ReturnType<typeof partMenuItems>) => items.find((e) => e.id === "delete") as { disabled?: boolean };
    expect(del(treeMenuItems(store, components, "fins")).disabled).toBe(true);
    expect(del(partMenuItems(store, components, "fins")).disabled).toBe(true);
    // On Assembly the same key opens the delete confirmation.
    await act(async () => store.getState().ui.goToPage("assembly"));
    expect(deleteKeyTarget(store.getState())).toBe("fins");
    expect(del(treeMenuItems(store, components, "fins")).disabled).toBe(false);
    await key({ key: "Delete" });
    expect(store.getState().ui.partDialog).toEqual({ kind: "delete", id: "fins" });
  });
});
