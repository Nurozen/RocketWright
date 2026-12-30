/** What can be done with a face, an edge, a corner, a body or the part: only what applies to it. */
import type { AppStore } from "../../state/store.ts";
import type { MenuEntry } from "../../ui/Menu.tsx";
import { topoKey, type Topo, type TopoKind } from "../../viewport/topo.ts";
import { flatNormal } from "../../viewport/topoPick.ts";
import type { PartDoc, PartEntry } from "./model.ts";
import type { PickModel } from "./PartPicking.tsx";
import { facePose, type Hover, type PartsUi } from "./partsUi.ts";

/** What the page around the view does for the menu. */
export interface MenuActions {
  fit(): void;
}

export interface PickMenuIn {
  store: AppStore;
  ui: PartsUi;
  entry: PartEntry;
  doc: PartDoc | null;
  model: PickModel;
  /** Null over empty space, where the menu is the part's. */
  hover: Hover | null;
  picks: readonly Topo[];
  text: (t: Topo) => string;
  actions: MenuActions;
}

const KIND: Record<TopoKind, string> = { face: "face", edge: "edge", vertex: "corner", body: "body" };

/** How many of what lies under the pointer the menu lists. */
const LISTED = 12;

export function pickMenu({ store, ui, doc, model, hover, picks, text, actions }: PickMenuIn): MenuEntry[] {
  const parts = store.getState().parts;
  const clear: MenuEntry[] = picks.length > 0 || parts.feature !== null ? [{ id: "clear", label: "Clear selection", hint: "Space", onSelect: () => parts.clearSelection() }] : [];
  const fit: MenuEntry = { id: "fit", label: "Fit view", hint: "F", onSelect: () => actions.fit() };
  if (hover === null) {
    return [
      { kind: "heading", id: "h", label: "Part" },
      ...clear,
      fit,
      { id: "measure", label: picks.length > 0 ? "Measure the selection" : "Measure the part", hint: "M", onSelect: () => ui.setMeasure(true) },
      { id: "section", label: "Section", checked: ui.get().section.on, onSelect: () => ui.setSection({ on: !ui.get().section.on }) },
    ];
  }
  const { topo } = hover.stack[hover.at]!;
  const held = picks.some((p) => topoKey(p) === topoKey(topo));
  const words = model.words.of(topo);
  const maker = doc?.features.find((f) => f.id === words.maker) ?? null;
  const mesh = model.bodies.find((b) => b.body === topo.body)?.mesh;
  const normal = topo.kind === "face" && mesh !== undefined ? flatNormal(mesh, topo.index) : null;
  const others = hover.stack.map((h) => h.topo).filter((t) => topoKey(t) !== topoKey(topo));
  const out: MenuEntry[] = [
    { kind: "heading", id: "h", label: text(topo) },
    { id: "pick", label: held ? `Deselect ${KIND[topo.kind]}` : `Select ${KIND[topo.kind]}`, onSelect: () => parts.pick(topo) },
  ];
  if (others.length > 0) {
    out.push({
      id: "other",
      label: "Select other",
      hint: "O",
      submenu: others.slice(0, LISTED).map((t, i): MenuEntry => ({ id: `other-${i}`, label: text(t), onSelect: () => store.getState().parts.pick(t) })),
    });
  }
  if (topo.kind !== "body") out.push({ id: "body", label: "Select body", onSelect: () => parts.pick({ kind: "body", body: topo.body, index: 0, name: topo.body }) });
  if (maker !== null) out.push({ id: "maker", label: `Show ${maker.name} in the list`, onSelect: () => parts.selectFeature(maker.id) });
  out.push(...clear, { kind: "divider", id: "d1" });
  if (normal !== null) out.push({ id: "normal", label: "View normal to", hint: "N", onSelect: () => ui.aim(facePose([normal.x, normal.y, normal.z])) });
  out.push(fit, {
    id: "measure",
    label: "Measure",
    hint: "M",
    onSelect: () => {
      if (!held) store.getState().parts.pick(topo);
      ui.setMeasure(true);
    },
  });
  return out;
}
