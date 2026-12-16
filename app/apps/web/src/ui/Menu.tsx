/**
 * Menus anchored to a trigger or a pointer position, with submenus, flyout
 * panels, danger items, dividers and headings. Every list is `role="menu"`
 * (a panel `role="dialog"`), so the desktop app takes the agent pane out of
 * the way when one overlaps it.
 */
import { createContext, useContext, useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Icon } from "../shell/Icon.tsx";
import { OVERLAY_EVENTS, useAnchoredPosition, type Anchor, type PlacementAlign } from "./Popover.tsx";
import { tabbables, useDismiss, useFocusScope } from "./useDismiss.tsx";
import "./ui.css";

export interface MenuItem {
  kind?: "item";
  id: string;
  label: string;
  disabled?: boolean | undefined;
  /** Present (true or false) makes this a checkable item. */
  checked?: boolean | undefined;
  /** False keeps this row out of the check column of a list that has one (actions under a list of choices). */
  gutter?: false | undefined;
  /** Destructive action, drawn in the danger colour. */
  danger?: boolean | undefined;
  /** The name a screen reader announces, when the visible label is shorter. */
  accessibleName?: string | undefined;
  /** A small follow-up action to the row above, drawn compact and secondary. */
  quiet?: boolean | undefined;
  icon?: ReactNode;
  /** Right-aligned hint, such as a shortcut. */
  hint?: string | undefined;
  /** The item's own test id under the menu's (`<menu>.<testId>`); default `<menu>.item`. */
  testId?: string | undefined;
  onSelect?: (() => void) | undefined;
  /** Entries of a nested menu; the item then opens it instead of selecting. */
  submenu?: readonly MenuEntry[] | undefined;
  /**
   * A flyout of any content beside the item (R7.4 Quick export), opened as a
   * submenu is. Its controls keep their keys (Escape goes back to the item),
   * a press inside keeps the menu open, and `useMenuClose` inside it closes
   * the whole menu.
   */
  panel?: ReactNode | undefined;
  /** A selector for the region the panel stays inside, clear of what is around it (Quick export: the viewport, above its toolbar and the history strip); the window when absent or not on screen. */
  panelWithin?: string | undefined;
}

export interface MenuDivider {
  kind: "divider";
  id: string;
}

export interface MenuHeading {
  kind: "heading";
  id: string;
  label: string;
}

export type MenuEntry = MenuItem | MenuDivider | MenuHeading;

const isItem = (e: MenuEntry): e is MenuItem => e.kind === undefined || e.kind === "item";

/** The item opens a submenu or a panel instead of selecting. */
const opensFlyout = (e: MenuItem): boolean => e.submenu !== undefined || e.panel !== undefined;

const enabledItems = (list: HTMLElement): HTMLElement[] => [...list.querySelectorAll<HTMLElement>(":scope > li > button:not(:disabled)")];

function moveFocus(list: HTMLElement, to: "next" | "prev" | "first" | "last"): void {
  const items = enabledItems(list);
  if (items.length === 0) return;
  const at = items.indexOf(document.activeElement as HTMLElement);
  const index = to === "first" ? 0 : to === "last" ? items.length - 1 : to === "next" ? (at + 1) % items.length : at <= 0 ? items.length - 1 : at - 1;
  items[index]?.focus();
}

interface MenuListProps {
  entries: readonly MenuEntry[];
  label: string;
  testId?: string | undefined;
  listRef: RefObject<HTMLUListElement | null>;
  /** Closes the whole menu. */
  close: () => void;
  /** Closes just this submenu; absent on the root list. */
  back?: (() => void) | undefined;
}

