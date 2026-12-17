/**
 * `s-fab-result` (mockup 09): the `s-fab-files` export written. Choose
 * folder… answers into the hidden save folder (`RW_BAR_SAVE_DIR`, the
 * desktop's `--hidden-save-dir`), and the capture fails unless every Written
 * row names a file there with the bytes the row reports, and nothing else
 * was written.
 */
import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { settle, waitFor, type DriveContext } from "../hooks.ts";
import { bodyAndChildren, readFab, thumbsSettled } from "./fabricate.ts";

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const saves = process.env["RW_BAR_SAVE_DIR"];
  if (saves === undefined || saves === "") throw new Error("capture: RW_BAR_SAVE_DIR is not set; the export has nowhere to land");
  const before = await bodyAndChildren(ctx);
  const { page } = ctx;
  const clicked = await page.evaluate(() => {
    const b = document.querySelector<HTMLButtonElement>('[data-testid="fabricate.export"]');
    if (b === null || b.disabled) return false;
    b.click();
    return true;
  }, null);
  if (!clicked) throw new Error("capture: Choose folder… is not there to press");
  await waitFor(page, "the export result", () => document.querySelector('[data-testid="fabricate.result"][data-state="written"]') !== null && document.querySelector('[data-testid="fabricate.files"][data-state="written"]') !== null, null, {
    diag: () => ({ page: document.querySelector<HTMLElement>('[data-testid="fabricate-page"]')?.dataset["state"], banner: document.querySelector('[data-testid="project-actions.error"]')?.textContent }),
  });
  const after = await page.evaluate(readFab, null);
  const folder = await page.evaluate(() => document.querySelector<HTMLElement>('[data-testid="fabricate.result.folder"]')?.dataset["path"] ?? "", null);

  // The written rows are the dry run's, and each is on disk, byte for byte.
  if (after.rows.length !== before.rows.length) throw new Error(`capture: ${after.rows.length} Written rows, but the dry run listed ${before.rows.length}`);
  const problems: string[] = [];
  for (const [i, row] of after.rows.entries()) {
    if (row.status !== "written") problems.push(`${row.file} reads ${row.status}`);
    if (row.file !== before.rows[i]?.file) problems.push(`row ${i + 1} is ${row.file}, the dry run said ${before.rows[i]?.file}`);
    let size: number | null = null;
    try {
      size = statSync(join(saves, row.file)).size;
    } catch {
      problems.push(`${row.file} is not in the save folder`);
    }
    if (size !== null && size !== row.bytes) problems.push(`${row.file} is ${size} bytes on disk, the row says ${row.bytes}`);
  }
  const onDisk = readdirSync(saves).filter((n) => !n.startsWith(".")).sort();
  const listed = after.rows.map((r) => r.file).sort();
  if (onDisk.join() !== listed.join()) problems.push(`the save folder holds ${onDisk.join(", ")}; the rows list ${listed.join(", ")}`);
  if (folder.replace(/\/+$/, "") !== saves.replace(/\/+$/, "")) problems.push(`the page names ${folder} as the destination, not ${saves}`);
  if (problems.length > 0) throw new Error(`capture: the result does not match the files written: ${problems.join("; ")}`);
  // The Written rows reuse the dry run's pictures: no second preview call.
  const thumbs = await thumbsSettled(page);
  await settle(page);
  return { state: { before, after, folder, files: onDisk }, thumbs };
}
