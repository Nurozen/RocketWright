/**
 * A folder's path on one line, as much of it as fits: the whole path while
 * it fits, else its last names after an ellipsis, dropping names from the
 * front only. The host gives the whole path as the tooltip and to screen
 * readers; this label is for the eye (`aria-hidden`).
 */
import { useLayoutEffect, useRef, useState } from "react";
import { folderDepth, folderLabel } from "./model.ts";

/** How many of the path's last names fit in `width` px, measured in the label's own font; at least one. */
function namesThatFit(label: HTMLElement, folder: string, width: number): number {
  const depth = folderDepth(folder);
  const probe = document.createElement("span");
  const style = getComputedStyle(label);
  probe.style.cssText = "position:absolute;left:-10000px;top:0;visibility:hidden;white-space:nowrap";
  probe.style.font = style.font;
  probe.style.letterSpacing = style.letterSpacing;
  document.body.append(probe);
  try {
    for (let keep = depth; keep > 1; keep--) {
      probe.textContent = folderLabel(folder, keep);
      if (probe.getBoundingClientRect().width <= width + 0.5) return keep;
    }
    return 1;
  } finally {
    probe.remove();
  }
}

export function FolderPath({ folder, className }: { folder: string; className?: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  const [keep, setKeep] = useState(() => folderDepth(folder));
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null) return;
    const fit = () => setKeep(namesThatFit(el, folder, el.clientWidth));
    fit();
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(fit);
    watch.observe(el);
    return () => watch.disconnect();
  }, [folder]);
  return (
    <span ref={ref} className={className} aria-hidden="true" data-testid="folder-path" data-keep={keep}>
      {folderLabel(folder, keep)}
    </span>
  );
}
