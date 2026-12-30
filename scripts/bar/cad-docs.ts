/**
 * Runs the worked examples of `docs/agents` that call a part tool, as part of
 * `make docs-check` (`cargo xtask docs-check` runs the `rw` blocks). An example
 * is a fenced block opened with ```json <tool>``` that holds the arguments of
 * one call; ```json <tool> refused``` is one the product must turn down. They
 * run in order, one project for each file, on a copy of night-launch.
 *
 * The numbers of an example are its `expect`, so a wrong one is a refused call.
 * Only a CAD worker with a kernel can say so. Without one each example is still
 * read as far as the product reads it, and counted as skipped.
 *
 *   node scripts/bar/cad-docs.ts [--rw <bin>] [<file.md> ...]
 */
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { basename, join } from "node:path";
import { REPO_ROOT } from "../../app/e2e/bar/paths.ts";
import { makeProject, workerHere, type Worker } from "../fixtures/night-launch-parts.ts";
import { errorCode, replyText, RwMcp, type Json, type ToolReply } from "./cad-mcp.ts";

const DOCS = join(REPO_ROOT, "docs/agents");

export interface Example {
  file: string;
  line: number;
  tool: string;
  refused: boolean;
  text: string;
}

export function examples(file: string, markdown: string): Example[] {
  const found: Example[] = [];
  const lines = markdown.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const open = /^```json (part_[a-z]+)( refused)?$/.exec(lines[i]!);
    if (!open) continue;
    const end = lines.indexOf("```", i);
    if (end < 0) throw new Error(`${file}:${i + 1}: the block has no end`);
    found.push({ file, line: i + 1, tool: open[1]!, refused: open[2] !== undefined, text: lines.slice(i + 1, end).join("\n") });
    i = end;
  }
  return found;
}

/** What is wrong with a reply, if anything. `skipped` when only a worker with a kernel could tell. */
export function verdict(e: Pick<Example, "refused">, worker: Worker, reply: ToolReply): { problem?: string; skipped?: true } {
  const refused = reply.structuredContent?.["refused"] !== undefined; // A dry run is not applied either.
  const said = String(reply.structuredContent?.["summary"] ?? replyText(reply));
  if (worker === "kernel") {
    if (reply.isError) return { problem: said };
    if (refused !== e.refused) return { problem: refused ? said : "it was to be refused and was not" };
    return {};
  }
  const code = errorCode(reply);
  // An op the product cannot read is refused before anything is built. The parts of earlier examples are not there.
  if (refused && !e.refused && (reply.structuredContent?.["refused"] as { reason?: string } | undefined)?.reason === "op") return { problem: said };
  if (code === "invalid_input") return { problem: said };
  return { skipped: true };
}

async function runFile(rw: string, worker: Worker, list: readonly Example[], dir: string): Promise<{ ran: number; skipped: number; problems: string[] }> {
  const project = join(dir, basename(list[0]!.file, ".md"));
  makeProject(project);
  const server = await RwMcp.start(rw, project);
  const out = { ran: 0, skipped: 0, problems: [] as string[] };
  try {
    for (const e of list) {
      const where = `${e.file}:${e.line}`;
      let args: Json;
      try {
        args = JSON.parse(e.text) as Json;
      } catch (err) {
        out.problems.push(`${where}: not JSON: ${String(err)}`);
        continue;
      }
      // The stand-in makes numbers up and finds no edge by a point; it is good for no more than no worker.
      const v = verdict(e, worker, await server.call(e.tool, worker === "kernel" ? args : { ...args, dry_run: true }));
      if (v.problem !== undefined) out.problems.push(`${where}: ${v.problem}`);
      else if (v.skipped) out.skipped++;
      else out.ran++;
    }
  } finally {
    await server.close();
  }
  return out;
}

async function main(argv: readonly string[]): Promise<number> {
  const at = argv.indexOf("--rw");
  const rw = at >= 0 ? argv[at + 1] : process.env["RW_SIDECAR_BIN"];
  if (!rw) {
    console.error("cad-docs: needs --rw <rocketwright> or RW_SIDECAR_BIN");
    return 2;
  }
  const given = argv.filter((a, i) => a.endsWith(".md") && i !== at + 1);
  const files = given.length ? given : readdirSync(DOCS).filter((f) => f.endsWith(".md")).sort().map((f) => join(DOCS, f));
  const lists = files.map((f) => examples(f.replace(`${REPO_ROOT}/`, ""), readFileSync(f, "utf8"))).filter((l) => l.length);
  const dir = mkdtempSync("/tmp/rw-cad-docs-");
  const total = { ran: 0, skipped: 0, problems: [] as string[] };
  let worker: Worker;
  try {
    makeProject(join(dir, "probe"));
    worker = workerHere(rw, join(dir, "probe"));
    for (const l of lists) {
      const r = await runFile(rw, worker, l, dir);
      total.ran += r.ran;
      total.skipped += r.skipped;
      total.problems.push(...r.problems);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  for (const p of total.problems) console.error(`cad-docs: ${p}`);
  const why = worker === "kernel" ? "" : " (no CAD worker with a kernel: read, not built)";
  console.log(`cad-docs: ${total.ran} CAD examples ran, ${total.skipped} skipped${why}, ${total.problems.length} wrong`);
  return total.problems.length ? 1 : 0;
}

if (import.meta.main) process.exitCode = await main(process.argv.slice(2));
