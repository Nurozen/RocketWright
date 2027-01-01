/** The sketch's tools, in the row the feature tools have otherwise. Where they do not all fit, those used least go in a menu. */
import { useLayoutEffect, useRef, useState } from "react";
import { Icon, type IconName } from "../../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../../state/store.ts";
import { MenuButton, type MenuEntry } from "../../../ui/Menu.tsx";
import { construction, takeTool, type Deck } from "./commands.ts";
import { CONSTRAINTS } from "./constrain.ts";
import { useSketchUi, type SketchUi } from "./sketchUi.ts";
import { TOOLS, type SketchTool } from "./tools.ts";

/** Tools that share a button: it brings the one used last. */
const FAMILIES: Readonly<Record<string, readonly SketchTool[]>> = {
  rectangle: ["rectangle", "center_rectangle", "polygon"],
  circle: ["circle", "ellipse"],
  arc: ["arc", "center_arc"],
  project: ["project", "import"],
  pattern: ["linear_pattern", "circular_pattern"],
};
const GROUPS: readonly (readonly string[])[] = [
  ["line", "rectangle", "circle", "arc", "spline", "slot", "text", "point", "project"],
  ["trim", "extend", "split", "offset", "fillet", "chamfer", "mirror", "pattern"],
  ["dimension"],
];
/** What goes in the menu when the row is narrower than `under` px, those used least first. */
const LATER: readonly { under: number; tools: readonly string[] }[] = [
  { under: 1345, tools: ["split", "chamfer", "point"] },
  { under: 1235, tools: ["extend", "pattern"] },
  { under: 1120, tools: ["slot", "text"] },
  { under: 1020, tools: ["fillet", "mirror", "spline"] },
  { under: 870, tools: ["constraints"] },
  { under: 695, tools: ["offset", "project"] },
];

export const SHORT: Readonly<Record<string, string>> = { center_rectangle: "Rectangle", center_arc: "Arc", linear_pattern: "Pattern", circular_pattern: "Pattern", import: "Import" };

export function SketchToolbar({ store, ui }: { store: AppStore; ui: SketchUi }) {
  const deck: Deck = { store, ui };
  const state = useSketchUi(ui);
  const held = useAppState(store, (s) => {
    const k = s.parts.sketch;
    return k === null || k.fields === null ? "Choose where to draw first" : k.stale ? "The part changed: say what to do with the drawing first" : k.saving ? "The sketch is being saved" : null;
  });
  const row = useRef<HTMLDivElement>(null);
  const [tight, setTight] = useState(0);
  useLayoutEffect(() => {
    const el = row.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const fit = () => setTight(el.clientWidth === 0 ? 0 : LATER.filter((l) => el.clientWidth < l.under).length);
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const later = LATER.slice(0, tight).flatMap((l) => l.tools);

  const take = (tool: SketchTool): void => {
    if (held !== null) return;
    const family = Object.entries(FAMILIES).find(([, of]) => of.includes(tool))?.[0];
    if (family !== undefined) ui.set({ last: { ...ui.get().last, [family]: tool } });
    // The tool in hand, once more, is put down.
    takeTool(deck, ui.get().tool === tool ? "select" : tool);
  };
  const entry = (tool: SketchTool): MenuEntry => ({ id: tool, label: TOOLS[tool]!.title, icon: <Icon name={TOOLS[tool]!.icon} size={18} />, ...(TOOLS[tool]!.key === undefined ? {} : { hint: TOOLS[tool]!.key }), checked: state.tool === tool, onSelect: () => take(tool) });
  const button = (tool: SketchTool) => {
    const t = TOOLS[tool]!;
    return (
      <button key={tool} type="button" className="rw-part-tool" data-testid={`sketch.tool.${tool}`} aria-label={t.title} aria-pressed={state.tool === tool} aria-disabled={held !== null ? true : undefined} title={held ?? `${t.title}${t.key === undefined ? "" : ` (${t.key})`}${t.hint === "" ? "" : `. ${t.hint}`}`} onClick={() => take(tool)}>
        <Icon name={t.icon} size={20} />
        {SHORT[tool] ?? t.title}
      </button>
    );
  };
  const piece = (id: string) => {
    const family = FAMILIES[id];
    if (family === undefined) return button(id as SketchTool);
    return (
      <span key={id} className="rw-part-tool-pair">
        {button(family.includes(state.tool) ? state.tool : (state.last[id] ?? family[0]!))}
        {held === null && (
          <MenuButton testId={`sketch.tool.${id}.more`} label={`Kinds of ${id}`} className="rw-part-tool-pair__more" items={family.map(entry)}>
            <Icon name="chevron-down" size={12} />
          </MenuButton>
        )}
      </span>
    );
  };
  const menu = (testId: string, label: string, icon: IconName, items: MenuEntry[]) => {
    const inside = (
      <>
        <Icon name={icon} size={20} />
        <span className="rw-part-tool__menu">
          {label}
          <Icon name="chevron-down" size={12} />
        </span>
      </>
    );
    return held === null ? (
      <MenuButton testId={testId} label={label} className="rw-part-tool" items={items}>
        {inside}
      </MenuButton>
    ) : (
      <button type="button" className="rw-part-tool" data-testid={testId} aria-disabled title={held}>
        {inside}
      </button>
    );
  };
  const more = GROUPS.flat().filter((t) => later.includes(t)).flatMap((t) => FAMILIES[t] ?? [t as SketchTool]);
  return (
    <div ref={row} className="rw-toolbar rw-part-tools rw-sketch-tools" data-tight={tight === 0 ? undefined : tight} role="toolbar" aria-label="Sketch tools" data-rw-region="viewport-toolbar" data-testid="sketch.tools">
      {GROUPS.map((g, i) => (
        <div key={i} className="rw-part-tools__group">
          {i > 0 && <span className="rw-part-tools__sep" aria-hidden />}
          {g.filter((t) => !later.includes(t)).map(piece)}
          {i === 0 && (
            <button type="button" className="rw-part-tool" data-testid="sketch.construction" aria-pressed={state.construction} aria-disabled={held !== null ? true : undefined} title="Construction geometry: guides that no feature uses. With curves picked, it changes them (Q)" onClick={() => held === null && construction(deck)}>
              <Icon name="sk-construction" size={20} />
              Guide
            </button>
          )}
          {i === 1 && more.length > 0 && menu("sketch.tool.more", "More", "more", more.map(entry))}
        </div>
      ))}
      <div className="rw-part-tools__group rw-sketch-tools__constraints" role="group" aria-label="Constraints">
        <span className="rw-part-tools__sep" aria-hidden />
        {later.includes("constraints") ? (
          menu("sketch.constraints", "Constraints", "sk-marks", CONSTRAINTS.map((c) => entry(`constrain:${c.type}`)))
        ) : (
          <>
            <span className="rw-sketch-tools__label" aria-hidden>
              Constraints
            </span>
            <span className="rw-sketch-tools__grid">
              {CONSTRAINTS.map((c) => (
                <button key={c.type} type="button" className="rw-sketch-tools__constraint" data-testid={`sketch.constrain.${c.type}`} aria-label={c.title} aria-pressed={state.tool === `constrain:${c.type}`} aria-disabled={held !== null ? true : undefined} title={held ?? `${c.title}. ${c.hint}`} onClick={() => take(`constrain:${c.type}`)}>
                  <Icon name={c.icon} size={16} />
                </button>
              ))}
            </span>
          </>
        )}
      </div>
    </div>
  );
}
