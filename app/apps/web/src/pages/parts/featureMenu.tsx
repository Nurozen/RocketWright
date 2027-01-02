/** What can be done with a feature: only what applies to it as it stands. */
import type { AppStore } from "../../state/store.ts";
import type { MenuEntry } from "../../ui/Menu.tsx";
import type { PartDoc, PartFeature } from "./model.ts";
import type { PartsUi } from "./partsUi.ts";

export function featureMenu({ store, ui, doc, feature: f }: { store: AppStore; ui: PartsUi; doc: PartDoc; feature: PartFeature }): MenuEntry[] {
  const parts = store.getState().parts;
  const at = doc.features.findIndex((x) => x.id === f.id);
  const last = at === doc.features.length - 1;
  const here = parts.bar === f.id || (parts.bar === null && last);
  const off = f.status === "suppressed";
  const out: MenuEntry[] = [
    { kind: "heading", id: "h", label: f.name },
    { id: "edit", label: "Edit…", hint: "Enter", disabled: parts.busy, onSelect: () => void parts.editFeature(f.id) },
    ...(f.kind === "sketch" ? [{ id: "plane", label: "Edit plane…", disabled: parts.busy, onSelect: () => void parts.editPlane(f.id) }] : []),
    { id: "rename", label: "Rename", hint: "F2", disabled: parts.busy, onSelect: () => ui.setRenaming(f.id) },
    { kind: "divider", id: "d1" },
  ];
  if (!here) out.push({ id: "roll-here", label: "Roll to here", onSelect: () => parts.rollTo(f.id) });
  if (parts.bar !== null) out.push({ id: "roll-end", label: "Roll to end", onSelect: () => parts.rollTo(null) });
  if (!here || parts.bar !== null) out.push({ kind: "divider", id: "d2" });
  if (at > 0) out.push({ id: "up", label: "Move up", hint: "Alt+↑", disabled: parts.busy, onSelect: () => void parts.moveFeature(f.id, doc.features[at - 2]?.id ?? "") });
  if (!last) out.push({ id: "down", label: "Move down", hint: "Alt+↓", disabled: parts.busy, onSelect: () => void parts.moveFeature(f.id, doc.features[at + 1]!.id) });
  out.push(
    { id: "suppress", label: off ? "Unsuppress" : "Suppress", disabled: parts.busy, onSelect: () => void parts.suppressFeature(f.id, !off) },
    { kind: "divider", id: "d3" },
    { id: "delete", label: "Delete", hint: "Del", danger: true, disabled: parts.busy, onSelect: () => void parts.deleteFeature(f.id) },
  );
  return out;
}

/** The rollback bar's own. */
export function barMenu(store: AppStore): MenuEntry[] {
  const parts = store.getState().parts;
  const { features = [] } = parts.doc ?? {};
  const out: MenuEntry[] = [{ kind: "heading", id: "h", label: "Rollback bar" }];
  if (parts.bar !== "" && features.length > 0) out.push({ id: "roll-start", label: "Roll to start", onSelect: () => parts.rollTo("") });
  if (parts.bar !== null) out.push({ id: "roll-end", label: "Roll to end", onSelect: () => parts.rollTo(null) });
  return out;
}
