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

/** Colours to begin with; the agent can give any other, and more than a colour. */
const COLORS: readonly { label: string; color: string }[] = [
  { label: "White", color: "#e8e6e0" },
  { label: "Gray", color: "#8b9196" },
  { label: "Black", color: "#2a2d30" },
  { label: "Red", color: "#c23b34" },
  { label: "Orange", color: "#d9822b" },
  { label: "Yellow", color: "#e0c341" },
  { label: "Green", color: "#4f9a5b" },
  { label: "Blue", color: "#3f74b8" },
  { label: "Purple", color: "#7e5aa8" },
];

/** How many of what lies under the pointer the menu lists. */
const LISTED = 12;

export function pickMenu({ store, ui, doc, model, hover, picks, text, actions }: PickMenuIn): MenuEntry[] {
  const parts = store.getState().parts;
  // While a dialog is open the view only fills its fields, and for a new sketch only says where it goes.
  const making = parts.dialog !== null || parts.sketch !== null;
  const clear: MenuEntry[] = making ? [] : picks.length > 0 || parts.feature !== null ? [{ id: "clear", label: "Clear selection", hint: "Space", onSelect: () => parts.clearSelection() }] : [];
  const fit: MenuEntry = { id: "fit", label: "Fit view", hint: "F", onSelect: () => actions.fit() };
  const look = (on: readonly Topo[]): MenuEntry => ({
    id: "look",
    label: "Appearance",
    disabled: parts.busy,
    submenu: [
      ...COLORS.map((c): MenuEntry => ({ id: c.color, label: c.label, icon: <span className="rw-swatch" style={{ background: c.color }} />, onSelect: () => void parts.setLook(on, c.color) })),
      { kind: "divider", id: "ld" },
      { id: "none", label: "No color of its own", onSelect: () => void parts.setLook(on, null) },
    ],
  });
  if (hover === null) {
    return [
      { kind: "heading", id: "h", label: "Part" },
      ...clear,
      fit,
      ...(making || !model.whole || model.bodies.length === 0 ? [] : [look(model.bodies.map((b) => ({ kind: "body", body: b.body, index: 0, name: b.body })))]),
      { id: "measure", label: picks.length > 0 ? "Measure the selection" : "Measure the part", hint: "M", onSelect: () => ui.setMeasure(true) },
      { id: "section", label: "Section", checked: ui.get().section.on, onSelect: () => ui.setSection({ on: !ui.get().section.on }) },
    ];
  }
  const { topo } = hover.stack[hover.at]!;
  const held = picks.some((p) => topoKey(p) === topoKey(topo));
  const takes = parts.dialog === null ? null : parts.dialog.form.fields.find((f) => f.key === parts.dialog!.active);
  const fits = takes === null || (takes?.type === "refs" && takes.takes.includes(topo.kind));
  const words = model.words.of(topo);
  const maker = doc?.features.find((f) => f.id === words.maker) ?? null;
  const mesh = model.bodies.find((b) => b.body === topo.body)?.mesh;
  const normal = topo.kind === "face" && mesh !== undefined ? flatNormal(mesh, topo.index) : null;
  const others = hover.stack.map((h) => h.topo).filter((t) => topoKey(t) !== topoKey(topo));
  const out: MenuEntry[] = [
    { kind: "heading", id: "h", label: text(topo) },
    ...(!fits ? [] : [{ id: "pick", label: held ? `Deselect ${KIND[topo.kind]}` : `Select ${KIND[topo.kind]}`, onSelect: () => parts.pick(topo) } as const]),
  ];
  if (others.length > 0) {
    out.push({
      id: "other",
      label: "Select other",
      hint: "O",
      submenu: others.slice(0, LISTED).map((t, i): MenuEntry => ({ id: `other-${i}`, label: text(t), onSelect: () => store.getState().parts.pick(t) })),
    });
  }
  if (topo.kind !== "body" && !making) out.push({ id: "body", label: "Select body", onSelect: () => parts.pick({ kind: "body", body: topo.body, index: 0, name: topo.body }) });
  if (maker !== null && !making) {
    out.push({ id: "maker", label: `Show ${maker.name} in the list`, onSelect: () => parts.selectFeature(maker.id) }, { id: "edit", label: `Edit ${maker.name}…`, disabled: parts.busy, onSelect: () => void parts.editFeature(maker.id) });
  }
  out.push(...clear);
  if (!making && topo.name !== "") {
    // What a menu does, it does to all that is picked when it was opened on one of them.
    const all = held ? picks.filter((p) => p.kind === topo.kind) : [topo];
    const known = new Set((parts.kinds ?? []).map((k) => k.name));
    const start = (kind: string, label: string): MenuEntry[] => (known.has(kind) ? [{ id: kind, label, disabled: parts.busy, onSelect: () => void store.getState().parts.newFeature(kind, all) }] : []);
    const make =
      topo.kind === "edge"
        ? [...start("fillet", all.length > 1 ? `Fillet ${all.length} edges…` : "Fillet edge…"), ...start("chamfer", all.length > 1 ? `Chamfer ${all.length} edges…` : "Chamfer edge…")]
        : topo.kind === "face"
          ? [...(normal === null || !known.has("sketch") ? [] : [{ id: "sketch", label: "New sketch on this face", hint: "Shift+S", disabled: parts.busy, onSelect: () => parts.newSketch({ face: topo.name }) }]), ...start("fillet", "Fillet its edges…"), ...(normal === null ? [] : start("plane", "Plane from this face…"))]
          : [];
    if (make.length > 0) out.push({ kind: "divider", id: "d0" }, ...make);
    // The look of the saved part is what is changed, so what is colored has to be in it.
    if (model.whole && (topo.kind === "face" || topo.kind === "body")) {
      out.push(look(all));
    }
  }
  out.push({ kind: "divider", id: "d1" });
  if (normal !== null) out.push({ id: "normal", label: "View normal to", hint: "N", onSelect: () => ui.aim(facePose([normal.x, normal.y, normal.z])) });
  out.push(fit);
  if (making) return out;
  out.push({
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
