/** Latest-wins dry runs (R7.4): one request out at a time, only the latest state sent next, only the latest answer shown. */
import { describe, expect, it } from "vitest";
import { latestWins, type DryOutcome } from "./dryRun.ts";

function harness() {
  const sent: string[] = [];
  const pending = new Map<string, { resolve: (v: string) => void; reject: (e: unknown) => void }>();
  const delivered: [string, DryOutcome<string>][] = [];
  const started: string[] = [];
  const r = latestWins<string, string>(
    (q) =>
      new Promise((resolve, reject) => {
        sent.push(q);
        pending.set(q, { resolve, reject });
      }),
    (key, outcome) => delivered.push([key, outcome]),
    (key) => started.push(key),
  );
  const flush = () => new Promise((res) => setTimeout(res, 0));
  const answer = async (q: string) => {
    pending.get(q)!.resolve(`out:${q}`);
    pending.delete(q);
    await flush();
  };
  const fail = async (q: string, e: unknown) => {
    pending.get(q)!.reject(e);
    pending.delete(q);
    await flush();
  };
  return { r, sent, delivered, started, answer, fail };
}

describe("latest-wins dry runs", () => {
  it("sends at once when nothing is out", async () => {
    const h = harness();
    h.r.request("a", "a");
    expect(h.sent).toEqual(["a"]);
    expect(h.r.busy()).toBe(true);
    await h.answer("a");
    expect(h.delivered).toEqual([["a", { ok: true, value: "out:a" }]]);
    expect(h.r.busy()).toBe(false);
  });

  it("waits for the one out, then sends only the latest change, and drops the stale answer", async () => {
    const h = harness();
    h.r.request("a", "a");
    h.r.request("b", "b");
    h.r.request("c", "c");
    expect(h.sent).toEqual(["a"]);
    await h.answer("a");
    // `a` no longer answers the panel; `b` was replaced before it went.
    expect(h.delivered).toEqual([]);
    expect(h.sent).toEqual(["a", "c"]);
    await h.answer("c");
    expect(h.delivered).toEqual([["c", { ok: true, value: "out:c" }]]);
    expect(h.started).toEqual(["a", "c"]);
  });

  it("does not ask again the question already out", async () => {
    const h = harness();
    h.r.request("a", "a");
    h.r.request("b", "b");
    h.r.request("a", "a");
    await h.answer("a");
    expect(h.sent).toEqual(["a"]);
    expect(h.delivered.map(([k]) => k)).toEqual(["a"]);
    h.r.request("a", "a");
    expect(h.sent).toEqual(["a"]);
  });

  it("delivers a failure like an answer", async () => {
    const h = harness();
    h.r.request("a", "a");
    await h.fail("a", new Error("bad tolerance"));
    expect(h.delivered[0]?.[1]).toMatchObject({ ok: false });
  });

  it("asks nothing for an empty selection, and drops the change waiting", async () => {
    const h = harness();
    h.r.request("a", "a");
    h.r.request("b", "b");
    h.r.request(null, null);
    await h.answer("a");
    expect(h.sent).toEqual(["a"]);
    expect(h.delivered).toEqual([]);
  });

  it("delivers nothing once disposed", async () => {
    const h = harness();
    h.r.request("a", "a");
    h.r.dispose();
    await h.answer("a");
    expect(h.delivered).toEqual([]);
  });
});
