// @vitest-environment jsdom
/**
 * A person and an agent on one part, as the interaction checklist asks: K28
 * whole, and the dialog's half of K29 (the sketch is the other). Beside the
 * page are the design history and the agent's cards, as the shell shows them.
 */
import type { PartWriting, schema } from "@rw/contracts";
import { MockRpc } from "@rw/contracts/mock";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { shellModelFrom } from "../../shell/connect.ts";
import { HistoryStrip } from "../../shell/HistoryStrip.tsx";
import { type AppStore, useAppState } from "../../state/store.ts";
import { byTestId as q, allByTestId as qa, unmountAll } from "../../testing/render.tsx";
import { AgentSteps } from "./AgentSteps.tsx";
import type { Step } from "./coedit.ts";
import { fakePart } from "./fakePart.ts";
import { entry, helpOf, plate } from "./fixtures.ts";
import { browserDoubles, click, key, openPage, settle, type } from "./pageHarness.tsx";
import { resetCanvas, scene } from "./previewDouble.ts";

vi.mock("../fabricate/previewView.ts", () => import("./previewDouble.ts"));
vi.mock("../../viewport/kernel-source.ts", async (original) => ({ ...(await original<object>()), loadPartMesh: (await import("./slabMeshes.ts")).meshOf }));

beforeEach(() => {
  resetCanvas();
  browserDoubles();
});
afterEach(async () => {
  await unmountAll();
  vi.restoreAllMocks();
});

type Op = Record<string, unknown>;
const NUMBERS: schema.PartNumbers = { bodies: 1, volume_mm3: 6400, area_mm2: 3840, center_mm: [20, 20, 2], min_mm: [0, 0, 0], max_mm: [40, 40, 4] };

function Strip({ store }: { store: AppStore }) {
  const s = useAppState(store, (x) => x);
  // The project's history is there only once it was pushed.
  if (s.project.snapshot?.history == null) return null;
  const { history, currentStepId, headStepId } = shellModelFrom(s, 0);
  return <HistoryStrip steps={history} currentStepId={currentStepId} headStepId={headStepId} />;
}

/** The page on a project whose history grows with each change: the page's own, and those `write` makes as somebody else. */
async function open() {
  const part = fakePart();
  const base = new MockRpc().snapshot();
  const steps: Step[] = [];
  const add = (origin: Step["origin"], title: string, over: Partial<Step> = {}): number => {
    const seq = steps.length + 1;
    steps.push({ seq, id: `s${seq}`, ts: "2026-12-30T10:00:00Z", origin, title, files: [{ path: "parts/plate.part.toml", status: seq === 1 ? "A" : "M" }], model_hash: `h${seq}`, metrics: {} as never, ...over });
    return seq;
  };
  add("ui", "Draw the plate");
  const doc = () => ({ ...part.doc(), numbers: { ...NUMBERS, max_mm: [40, 40, Number.parseFloat(String(part.features.find((f) => f.id === "f4")?.fields?.["distance"] ?? 0))] as [number, number, number] } });
  const page = await openPage(
    {
      parts: [entry("plate"), entry("ring")],
      doc: (id) => (id === "plate" ? doc() : plate({ part: id, name: "Ring", revision: "q1" })),
      help: helpOf,
      edit: (p) => {
        const out = part.edit(p) as schema.PartEditOut;
        return out.applied ? { ...out, step: `step:${add("ui", String(p["label"]))}` } : out;
      },
    },
    (store, ui) => (
      <>
        <AgentSteps store={store} ui={ui} />
        <Strip store={store} />
      </>
    ),
  );
  /** What the window hears of the project. */
  const push = async (over: { writing?: PartWriting[] } = {}) => {
    await act(async () => page.store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...base, ...s.project.snapshot, history: { steps: [...steps], revisions: [] }, ...over } as never } })));
    await settle(200);
  };
  const write = async (origin: Step["origin"], title: string, ops: Op[], over: Partial<Step> = {}) => {
    part.edit({ ops, label: title, allow_errors: true });
    add(origin, title, over);
    await push();
  };
  await push();
  return { ...page, part, steps, push, write, parts: () => page.store.getState().parts };
}

