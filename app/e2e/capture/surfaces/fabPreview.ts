/**
 * What the Fabricate preview drives share (`s-fab-bed`, `s-fab-step`,
 * `s-fab-outline`, `s-fab-warning`; step 7.8): choosing a placement,
 * switching the centre to its 3D preview or outline, and waiting for the
 * drawing of the request as it stands. The page's own `data-*` and its
 * read-only probe (`window.__rwFabPreview`) are the only things read.
 *
 * Every check throws: a capture that did not reach its state must fail.
 */
import type { PageLike } from "../../regions.ts";
import { waitFor } from "../hooks.ts";

type Box = { min: number[]; max: number[] };

declare global {
  interface Window {
    /** The 3D preview's read-only probe (`apps/web/src/pages/fabricate/PartPreview.tsx`). */
    __rwFabPreview?: {
      bounds(): Record<string, Box>;
      dryBounds(): Record<string, Box>;
      timing(): { changeMs: number | null; previewMs: number | null; previewBytes: number | null };
    };
  }
}

/** Chooses a placement in the panel's select, as a person picks an option. */
export async function choosePlacement(page: PageLike, placement: "print" | "design"): Promise<void> {
  const ok = await page.evaluate((want: string) => {
    const sel = document.querySelector<HTMLSelectElement>('[data-testid="fabricate.placement"]');
    if (sel === null) return false;
    if (sel.value !== want) {
      // React reads the native value setter's change, not a bare assignment.
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(sel, want);
      sel.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return true;
  }, placement);
  if (!ok) throw new Error("capture: no Placement select in the panel");
  await waitFor(page, `Placement ${placement}`, (want: string) => document.querySelector<HTMLElement>('[data-testid="fabricate.placement"]')?.dataset["value"] === want, placement);
}

/** Presses the centre's second view button (3D preview, or Outline for DXF and SVG). */
export async function showPreview(page: PageLike, kind: "preview" | "outline"): Promise<void> {
  const id = `fabricate.view.${kind}`;
  const ok = await page.evaluate((testId: string) => {
    const b = document.querySelector<HTMLButtonElement>(`[data-testid="${testId}"]`);
    if (b === null) return false;
    if (b.getAttribute("aria-pressed") !== "true") b.click();
    return true;
  }, id);
  if (!ok) throw new Error(`capture: no ${id} button`);
  await waitFor(page, `the ${kind} view`, (want: string) => document.querySelector<HTMLElement>('[data-testid="fabricate-page"]')?.dataset["view"] === want, kind);
}

export interface PreviewRead {
  state: string;
  placement: string;
  bed: string;
  solids: number;
  backend: string;
  caption: string;
  changeMs: number | null;
  previewMs: number | null;
  previewBytes: number | null;
  dimensions: string[];
  /** Largest gap (mm) between a drawn solid's bounds and the dry run's, per solid. */
  boundsGap: Record<string, number>;
}

/** Waits for the 3D preview of the current request to be drawn, then reads it. `placement` is what the drawing must be in. */
export async function previewReady(page: PageLike, placement: "print" | "design", timeoutMs = 120_000): Promise<PreviewRead> {
  await waitFor(
    page,
    `the 3D preview drawn in ${placement} placement`,
    (want: string) => {
      const el = document.querySelector<HTMLElement>('[data-testid="fabricate.preview"]');
      return el?.dataset["state"] === "ready" && el.dataset["placement"] === want;
    },
    placement,
    {
      timeoutMs,
      diag: () => {
        const el = document.querySelector<HTMLElement>('[data-testid="fabricate.preview"]');
        return { state: el?.dataset["state"], placement: el?.dataset["placement"], backend: el?.dataset["backend"], text: el?.textContent };
      },
    },
  );
  const read = await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>('[data-testid="fabricate.preview"]')!;
    const probe = window.__rwFabPreview;
    const drawn = probe?.bounds() ?? {};
    const dry = probe?.dryBounds() ?? {};
    const boundsGap: Record<string, number> = {};
    for (const [name, b] of Object.entries(drawn)) {
      const d = dry[name];
      if (d === undefined) continue;
      let gap = 0;
      for (let k = 0; k < 3; k++) gap = Math.max(gap, Math.abs(b.min[k]! - d.min[k]!), Math.abs(b.max[k]! - d.max[k]!));
      boundsGap[name] = gap;
    }
    const t = probe?.timing();
    return {
      state: el.dataset["state"] ?? "",
      placement: el.dataset["placement"] ?? "",
      bed: el.dataset["bed"] ?? "",
      solids: Number(el.dataset["solids"]),
      backend: el.dataset["backend"] ?? "",
      caption: document.querySelector('[data-testid="fabricate.preview.caption"]')?.textContent?.trim() ?? "",
      changeMs: t?.changeMs ?? null,
      previewMs: t?.previewMs ?? null,
      previewBytes: t?.previewBytes ?? null,
      dimensions: [...document.querySelectorAll('[data-testid="fabricate.preview.dimension"]')].map((e) => e.textContent?.trim() ?? ""),
      boundsGap,
    };
  }, null);
  // The drawn solids are the dry run's: their f32 bounds within a micrometre of its millimetres.
  const off = Object.entries(read.boundsGap).filter(([, g]) => !(g <= 1e-3));
  if (off.length > 0) throw new Error(`capture: the preview's solids are not where the dry run puts them: ${off.map(([n, g]) => `${n} ${g} mm`).join(", ")}`);
  if (Object.keys(read.boundsGap).length === 0) throw new Error("capture: the preview drew no solid the dry run names");
  return read;
}

/** Waits for the 1:1 outline of the current request, then reads its layers. */
export async function outlineReady(page: PageLike): Promise<{ layers: string[]; paths: Record<string, number>; changeMs: number | null; previewMs: number | null; scale: string }> {
  await waitFor(page, "the 1:1 outline", () => document.querySelector<HTMLElement>('[data-testid="fabricate.outline"]')?.dataset["state"] === "ready", null, {
    timeoutMs: 120_000,
    diag: () => ({ state: document.querySelector<HTMLElement>('[data-testid="fabricate.outline"]')?.dataset["state"], text: document.querySelector('[data-testid="fabricate.outline"]')?.textContent }),
  });
  return page.evaluate(() => {
    const el = document.querySelector<HTMLElement>('[data-testid="fabricate.outline"]')!;
    const paths: Record<string, number> = {};
    for (const p of document.querySelectorAll<SVGPathElement>('[data-testid="fabricate.outline.path"]')) {
      const l = p.dataset["layer"] ?? "";
      paths[l] = (paths[l] ?? 0) + 1;
    }
    const num = (v: string | undefined) => (v === undefined ? null : Number(v));
    return {
      layers: [...document.querySelectorAll('[data-testid="fabricate.outline.layers"] [data-layer]')].map((e) => e.textContent?.trim() ?? ""),
      paths,
      changeMs: num(el.dataset["changeMs"]),
      previewMs: num(el.dataset["previewMs"]),
      scale: el.dataset["scale"] ?? "",
    };
  }, null);
}
