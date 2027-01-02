/**
 * The Parts page's tools, in the shell's toolbar row under the view: one for
 * each kind of feature the document takes, in the order a part is made. A kind
 * this page has no place for still gets its button, after the others. In a
 * window too narrow for them all, those used least are in a "More" menu.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { MenuButton, type MenuEntry } from "../../ui/Menu.tsx";
import { Modal } from "../../ui/Modal.tsx";
import { overlayOpen } from "../assembly/partOps.ts";
import { kindIcon, kindLabel } from "./model.ts";
import { pageKey } from "./PartPicking.tsx";
import { usePartsUi, type PartsUi } from "./partsUi.ts";
import { SHORTCUTS, TOOL_KEYS } from "./shortcuts.ts";
import { SketchToolbar } from "./sketch/SketchToolbar.tsx";

/** One kind; a menu of kinds; or, as a `pair`, kinds that share a button, which makes the one used last. */
type Tool = string | { id: string; label: string; icon: string; kinds: readonly string[]; pair?: true };

const pair = (...kinds: string[]): Tool => ({ id: kinds[0]!, label: kindLabel(kinds[0]!), icon: kinds[0]!, kinds, pair: true });
const GROUPS: readonly (readonly Tool[])[] = [
  ["sketch", "extrude", "revolve", pair("sweep", "helix"), "loft"],
  [pair("fillet", "variable_fillet"), "chamfer", pair("shell", "thicken"), { id: "faces", label: "Faces", icon: "offset_face", kinds: ["draft", "offset_face", "emboss"] }],
  [pair("hole", "thread"), { id: "linear_patterns", label: "Pattern", icon: "linear_pattern", kinds: ["linear_pattern", "circular_pattern"] }, "mirror", "boolean"],
  [
    { id: "planes", label: "Plane", icon: "plane", kinds: ["plane", "axis", "point", "mate_frame"] },
    { id: "bodies", label: "Bodies", icon: "split", kinds: ["split", "transform", "delete_body"] },
  ],
];
const kindsOf = (t: Tool): readonly string[] => (typeof t === "string" ? [t] : t.kinds);
/** What the "More" menu takes when the row is narrower than `under` px: those used least first. */
const LATER: readonly { under: number; kinds: readonly string[] }[] = [
  { under: 1105, kinds: ["draft", "offset_face", "emboss", "boolean", "plane", "axis", "point", "mate_frame", "split", "transform", "delete_body"] },
  { under: 898, kinds: ["sweep", "helix", "loft", "shell", "thicken", "mirror"] },
];
const PLACED = new Set(GROUPS.flat().flatMap(kindsOf));

const ON_ITS_WAY = "A change is on its way";

/** The kinds the document takes that a person starts, in the order of the tools. */
export function startable(kinds: readonly string[]): string[] {
  return [...[...PLACED].filter((k) => kinds.includes(k)), ...kinds.filter((k) => !PLACED.has(k))];
}