function MenuList({ entries, label, testId, listRef, close, back }: MenuListProps) {
  const [sub, setSub] = useState<{ id: string; focus: boolean } | null>(null);
  const checkable = entries.some((e) => isItem(e) && e.checked !== undefined);
  const onKeyDown = (e: ReactKeyboardEvent<HTMLUListElement>): void => {
    if (e.defaultPrevented) return; // a submenu inside this list already handled it
    const list = e.currentTarget;
    const move = ({ ArrowDown: "next", ArrowUp: "prev", Home: "first", End: "last" } as const)[e.key as "ArrowDown"];
    if (move !== undefined) {
      e.preventDefault();
      moveFocus(list, move);
    } else if (e.key === "ArrowRight") {
      const id = (e.target as HTMLElement).closest("[data-item]")?.getAttribute("data-item");
      if (entries.some((en) => isItem(en) && en.id === id && opensFlyout(en))) {
        e.preventDefault();
        setSub({ id: id as string, focus: true });
      }
    } else if ((e.key === "ArrowLeft" || e.key === "Escape") && back !== undefined) {
      e.preventDefault();
      back();
    } else if (e.key === "Tab") {
      e.preventDefault();
      close();
    }
  };
  return (
    <ul ref={listRef} className="rw-ui-menu rw-list" role="menu" aria-label={label} tabIndex={-1} data-testid={testId === undefined ? undefined : `${testId}.list`} onKeyDown={onKeyDown}>
      {entries.map((entry) => {
        if (entry.kind === "divider") return <li key={entry.id} role="separator" className="rw-ui-menu__divider" />;
        if (entry.kind === "heading") {
          return (
            <li key={entry.id} role="none" className="rw-ui-menu__heading">
              {entry.label}
            </li>
          );
        }
        const open = sub?.id === entry.id;
        const flyout = opensFlyout(entry);
        const nested = flyout && entry.disabled !== true;
        return (
          <li key={entry.id} role="none" onMouseEnter={() => setSub(nested ? { id: entry.id, focus: false } : null)}>
            <button
              type="button"
              role={entry.checked === undefined ? "menuitem" : "menuitemcheckbox"}
              aria-checked={entry.checked}
              aria-haspopup={entry.submenu !== undefined ? "menu" : entry.panel !== undefined ? "dialog" : undefined}
              aria-expanded={flyout ? open : undefined}
              aria-label={entry.accessibleName}
              disabled={entry.disabled}
              data-danger={entry.danger === true ? "true" : undefined}
              data-quiet={entry.quiet === true ? "true" : undefined}
              data-testid={testId === undefined ? undefined : `${testId}.${entry.testId ?? "item"}`}
              data-item={entry.id}
              onClick={() => {
                if (flyout) {
                  setSub(open ? null : { id: entry.id, focus: false });
                  return;
                }
                close();
                entry.onSelect?.();
              }}
            >
              {checkable && entry.gutter !== false && (
                <span className="rw-ui-menu__check" aria-hidden>
                  {entry.checked === true ? <Icon name="check" size={16} /> : null}
                </span>
              )}
              {entry.icon !== undefined && (
                <span className="rw-ui-menu__icon" aria-hidden>
                  {entry.icon}
                </span>
              )}
              <span className="rw-ui-menu__label" title={entry.label}>
                {entry.label}
              </span>
              {entry.hint !== undefined && <span className="rw-ui-menu__hint">{entry.hint}</span>}
              {flyout && <Icon name="chevron-right" size={16} className="rw-ui-menu__more" />}
            </button>
            {open && nested && entry.submenu === undefined && (
              <MenuPanel
                content={entry.panel}
                within={entry.panelWithin}
                label={entry.label}
                testId={testId === undefined ? undefined : `${testId}.${entry.id}`}
                focus={sub.focus}
                close={close}
                back={(trigger) => {
                  setSub(null);
                  trigger?.focus();
                }}
              />
            )}
            {open && nested && entry.submenu !== undefined && (
              <Submenu
                entries={entry.submenu as readonly MenuEntry[]}
                label={entry.label}
                testId={testId === undefined ? undefined : `${testId}.${entry.id}`}
                focus={sub.focus}
                close={close}
                back={(trigger) => {
                  setSub(null);
                  trigger?.focus();
                }}
              />
            )}
          </li>
        );
      })}
    </ul>
  );
}

