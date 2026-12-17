/** Workspace column (concepts.md §2 layout): optional local tabs above the page content. */
import { useLayoutEffect, useRef, type ReactNode } from "react";

export interface LocalTab {
  id: string;
  label: string;
}

export interface WorkspaceProps {
  localTabs?: readonly LocalTab[];
  activeLocalTab?: string | null;
  onLocalTabChange?: (id: string) => void;
  children?: ReactNode;
}

/** The scroll that shows all of `tab` in `row` (px), or the current one when it is in view already. */
export function scrollToShow(row: { scrollLeft: number; clientWidth: number }, tab: { offsetLeft: number; offsetWidth: number }, pad = 0): number {
  const left = tab.offsetLeft - pad;
  const right = tab.offsetLeft + tab.offsetWidth + pad;
  if (left < row.scrollLeft) return Math.max(0, left);
  if (right > row.scrollLeft + row.clientWidth) return right - row.clientWidth;
  return row.scrollLeft;
}

export function Workspace({ localTabs, activeLocalTab, onLocalTabChange, children }: WorkspaceProps) {
  const row = useRef<HTMLElement>(null);
  // A row too narrow for its tabs scrolls (shell.css); the active one stays in view, whatever the width.
  useLayoutEffect(() => {
    const nav = row.current;
    if (nav === null) return;
    const show = () => {
      const tab = nav.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]');
      if (tab === null || nav.scrollWidth <= nav.clientWidth) return;
      // Measured from the row's own edge: `offsetLeft` counts from the row only when it is positioned.
      const at = { offsetLeft: tab.getBoundingClientRect().left - nav.getBoundingClientRect().left + nav.scrollLeft, offsetWidth: tab.offsetWidth };
      const to = scrollToShow(nav, at, 8);
      if (to !== nav.scrollLeft) nav.scrollLeft = to;
    };
    show();
    const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(show);
    ro?.observe(nav);
    return () => ro?.disconnect();
  }, [activeLocalTab, localTabs]);
  return (
    <main className="rw-workspace" data-rw-region="workspace" data-testid="workspace">
      {localTabs && localTabs.length > 0 && (
        <nav ref={row} className="rw-local-tabs" data-rw-region="local-tabs" role="tablist" aria-label="Page">
          {localTabs.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              className="rw-tab rw-tab--local"
              data-testid="workspace.local-tab"
              aria-selected={t.id === activeLocalTab}
              onClick={() => onLocalTabChange?.(t.id)}
            >
              {t.label}
            </button>
          ))}
        </nav>
      )}
      <div className="rw-workspace__body">{children}</div>
    </main>
  );
}
