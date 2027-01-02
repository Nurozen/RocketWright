/**
 * The whole Parts page over a fake session, for its tests: the rail, the view
 * and the tools, with a block whose faces, edges and corners can be pointed at
 * where they stand on the 800 x 600 canvas of `previewDouble.ts`. A test file
 * mocks `fabricate/previewView.ts` with that and `loadPartMesh` with `meshOf`
 * (`slabMeshes.ts`). Test data only.
 */
import type { schema } from "@rw/contracts";
import { act, type ReactNode } from "react";
import type { AppStore } from "../../state/store.ts";
import { byTestId as q, renderInto } from "../../testing/render.tsx";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import type { TopoKind } from "../../viewport/topo.ts";
import { entry, fakeSession, partsStore, plate, took, type Sent } from "./fixtures.ts";
import { PartsWorkspace } from "./PartsPage.tsx";
import { PartsRail } from "./PartsRail.tsx";
import type { ProbedTopo } from "./partsProbe.ts";
import { PartsToolbar } from "./PartsToolbar.tsx";
import { createPartsUi, type PartsUi } from "./partsUi.ts";

export interface World {
  parts: schema.PartEntry[];
  doc: (id: string) => schema.PartGetOut;
  edit: (p: Record<string, unknown>) => unknown;
  measure: (p: Record<string, unknown>) => unknown;
  help: (topic: string | undefined) => unknown;
  names: (p: Record<string, unknown>) => unknown;
  sketch: (p: Record<string, unknown>) => unknown;
  outlines: (p: Record<string, unknown>) => unknown;
  library: (p: Record<string, unknown>) => unknown;
  draft: (parts: string[]) => unknown;
}

export const MESH = [{ body: "f4", key: "slab", bytes: 1 }];
export const slabDoc = (over: Partial<schema.PartGetOut> = {}): schema.PartGetOut => plate({ meshes: MESH, ...over });

export interface Page {
  world: World;
  store: AppStore;
  ui: PartsUi;
  sent: Sent[];
  edits: () => Record<string, unknown>[];
}

const deps: KernelMeshDeps = { fetchMesh: async () => new Uint8Array(), hash: async () => "" };

export async function openPage(over: Partial<World> = {}, beside?: (store: AppStore, ui: PartsUi) => ReactNode): Promise<Page> {
  const world: World = {
    parts: [entry("plate")],
    doc: () => slabDoc(),
    edit: () => took(),
    measure: (p) => ({ part: p["part"], revision: "r1" }),
    help: () => ({ summary: "", kinds: [], ops: [] }),
    names: (p) => ({ part: p["part"], revision: "r1", total: 0, names: [] }),
    sketch: () => {
      throw new Error("this session solves no sketch");
    },
    outlines: () => {
      throw new Error("this session has no rocket");
    },
    library: () => ({ items: [], total: 0 }),
    draft: () => ({}),
    ...over,
  };
  const { client, sent, edits } = fakeSession({
    "part.list": () => ({ parts: world.parts }),
    "part.get": ({ part }) => world.doc(part as string),
    "part.edit": (p) => world.edit(p),
    "part.measure": (p) => world.measure(p),
    "part.help": (p) => world.help(p["topic"] as string | undefined),
    "part.names": (p) => world.names(p),
    "part.sketch": (p) => world.sketch(p),
    "component.outlines": (p) => world.outlines(p),
    "library.search": (p) => world.library(p),
    "part.draft": (p) => world.draft(p["parts"] as string[]),
  });
  const store = await partsStore(client);
  const ui = createPartsUi();
  await renderInto(
    <>
      <PartsRail store={store} ui={ui} />
      <PartsWorkspace store={store} ui={ui} httpBase="http://127.0.0.1:9" meshDeps={deps} />
      <PartsToolbar store={store} ui={ui} />
      {beside?.(store, ui)}
    </>,
  );
  await settle();
  return { world, store, ui, sent, edits };
}

export function browserDoubles(): void {
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as never;
  window.matchMedia = ((query: string) => ({ matches: false, media: query, addEventListener: () => undefined, removeEventListener: () => undefined })) as never;
}

export const settle = (ms = 80) => act(async () => void (await new Promise((r) => setTimeout(r, ms))));
export const click = (el: Element | null | undefined) => act(async () => (el as HTMLElement).click());
export const type = (el: HTMLInputElement | HTMLSelectElement, value: string) =>
  act(async () => {
    const proto = el instanceof HTMLSelectElement ? HTMLSelectElement : HTMLInputElement;
    Object.getOwnPropertyDescriptor(proto.prototype, "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
export const key = (k: string, init: KeyboardEventInit = {}, el: EventTarget = document.body) =>
  act(async () => {
    const code = /^[a-z]$/i.test(k) ? `Key${k.toUpperCase()}` : k === " " ? "Space" : k;
    el.dispatchEvent(new KeyboardEvent("keydown", { key: k, code, bubbles: true, cancelable: true, ...init }));
  });
export const menuItem = (label: string) => [...document.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find((i) => i.textContent?.startsWith(label));
export const menuLabels = () => [...document.querySelectorAll('[role="menu"] > li > button')].map((b) => b.querySelector(".rw-ui-menu__label")!.textContent);

/** The thing of this kind whose words match, and where it is on the canvas. */
export function thing(kind: TopoKind, words: string | RegExp): ProbedTopo & { at: { x: number; y: number } } {
  const found = window.__rwParts!.topo(kind).find((t) => (typeof words === "string" ? t.words === words : words.test(t.words)) && t.at !== null);
  if (found === undefined) throw new Error(`nothing in sight is called ${String(words)}: ${window.__rwParts!.topo(kind).map((t) => `${t.words}${t.at === null ? " (hidden)" : ""}`).join("; ")}`);
  return found as ProbedTopo & { at: { x: number; y: number } };
}

type At = { x: number; y: number };
const stage = () => q("parts.view")!.querySelector("canvas")!;
const pointer = (name: string, { x, y }: At, init: PointerEventInit = {}) => act(async () => void stage().dispatchEvent(new PointerEvent(name, { clientX: x, clientY: y, bubbles: true, cancelable: true, pointerId: 1, ...init })));

export const hoverAt = (at: At) => pointer("pointermove", at);
export async function clickAt(at: At, init: PointerEventInit = {}): Promise<void> {
  await hoverAt(at);
  await pointer("pointerdown", at, init);
  await pointer("pointerup", at, init);
}
export async function dragOver(from: At, to: At, init: PointerEventInit = {}, atEnd?: () => void): Promise<void> {
  await pointer("pointerdown", from, init);
  await pointer("pointermove", { x: (from.x + to.x) / 2, y: (from.y + to.y) / 2 }, init);
  await pointer("pointermove", to, init);
  atEnd?.();
  await pointer("pointerup", to, init);
}
