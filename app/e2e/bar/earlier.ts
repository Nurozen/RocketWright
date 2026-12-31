/**
 * A surface's custom part as it was before its later features, and those
 * features made again as steps (`SurfaceSeed.earlier`, `SeedStep.restore`): the
 * design history of the capture is then the session's own, and the part comes
 * out as the fixture has it. Nothing of the fixture is written twice.
 */
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { duplicateOps, idNumber } from "../../apps/web/src/pages/parts/duplicate.ts";
import type { schema } from "../../packages/contracts/src/index.ts";
import type { SurfaceSeed } from "./surfaces.ts";

type Op = Record<string, unknown>;

/** A part document's text without what comes after the feature `upTo`, and without the named parameters. */
export function cutBack(text: string, upTo: string, params: readonly string[]): string {
  const [head = "", ...features] = text.split(/^(?=\[\[features\]\]$)/m);
  const nameOf = (block: string): string | undefined => /^name = "(.*)"$/m.exec(block)?.[1];
  const last = features.findIndex((f) => nameOf(f) === upTo);
  if (last < 0) throw new Error(`the part has no feature ${upTo}`);
  const next = /^id = "(.*)"$/m.exec(features[last + 1] ?? "")?.[1];
  const id = next === undefined ? null : idNumber(next);
  if (id === null) throw new Error(`nothing comes after ${upTo}`);
  const kept = head
    .split(/^(?=\[)/m)
    .filter((table) => !params.some((p) => table.startsWith(`[params.${p}]`)))
    .join("");
  // Ids go on from here, so what is made again gets the ids it has.
  return (kept.replace(/^next_id = \d+$/m, `next_id = ${id}`) + features.slice(0, last + 1).join("")).trimEnd() + "\n";
}

/** The ops that make the named features, and the named parameters before them, as `part` has them. */
export function restoreOps(part: Pick<schema.PartGetOut, "name" | "description" | "params" | "features" | "appearances">, features: readonly string[], params: readonly string[] = []): Op[] {
  const made = duplicateOps(part, part.name);
  if (!made.ok) throw new Error(`${part.name}: ${made.reason}`);
  const ids = features.map((name) => {
    const f = part.features.find((x) => x.name === name);
    if (f === undefined) throw new Error(`${part.name} has no feature ${name}`);
    return f.id;
  });
  const ops = made.ops.filter((o) => (o["op"] === "set_param" && params.includes(String(o["name"]))) || (o["op"] === "add_feature" && features.includes(String(o["name"]))) || (o["op"] === "edit_sketch" && ids.includes(String(o["feature"]))));
  if (ops.length < features.length + params.length) throw new Error(`${part.name}: not everything of ${[...features, ...params].join(", ")} is in it`);
  return ops;
}

/** Cuts the project in `dir` back, as the seed says. */
export function writeEarlier(seed: SurfaceSeed, dir: string): void {
  if (seed.earlier === undefined) return;
  const path = join(dir, "parts", `${seed.earlier.part}.part.toml`);
  const later = (seed.steps ?? []).flatMap((s) => s.restore?.params ?? []);
  writeFileSync(path, cutBack(readFileSync(path, "utf8"), seed.earlier.upTo, later));
}

/** The seed's part as its fixture has it, read by a session on a copy of the fixture. */
export function readWhole(seed: SurfaceSeed, fixtures: string, rw: string): schema.PartGetOut {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rw-seed-whole-")));
  try {
    cpSync(join(fixtures, seed.fixture), dir, { recursive: true });
    return JSON.parse(execFileSync(rw, ["-C", dir, "call", "part_get", JSON.stringify({ part: seed.earlier!.part })], { encoding: "utf8", maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "pipe"] })) as schema.PartGetOut;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