const row = (id: string) => qa("parts.feature").find((f) => f.dataset["feature"] === id)!;
const marked = () => qa("parts.feature").filter((f) => f.dataset["agent"] !== undefined).map((f) => `${f.dataset["feature"]} ${f.dataset["agent"]}`);
const size = (name: string) => document.querySelector<HTMLInputElement>(`[data-testid="parts.dialog.field"][data-field="${name}"] input`)!;
const cards = () => qa("parts.agent-step").map((c) => ({ step: c.dataset["step"], title: c.querySelector(".rw-agent-step__title")!.textContent, rows: Object.fromEntries([...c.querySelectorAll<HTMLElement>("[data-row]")].map((r) => [r.querySelector("dt")!.textContent, r.querySelector("dd")!.textContent])) }));
const height = () => Math.max(...scene().solids.map((s) => (s.mesh.geometry.computeBoundingBox(), s.mesh.geometry.boundingBox!.max.z)));
const HOLE: Op = { op: "add_feature", name: "Wire hole", feature: { kind: "hole", diameter: "3 mm" } };

describe("the agent's work", () => {
  it("K28: a change of the agent's is a step of the history and features in the list, each marked as its own, and a card says what was expected of the step and what was measured", async () => {
    const { write, part } = await open();
    expect(marked()).toEqual([]);
    expect(q("parts.features.legend")).toBeNull();
    expect(cards()).toEqual([]);

    // The session says what the step did and what was expected of it.
    await write("mcp", "Drill the wire hole", [HOLE], {
      tool: "part_edit",
      parts: [{ part: "plate", features: [{ id: "f10", name: "Wire hole", change: "added" }], expect: { bodies: 1, volume_mm3: 6380, volume_within_pct: 2 }, numbers: { ...NUMBERS, volume_mm3: 6371.7 } }],
    } as Partial<Step>);
    expect(part.features.map((f) => f.id)).toContain("f10");

    // The history: whose each step is.
    const strip = qa("history.step");
    expect(strip.map((s) => [s.querySelector(".rw-step__name")!.textContent, s.querySelector('[data-icon="agent"]')?.getAttribute("aria-label") ?? null])).toEqual([
      ["Draw the plate", null],
      ["Drill the wire hole", "By the agent:"],
    ]);
    // The list: the agent's feature, and not the person's.
    expect(marked()).toEqual(["f10 made"]);
    expect(row("f10").getAttribute("aria-label")).toContain("made by the agent");
    expect(row("f4").getAttribute("aria-label")).not.toContain("agent");
    expect(q("parts.features.legend")!.textContent).toBe("Made by agent");
    // The card: its two rows.
    expect(cards()).toEqual([{ step: "2", title: "Drill the wire hole", rows: { Expected: "1 body · about 6,380 mm³", Measured: "1 body · 6,371.7 mm³", "New issues": "None" } }]);
  });

  it("leaves a step to the conversation that tells of it, and shows it over any other", async () => {
    const { write, store } = await open();
    await write("mcp", "Drill the wire hole", [HOLE], { tool: "part_edit", thread: "t-hole" });
    expect(cards().map((c) => c.step)).toEqual(["2"]);
    const show = (threadId: string) => act(async () => store.setState((s) => ({ ...s, chat: { ...s.chat, lecturn: { ...s.chat.lecturn, embedded: true, activeThreadId: threadId } } })));
    await show("t-hole");
    expect(cards()).toEqual([]);
    expect(q("parts.agent-steps")).toBeNull();
    await show("t-other");
    expect(cards().map((c) => c.step)).toEqual(["2"]);
  });

  it("proves a step in one place: with its picture on its own card, and nothing of it over the conversation that has the card", async () => {
    const { write, store } = await open();
    await write("ui", "Round the edge less", [{ op: "change_feature", feature: "f5", set: { radius: "0.5 mm" } }], { parts: [{ part: "plate", features: [{ id: "f5", name: "Rounded edge", change: "changed" }] }] } as Partial<Step>);
    await write("mcp", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "6 mm" } }], { tool: "part_edit", thread: "t-slab", parts: [{ part: "plate", features: [{ id: "f4", name: "Slab", change: "changed" }], expect: { bodies: 1 }, numbers: NUMBERS }] } as Partial<Step>);
    const drawn = () => qa("parts.agent-section.drawing");
    expect(drawn().map((d) => d.closest<HTMLElement>('[data-testid="parts.agent-step"]')?.dataset["step"])).toEqual(["3"]);
    expect(q("parts.agent-section.key")!.textContent).toBe("What this step made or changed");
    await act(async () => store.setState((s) => ({ ...s, chat: { ...s.chat, lecturn: { ...s.chat.lecturn, embedded: true, activeThreadId: "t-slab" } } })));
    // Only the notice is left, which no card says.
    expect([...q("parts.agent-steps")!.children].map((c) => (c as HTMLElement).dataset["testid"])).toEqual(["parts.agent-picked"]);
    expect(drawn()).toEqual([]);
  });

  it("says that it went on from the person's change, and marks that on the model until something is picked", async () => {
    const { write } = await open();
    expect(q("parts.agent-picked")).toBeNull();
    await write("ui", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "6 mm" } }], { parts: [{ part: "plate", features: [{ id: "f4", name: "Slab", change: "changed" }] }] } as Partial<Step>);
    expect(q("parts.agent-picked")).toBeNull();
    await write("mcp", "Drill the wire hole", [HOLE], { tool: "part_edit" });
    expect(q("parts.agent-picked")!.textContent).toBe("You changed Slab from 4 to 6 mm. The agent picked up your change.");
    expect(q("parts.agent-picked")!.dataset["step"]).toBe("2");
    await settle(200);
    expect(q("parts.yours")!.textContent).toBe("Slab 4 to 6 mm · changed by you");
    // Its row in the list says so too, and the agent's do not.
    expect(row("f4").getAttribute("aria-label")).toContain("changed by you");
    expect(qa("parts.feature").filter((r) => r.querySelector('[data-icon="hand"]') !== null).map((r) => r.dataset["feature"])).toEqual(["f4"]);
    await click(row("f1"));
    expect(q("parts.yours")).toBeNull();
    // The person's next change is not the agent's to have picked up.
    await write("ui", "Thin the slab", [{ op: "change_feature", feature: "f4", set: { distance: "5 mm" } }]);
    expect(q("parts.agent-picked")).toBeNull();
  });

  it("is told by how the part changed where the session does not say, and a feature the person changes is theirs again", async () => {
    const { write, parts, push } = await open();
    await write("mcp", "Thicken the slab and drill it", [{ op: "change_feature", feature: "f4", set: { distance: "6 mm" } }, HOLE]);
    expect(marked()).toEqual(["f4 changed", "f10 made"]);
    expect(q("parts.features.legend")!.textContent).toBe("Made or changed by agent");
    // Nothing was said of what was expected, so nothing is claimed.
    expect(cards()).toEqual([{ step: "2", title: "Thicken the slab and drill it", rows: { Measured: "1 body · 6,400 mm³", "New issues": "None" } }]);

    await act(async () => void (await parts().change("no", [{ op: "change_feature", feature: "f10", set: { diameter: "4 mm" } }], "Widen the hole")));
    await push();
    expect(marked()).toEqual(["f4 changed"]);
    // Somebody whose changes are not known has written: what they did is not called the agent's.
    await write("watcher", "Edited outside", [{ op: "change_feature", feature: "f5", set: { radius: "0.5 mm" } }]);
    expect(marked()).toEqual([]);
  });

  it("goes back to the marks of a state that is restored", async () => {
    const { write } = await open();
    await write("mcp", "Drill it", [HOLE]);
    await write("mcp", "Round it more", [{ op: "change_feature", feature: "f5", set: { radius: "2 mm" } }]);
    expect(marked()).toEqual(["f5 changed", "f10 made"]);
    await write("ui", "Restore step:2", [{ op: "change_feature", feature: "f5", set: { radius: "1 mm" } }], { tool: "history_restore" });
    expect(marked()).toEqual(["f10 made"]);
  });

  it("says so in the view while the agent is writing to the open part, and not once it is written", async () => {
    const { push, write } = await open();
    const notice = () => q("parts.view.agent")!;
    expect(notice().getAttribute("role")).toBe("status");
    expect(notice().textContent).toBe("");
    // A batch of the agent's that is held while it builds.
    await push({ writing: [{ part: "plate", origin: "mcp", thread: "t1" }] });
    expect(notice().textContent).toBe("Agent is working on this part");
    // Neither another part's, nor the person's own.
    await push({ writing: [{ part: "ring", origin: "mcp" }, { part: "plate", origin: "ui" }] });
    expect(notice().textContent).toBe("");
    await push({ writing: [{ part: "plate", origin: "mcp" }] });
    await write("mcp", "Drill it", [HOLE]);
    await push({ writing: [] });
    expect(notice().textContent).toBe("");
  });
});

