/**
 * The part of the Model Context Protocol the CAD bar needs: newline-delimited
 * JSON-RPC over a child's stdio, as `rocketwright mcp` speaks it. Written out
 * here so that the bar runs with Node alone; the repository has no MCP client.
 */
import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { createInterface } from "node:readline";

export type Json = Record<string, unknown>;

export interface ToolReply {
  content?: unknown[];
  structuredContent?: Json;
  isError?: boolean;
  _meta?: Json;
}

export interface ToolInfo {
  name: string;
  annotations?: { readOnlyHint?: boolean; openWorldHint?: boolean };
  _meta?: Json;
  [k: string]: unknown;
}

export interface ToolServer {
  /** The whole `tools/list` result. */
  tools(): Promise<ToolInfo[]>;
  call(name: string, args: Json, meta?: Json): Promise<ToolReply>;
}

/** One `rocketwright mcp`, started here and stopped by `close`. */
export class RwMcp implements ToolServer {
  private readonly child: ChildProcessWithoutNullStreams;
  private readonly waiting = new Map<number, { ok: (v: Json) => void; no: (e: Error) => void }>();
  private next = 1;
  private stderr = "";
  private gone: Error | undefined;
  /** What the server said of itself: its instructions go to the agent as they are. */
  info: Json = {};

  private constructor(bin: string, args: readonly string[], env: NodeJS.ProcessEnv) {
    this.child = spawn(bin, args, { stdio: ["pipe", "pipe", "pipe"], env });
    this.child.stderr.on("data", (d: Buffer) => (this.stderr = (this.stderr + d.toString()).slice(-4000)));
    createInterface({ input: this.child.stdout }).on("line", (line) => this.take(line));
    const fail = (why: string): void => {
      this.gone = new Error(`rocketwright mcp ${why}: ${this.stderr.trim()}`);
      for (const w of this.waiting.values()) w.no(this.gone);
      this.waiting.clear();
    };
    this.child.on("error", (e) => fail(String(e)));
    this.child.on("close", (code) => fail(`ended (${String(code)})`));
    // A write after the child is gone would otherwise be an unhandled event; `close` reports it.
    this.child.stdin.on("error", () => undefined);
  }

  static async start(bin: string, project: string, env: NodeJS.ProcessEnv = process.env): Promise<RwMcp> {
    const peer = new RwMcp(bin, ["mcp", "--project", project], env);
    peer.info = await peer.ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "rocketwright-cad-bar", version: "1" } });
    peer.send({ jsonrpc: "2.0", method: "notifications/initialized" });
    return peer;
  }

  private send(message: Json): void {
    this.child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  private take(line: string): void {
    let m: Json;
    try {
      m = JSON.parse(line) as Json;
    } catch {
      return;
    }
    const w = typeof m["id"] === "number" ? this.waiting.get(m["id"]) : undefined;
    if (!w) return;
    this.waiting.delete(m["id"] as number);
    if (m["error"]) w.no(new Error(String((m["error"] as Json)["message"])));
    else w.ok((m["result"] ?? {}) as Json);
  }

  private ask(method: string, params: Json): Promise<Json> {
    if (this.gone) return Promise.reject(this.gone);
    const id = this.next++;
    return new Promise((ok, no) => {
      this.waiting.set(id, { ok, no });
      this.send({ jsonrpc: "2.0", id, method, params });
    });
  }

  async tools(): Promise<ToolInfo[]> {
    return (await this.ask("tools/list", {}))["tools"] as ToolInfo[];
  }

  async call(name: string, args: Json, meta?: Json): Promise<ToolReply> {
    return (await this.ask("tools/call", { name, arguments: args, ...(meta ? { _meta: meta } : {}) })) as ToolReply;
  }

  /** Lets it finish and release the project's lock. */
  close(): Promise<void> {
    return new Promise((done) => {
      if (this.gone) return done();
      this.child.once("close", () => done());
      this.child.stdin.end();
    });
  }
}

/** The error code of a refused call, e.g. `approval_required`. */
export function errorCode(r: ToolReply): string | undefined {
  if (!r.isError) return undefined;
  const e = r._meta?.["rw/error"] as { code?: unknown } | undefined;
  return typeof e?.code === "string" ? e.code : "error";
}

export function errorReply(text: string): ToolReply {
  return { isError: true, content: [{ type: "text", text }] };
}

export function replyText(r: ToolReply): string {
  return (r.content ?? [])
    .map((c) => (c as { text?: unknown }).text)
    .filter((t): t is string => typeof t === "string")
    .join("\n");
}