function Submenu({ entries, label, testId, focus, close, back }: { entries: readonly MenuEntry[]; label: string; testId: string | undefined; focus: boolean; close: () => void; back: (trigger: HTMLElement | null) => void }) {
  const listRef = useRef<HTMLUListElement>(null);
  const trigger = (): HTMLElement | null => listRef.current?.previousElementSibling as HTMLElement | null;
  useAnchoredPosition(listRef, trigger, { side: "right", gap: 2, margin: 8 });
  useEffect(() => {
    if (focus && listRef.current !== null) moveFocus(listRef.current, "first");
  }, [focus]);
  return <MenuList entries={entries} label={label} testId={testId} listRef={listRef} close={close} back={() => back(trigger())} />;
}

const MenuClose = createContext<() => void>(() => undefined);

/** Inside a menu panel: closes the whole menu (after the panel's own action). */
export function useMenuClose(): () => void {
  return useContext(MenuClose);
}

const isEditable = (t: EventTarget | null): boolean => t instanceof HTMLElement && (t.isContentEditable || t.closest("input, textarea, select") !== null);

function MenuPanel({ content, within, label, testId, focus, close, back }: { content: MenuItem["panel"]; within: string | undefined; label: string; testId: string | undefined; focus: boolean; close: () => void; back: (trigger: HTMLElement | null) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const trigger = (): HTMLElement | null => ref.current?.previousElementSibling as HTMLElement | null;
  // Beside the whole list, top to top (mockup 10): a panel is taller than a submenu, and hung from its item it would run off the window.
  const list = (): HTMLElement | null => ref.current?.parentElement?.closest<HTMLElement>('[role="menu"]') ?? trigger();
  useAnchoredPosition(ref, list, { side: "right", gap: 2, margin: 8, within: within === undefined ? undefined : () => document.querySelector(within) });
  useEffect(() => {
    const el = ref.current;
    if (focus && el !== null) (tabbables(el)[0] ?? el).focus();
  }, [focus]);
  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>): void => {
    // The panel's controls own their keys; the list around it must not move focus or close on them.
    e.stopPropagation();
    if (e.key === "Escape" || (e.key === "ArrowLeft" && !isEditable(e.target))) {
      e.preventDefault();
      back(trigger());
    }
  };
  return (
    <div ref={ref} className="rw-ui-menu-panel" role="dialog" aria-label={label} tabIndex={-1} data-testid={testId === undefined ? undefined : `${testId}.panel`} onKeyDown={onKeyDown}>
      <MenuClose.Provider value={close}>{content}</MenuClose.Provider>
    </div>
  );
}

export interface MenuProps {
  open: boolean;
  /** The trigger element, or a pointer position for a context menu. */
  anchor: Anchor | null;
  onClose: () => void;
  items: readonly MenuEntry[];
  /** Accessible name of the menu. */
  label: string;
  align?: PlacementAlign | undefined;
  testId?: string | undefined;
}

function MenuSurface({ anchor, onClose, items, label, align, testId }: Omit<MenuProps, "open">) {
  const listRef = useRef<HTMLUListElement>(null);
  useDismiss({ open: true, surfaceRef: listRef, onDismiss: onClose, ignore: () => (anchor instanceof HTMLElement ? [anchor] : []) });
  useFocusScope(true, listRef);
  useAnchoredPosition(listRef, () => anchor, { side: "bottom", align });
  return createPortal(
    <div className="rw-ui-menu-root" {...OVERLAY_EVENTS}>
      <MenuList entries={items} label={label} testId={testId} listRef={listRef} close={onClose} />
    </div>,
    document.body,
  );
}

export function Menu({ open, ...rest }: MenuProps) {
  return open ? <MenuSurface {...rest} /> : null;
}

/** A button that opens a menu below it; closes on a pick, Escape, or an outside press. */
export function MenuButton({
  testId,
  label,
  className = "rw-button",
  items,
  children,
  align = "left",
}: {
  testId: string;
  label: string;
  className?: string;
  items: readonly MenuEntry[];
  children: ReactNode;
  align?: "left" | "right";
}) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  return (
    <div className="rw-menu-button">
      <button ref={button} type="button" className={className} data-testid={testId} aria-label={label} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {children}
      </button>
      <Menu open={open} anchor={button.current} onClose={() => setOpen(false)} items={items} label={label} align={align === "right" ? "end" : "start"} testId={testId} />
    </div>
  );
}