export function PartsToolbar({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const open = useAppState(store, (s) => s.parts.open);
  const ready = useAppState(store, (s) => s.parts.doc !== null && s.parts.doc.part === s.parts.open);
  const kinds = useAppState(store, (s) => s.parts.kinds);
  const busy = useAppState(store, (s) => s.parts.busy);
  const dialog = useAppState(store, (s) => s.parts.dialog);
  const drawing = useAppState(store, (s) => s.parts.sketch !== null);
  const { measure, sheet } = usePartsUi(ui);
  const row = useRef<HTMLDivElement>(null);
  /** How many of `LATER` apply. */
  const [tight, setTight] = useState(0);
  /** Of the kinds that share a button, the one it makes. */
  const [last, setLast] = useState<Readonly<Record<string, string>>>({});
  useLayoutEffect(() => {
    const el = row.current;
    if (el === null || typeof ResizeObserver === "undefined") return;
    const fit = () => setTight(el.clientWidth === 0 ? 0 : LATER.filter((l) => el.clientWidth < l.under).length);
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [open === null, drawing]);
  useEffect(() => {
    if (open !== null) void store.getState().parts.readKinds();
  }, [store, open]);

  const known = new Map((kinds ?? []).map((k) => [k.name, k.summary]));
  /** Why no tool can be used now. */
  const held = drawing ? "A sketch is open" : !ready ? "The part is still being read" : dialog !== null ? `Accept or cancel ${dialog.name} first` : busy ? ON_ITS_WAY : null;
  const make = (kind: string): void => (kind === "sketch" ? store.getState().parts.newSketch() : void store.getState().parts.newFeature(kind));
  const latest = { known, held, make };
  /** The tool whose key was pressed while a change was on its way. The key comes right after Confirm, and a key that is dropped says nothing. */
  const early = useRef<string | null>(null);
  useEffect(() => {
    const kind = early.current;
    if (kind === null || held === ON_ITS_WAY) return;
    early.current = null;
    if (held === null) latest.make(kind);
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || !pageKey(e) || overlayOpen(document)) return;
      if (e.key === "?") {
        e.preventDefault();
        ui.setSheet(true);
        return;
      }
      const kind = !e.shiftKey ? undefined : Object.keys(TOOL_KEYS).find((k) => e.code === `Key${TOOL_KEYS[k]!.at(-1)!}`);
      if (kind === undefined || !latest.known.has(kind) || (latest.held !== null && latest.held !== ON_ITS_WAY)) return;
      e.preventDefault();
      if (latest.held !== null) {
        early.current = kind;
        return;
      }
      latest.make(kind);
    };
    // Whoever has gone on to something else no longer wants it.
    const forget = (): void => void (early.current = null);
    window.addEventListener("keydown", forget, true);
    window.addEventListener("pointerdown", forget, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", forget, true);
      window.removeEventListener("pointerdown", forget, true);
      window.removeEventListener("keydown", onKey);
    };
  });

  if (open === null) return null;

  const button = (kind: string) => {
    const why = held;
    const key = TOOL_KEYS[kind];
    const on = dialog?.kind === kind;
    return (
      <button
        key={kind}
        type="button"
        className="rw-part-tool"
        data-testid={`parts.tool.${kind}`}
        aria-pressed={on ? true : undefined}
        aria-disabled={why !== null && !on ? true : undefined}
        aria-description={why ?? undefined}
        onPointerEnter={() => ui.setWhy(on ? null : why)}
        onPointerLeave={() => ui.setWhy(null)}
        onFocus={() => ui.setWhy(on ? null : why)}
        onBlur={() => ui.setWhy(null)}
        title={why !== null ? undefined : `${known.get(kind) ?? kindLabel(kind)}${key === undefined ? "" : ` (${key})`}`}
        onClick={() => (why === null ? make(kind) : ui.setWhy(why))}
      >
        <Icon name={kindIcon(kind)} size={20} />
        {kindLabel(kind)}
      </button>
    );
  };
  const others = [...known.keys()].filter((k) => !PLACED.has(k));
  const later = LATER.slice(0, tight).flatMap((l) => l.kinds);
  const more: Tool = { id: "more", label: "More", icon: "more", kinds: [...GROUPS.flat().flatMap(kindsOf).filter((k) => later.includes(k)), ...others] };
  const layout: readonly (readonly Tool[])[] = tight > 0 ? [...GROUPS.map((g) => g.filter((t) => !later.includes(kindsOf(t)[0]!))), [more]] : [...GROUPS, others];
  const groups = layout.flatMap((group) => {
    const tools = group.flatMap((t) => {
      if (typeof t === "string") return known.has(t) ? [button(t)] : [];
      const has = t.kinds.filter((k) => known.has(k));
      if (has.length < 2) return has.map(button);
      const items = (taken?: (k: string) => void) => has.map((k): MenuEntry => ({ id: k, label: kindLabel(k), icon: <Icon name={kindIcon(k)} size={18} />, onSelect: () => (taken?.(k), make(k)) }));
      if (t.pair === true) {
        // The longer names have no room in a narrow row.
        const now = dialog !== null && has.includes(dialog.kind) ? dialog.kind : ((tight === 0 ? last[t.id] : undefined) ?? has[0]!);
        return [
          <span key={t.id} className="rw-part-tool-pair">
            {button(now)}
            {held === null && (
              <MenuButton testId={`parts.tool.${t.id}.more`} label={`Kinds of ${t.label.toLowerCase()}`} className="rw-part-tool-pair__more" items={items((k) => setLast({ ...last, [t.id]: k }))}>
                <Icon name="chevron-down" size={12} />
              </MenuButton>
            )}
          </span>,
        ];
      }
      const icon = <Icon name={t.id === "more" ? "more" : kindIcon(t.icon)} size={20} />;
      if (held !== null) {
        const on = dialog !== null && has.includes(dialog.kind);
        return [
          <button key={t.label} type="button" className="rw-part-tool" data-testid={`parts.tool.${t.id}`} aria-pressed={on ? true : undefined} aria-disabled={on ? undefined : true} title={held}>
            {icon}
            {t.label}
          </button>,
        ];
      }
      return [
        <MenuButton key={t.label} testId={`parts.tool.${t.id}`} label={t.label} className="rw-part-tool" items={items()}>
          {icon}
          <span className="rw-part-tool__menu">
            {t.label}
            <Icon name="chevron-down" size={12} />
          </span>
        </MenuButton>,
      ];
    });
    return tools.length === 0 ? [] : [tools];
  });
  const keys = <ShortcutSheet open={sheet} onClose={() => ui.setSheet(false)} />;
  if (drawing)
    return (
      <>
        <SketchToolbar store={store} ui={ui.sketch} />
        {keys}
      </>
    );
  return (
    <div ref={row} className="rw-toolbar rw-part-tools" data-tight={tight === 0 ? undefined : tight} role="toolbar" aria-label="Part tools" data-rw-region="viewport-toolbar" data-testid="parts.tools">
      {groups.map((tools, i) => (
        <div key={i} className="rw-part-tools__group">
          {i > 0 && <span className="rw-part-tools__sep" aria-hidden />}
          {tools}
        </div>
      ))}
      <div className="rw-part-tools__group">
        <button type="button" className="rw-part-tool" data-testid="parts.tool.measure" aria-pressed={measure} title="Measure (M)" onClick={() => ui.setMeasure(!measure)}>
          <Icon name="measure" size={20} />
          Measure
        </button>
        <button type="button" className="rw-part-tool rw-part-tool--small" data-testid="parts.tool.shortcuts" aria-label="Keyboard shortcuts" title="Keyboard shortcuts (?)" onClick={() => ui.setSheet(true)}>
          <Icon name="keyboard" size={20} />
          Keys
        </button>
      </div>
      {keys}
    </div>
  );
}

function ShortcutSheet({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <Modal open={open} onClose={onClose} title="Keyboard shortcuts" testId="parts.shortcuts" className="rw-shortcuts">
      <div className="rw-shortcuts__groups">
        {SHORTCUTS.map((g) => (
          <section key={g.group}>
            <h3>{g.group}</h3>
            <dl>
              {g.keys.map((k) => (
                <div key={k.keys + k.what} data-testid="parts.shortcut">
                  <dt>
                    <kbd>{k.keys}</kbd>
                  </dt>
                  <dd>{k.what}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Modal>
  );
}