describe("a dialog on a part that is changed", () => {
  it("K29, dialogs: what was typed is kept, marked out of date, and can be re-applied or discarded, and the session is told of it", async () => {
    const { write, parts, part, sent } = await open();
    const told = () => sent.filter((s) => s.method === "part.draft").map((s) => s.params["parts"]);
    await act(async () => parts().editFeature("f5"));
    expect(told()).toEqual([]);
    await type(size("radius"), "2 mm");
    await settle(200);
    expect(told()).toEqual([["plate"]]);

    await write("mcp", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "8 mm" } }]);
    expect(q("parts.dialog")!.dataset["state"]).toBe("stale");
    expect(q("parts.dialog.stale")!.getAttribute("role")).toBe("alert");
    expect(q("parts.dialog.stale")!.textContent).toContain("Out of date. The agent changed this part while this was open. What you entered is kept.");
    expect(size("radius").value).toBe("2 mm");
    // The view is the part as it is now, and the tick writes nothing.
    expect(height()).toBe(8);
    expect(q("parts.view.preview")).toBeNull();
    const steps = part.steps.length;
    await click(q("parts.dialog.accept"));
    await key("Enter");
    expect(part.steps).toHaveLength(steps);

    await click(q("parts.dialog.reapply"));
    await settle(200);
    expect(q("parts.dialog")!.dataset["state"]).toBe("ready");
    expect(q("parts.dialog.stale")).toBeNull();
    expect(size("radius").value).toBe("2 mm");

    // Once more, and this time it is let go.
    await write("mcp", "Thin the slab", [{ op: "change_feature", feature: "f4", set: { distance: "5 mm" } }]);
    await click(q("parts.dialog.discard"));
    await settle();
    expect(q("parts.dialog")).toBeNull();
    expect(part.features.find((f) => f.id === "f5")!.fields).toMatchObject({ radius: "1 mm" });
    expect(told()).toEqual([["plate"], []]);
  });

  it("is kept through an undo", async () => {
    const { write, parts } = await open();
    await write("ui", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "8 mm" } }]);
    await act(async () => parts().editFeature("f5"));
    await type(size("radius"), "2 mm");
    await write("ui", "Restore step:1", [{ op: "change_feature", feature: "f4", set: { distance: "4 mm" } }], { tool: "history_restore" });
    expect(q("parts.dialog.stale")!.textContent).toContain("This part changed while this was open");
    expect(size("radius").value).toBe("2 mm");
  });

  it("is there again when its part is, after another was looked at, and out of date if the part changed meanwhile", async () => {
    const { write, parts, sent } = await open();
    await act(async () => parts().newFeature("fillet", [], null));
    await type(size("radius"), "1.5 mm");
    const tab = (id: string) => qa("parts.tab").find((t) => t.dataset["part"] === id)!;
    await click(tab("ring"));
    await settle();
    expect(q("parts.dialog")).toBeNull();
    expect(tab("plate").querySelector('[data-testid="parts.tab.draft"]')!.getAttribute("aria-label")).toBe("Unsaved feature");
    await click(tab("plate"));
    await settle(200);
    expect(q("parts.dialog")!.dataset["state"]).not.toBe("stale");
    expect(size("radius").value).toBe("1.5 mm");

    await click(tab("ring"));
    await settle();
    await write("mcp", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "8 mm" } }]);
    await click(tab("plate"));
    await settle(200);
    expect(q("parts.dialog")!.dataset["state"]).toBe("stale");
    expect(size("radius").value).toBe("1.5 mm");
    // Told once: the draft was there all along.
    expect(sent.filter((s) => s.method === "part.draft").map((s) => s.params["parts"])).toEqual([["plate"]]);
  });
});
