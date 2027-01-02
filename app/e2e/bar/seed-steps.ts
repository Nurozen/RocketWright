/**
 * The part of a surface's seed (`SurfaceSeed.parts`, `.steps`) that needs a
 * running session: the project's custom parts built before the window opens, and design
 * steps by a person and by an agent in the order the surface tells them.
 *
 * One sidecar makes every call, as the app would: a person's call carries
 * origin `ui` and an agent's origin `mcp` with a thread, which is what the
 * history shows as who made a step.
 */
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { schema } from "../../packages/contracts/src/index.ts";
import { META_LABEL, META_THREAD, SidecarClient } from "../../apps/server/src/sidecar/SidecarClient.ts";
import { META_ORIGIN, UI_THREAD } from "../../apps/server/src/project/ProjectHost.ts";
import { readWhole, restoreOps } from "./earlier.ts";
import { REPO_ROOT } from "./paths.ts";
import type { SeedAuthor, SeedStep, SurfaceSeed } from "./surfaces.ts";

/** The thread an agent's seeded steps belong to. */
export const SEED_THREAD = "seeded";
/** Longest wait for the project's parts to be built: a kernel takes seconds for each. */
const BUILD_TIMEOUT_MS = 300_000;

export function stepMeta(step: Pick<SeedStep, "author" | "label">): Record<string, string> {
  const who: Record<SeedAuthor, Record<string, string>> = {
    person: { [META_ORIGIN]: "ui", [META_THREAD]: UI_THREAD },
    agent: { [META_ORIGIN]: "mcp", [META_THREAD]: SEED_THREAD },
  };
  return { ...who[step.author], [META_LABEL]: step.label };
}

/** The stand-in's volumes are made up, so a step is not held to the one it expects of a kernel. */
export function stepArguments(step: SeedStep, standIn: boolean): Record<string, unknown> {
  const { expect } = step.arguments as { expect?: Record<string, unknown> };
  if (!standIn || expect === undefined) return step.arguments;
  const { volume_mm3: _, volume_within_pct: __, ...rest } = expect;
  return { ...step.arguments, expect: rest };
}

export interface SeededParts {
  /** The parts were made up by the tests' stand-in worker, not built. */
  standIn: boolean;
}

async function call<T>(sidecar: SidecarClient, name: string, args: Record<string, unknown>, meta: Record<string, string> = {}): Promise<T> {
  const r = await sidecar.callTool(name, args, meta);
  if (r.isError === true) throw new Error(`seed: ${name}: ${JSON.stringify(r.structuredContent ?? r.content)}`);
  return r.structuredContent as T;
}

/** Waits until no part of the project is still to be built and every shape is at hand; throws naming one that did not come out. */
async function partsBuilt(sidecar: SidecarClient): Promise<SeededParts> {
  const deadline = Date.now() + BUILD_TIMEOUT_MS;
  for (;;) {
    const { parts } = await call<schema.PartListOut>(sidecar, "part_list", {});
    const bad = parts.find((p) => !["current", "pending", "building"].includes(p.state));
    if (bad !== undefined) throw new Error(`seed: the part ${bad.id} is ${bad.state}: ${bad.state_message ?? "no message"}`);
    if (parts.every((p) => p.state === "current")) {
      // Current by the lock file is not yet built here: a question about its shape has it built.
      for (const p of parts) await call(sidecar, "part_measure", { part: p.id });
      const said = await Promise.all(parts.map((p) => call<schema.PartGetOut>(sidecar, "part_get", { part: p.id })));
      return { standIn: said.some((p) => (p.warnings ?? []).some((w) => w.includes("stand-in"))) };
    }
    if (Date.now() > deadline) throw new Error(`seed: ${parts.filter((p) => p.state !== "current").map((p) => p.id).join(", ")} still not built (is there a CAD worker? RW_CAD_WORKER)`);
    await new Promise((r) => setTimeout(r, 250));
  }
}

async function session<T>(dir: string, rw: string, use: (sidecar: SidecarClient) => Promise<T>): Promise<T> {
  const sidecar = new SidecarClient();
  await sidecar.start({ projectDir: dir, bin: rw, stderr: "ignore" });
  try {
    return await use(sidecar);
  } finally {
    await sidecar.stop();
  }
}

/** A part cut back has no numbers yet, and the session would record a step for finding them: they are found in a copy of the project. */
async function buildBefore(dir: string, rw: string): Promise<void> {
  const scratch = mkdtempSync(join(tmpdir(), "rw-seed-build-"));
  try {
    cpSync(dir, join(scratch, "p"), { recursive: true });
    await session(join(scratch, "p"), rw, partsBuilt);
    cpSync(join(scratch, "p/parts/parts.lock.toml"), join(dir, "parts/parts.lock.toml"));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

/** Makes a seed's steps, each by its author, and has its parts built. `made` is told what each step answered. */
export async function recordSeedSteps(seed: SurfaceSeed, dir: string, rw: string, made: (step: SeedStep, out: Record<string, unknown>) => void = () => undefined): Promise<SeededParts> {
  if (seed.parts !== true && (seed.steps ?? []).length === 0) return { standIn: false };
  const whole = seed.earlier === undefined ? null : readWhole(seed, join(REPO_ROOT, "fixtures"), rw);
  if (whole !== null) await buildBefore(dir, rw);
  return session(dir, rw, async (sidecar) => {
    const { standIn } = seed.parts === true ? await partsBuilt(sidecar) : { standIn: false };
    for (const told of seed.steps ?? []) {
      const { restore } = told;
      const step = restore === undefined || whole === null ? told : { ...told, arguments: { ...told.arguments, ops: restoreOps(whole, restore.features, restore.params) } };
      const out = await call<Record<string, unknown>>(sidecar, step.tool, stepArguments(step, standIn), stepMeta(step));
      // A refused edit is an ordinary answer, and a seed that lost a step would show another history.
      if (out["applied"] === false) throw new Error(`seed: "${step.label}" was refused: ${JSON.stringify(out["refused"])}`);
      made(told, out);
    }
    return seed.parts === true ? await partsBuilt(sidecar) : { standIn: false };
  });
}

/** What critics are told when the stand-in worker made the parts. */
export const STAND_IN_NOTE = [
  "## Known difference: the parts are placeholders",
  "",
  "This capture ran with the tests' stand-in for the part builder. Every custom part is drawn as a plain block with made-up numbers instead of its real shape. Do not fail the surface for the shape or the numbers of a part. Everything around it is judged as usual.",
].join("\n");
