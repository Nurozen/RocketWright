/** The sidecars of this run keep their copies in a folder of the run, never in the developer's own user data. */
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export default function setup(): () => void {
  const dir = mkdtempSync(join(tmpdir(), "rw-user-data-"));
  process.env.RW_USER_DATA_DIR = dir;
  return () => rmSync(dir, { recursive: true, force: true });
}
