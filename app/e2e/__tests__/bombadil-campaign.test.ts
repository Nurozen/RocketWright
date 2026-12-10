// The Bombadil campaign's decisions (scripts/bombadil/campaign-lib.ts) and the
// runner's log parsing. No Electron here; `make bombadil` is the live check.
import { describe, expect, it } from "vitest";
import {
  adoptOpenFix,
  canStart,
  classifyDiff,
  clockToday,
  decideAction,
  emptyState,
  fixBrief,
  FLAKE_SIGHTINGS_TO_CONFIRM,
  hoursSinceLastNight,
  judge,
  nextToFix,
  nightHealth,
  NIGHTS_KEPT,
  plannedRuns,
  recordFix,
  recordNight,
  recordSighting,
  RUN_OVERHEAD_MS,
  type RunNote,
  settleFix,
  signatureOf,
  type Sighting,
  UNBOUNDED_UI_RUNS,
  violationText,
} from "../../../scripts/bombadil/campaign-lib.ts";
import { limitMs, violatedProperties } from "../../../scripts/bombadil/run.ts";

const SHA_A = "a".repeat(40);
const SHA_B = "b".repeat(40);

function sighting(over: Partial<Sighting> = {}): Sighting {
  return {
    signature: "violation:noCrashScreen",
    kind: "violation",
    properties: ["noCrashScreen"],
    detail: "property failed: noCrashScreen",
    sha: SHA_A,
    at: "2026-12-10T11:05:00.000Z",
    evidence: "/state/evidence/n-1",
    confirmed: true,
    reproducible: true,
    ...over,
  };
}

describe("classifyDiff", () => {
  it("has no class to compare against on the first night", () => {
    expect(classifyDiff(null, SHA_A, null)).toBe("first");
    expect(classifyDiff(SHA_B, SHA_A, null)).toBe("first");
  });

  it("sees an unchanged commit", () => {
    expect(classifyDiff(SHA_A, SHA_A, [])).toBe("unchanged");
  });

  it("spends the window on anything the window can reach", () => {
    for (const file of [
      "app/apps/web/src/shell/AppRoot.tsx",
      "app/apps/desktop/src/main.ts",
      "app/apps/server/src/index.ts",
      "app/packages/contracts/src/generated/model.ts",
      "schema/model.json",
      "app/bombadil/specification.ts",
      "scripts/bombadil/run.ts",
    ]) {
      expect(classifyDiff(SHA_A, SHA_B, ["crates/rw-aero/src/lib.rs", file])).toBe("ui");
    }
  });

  it("separates docs from engine changes", () => {
    expect(classifyDiff(SHA_A, SHA_B, ["docs/dev/environment.md", "README.md"])).toBe("docs");
    expect(classifyDiff(SHA_A, SHA_B, ["docs/dev/environment.md", "crates/rw-sim/src/lib.rs"])).toBe("engine");
  });

  it("gives one run to a change outside the UI, and none to a commit already tested", () => {
    expect(plannedRuns("unchanged", null, true)).toBe(0);
    expect(plannedRuns("unchanged", 4, false)).toBe(0);
    expect(plannedRuns("first", null, true)).toBe(1);
    expect(plannedRuns("docs", null, true)).toBe(1);
    expect(plannedRuns("engine", 4, true)).toBe(1);
    expect(plannedRuns("ui", null, true)).toBe(Number.POSITIVE_INFINITY);
    expect(plannedRuns("ui", 3, true)).toBe(3);
    expect(plannedRuns("ui", null, false)).toBe(UNBOUNDED_UI_RUNS);
  });
});

describe("the window", () => {
  const now = new Date(2026, 11, 10, 4, 30, 0);

  it("reads a local clock time on the same day", () => {
    const stop = clockToday(now, "05:00");
    expect([stop.getDate(), stop.getHours(), stop.getMinutes()]).toEqual([10, 5, 0]);
    expect(() => clockToday(now, "25:00")).toThrow(/HH:MM/);
  });

  it("starts a run only if it ends by the stop time", () => {
    const stop = clockToday(now, "05:00");
    expect(canStart(now, limitMs("20m"), stop)).toBe(true);
    expect(canStart(new Date(now.getTime() + 9 * 60_000), limitMs("20m"), stop)).toBe(false);
    expect(canStart(new Date(stop.getTime() - limitMs("2m") - RUN_OVERHEAD_MS), limitMs("2m"), stop)).toBe(true);
    expect(canStart(now, limitMs("2h"), null)).toBe(true);
  });
});

describe("findings", () => {
  it("hands the oldest confirmed finding to a fix, one at a time", () => {
    const state = emptyState();
    recordSighting(state, sighting());
    recordSighting(state, sighting({ signature: "app-died:1234567890", kind: "app-died", properties: [] }));
    expect(decideAction(state, false)).toBe("launch-fix");
    expect(nextToFix(state)?.signature).toBe("violation:noCrashScreen");

    recordFix(state, "violation:noCrashScreen", "thread-link", null, "2026-12-10T11:30:00.000Z");
    expect(state.findings[0]?.status).toBe("handed");
    expect(nextToFix(state)).toBeNull();
    expect(decideAction(state, false)).toBe("waiting");
    expect(() => recordFix(state, "app-died:1234567890", null, null, "x")).toThrow(/already open/);

    recordFix(state, "violation:noCrashScreen", null, "https://example.test/pr/1", "later");
    expect(state.openFix).toEqual({
      signature: "violation:noCrashScreen",
      thread: "thread-link",
      pr: "https://example.test/pr/1",
      since: "2026-12-10T11:30:00.000Z",
    });

    settleFix(state, "MERGED");
    expect(state.findings[0]?.status).toBe("closed");
    expect(nextToFix(state)?.signature).toBe("app-died:1234567890");
  });

  it("puts a finding back in line when its pull request closes unmerged", () => {
    const state = emptyState();
    recordSighting(state, sighting());
    recordFix(state, "violation:noCrashScreen", null, "https://example.test/pr/1", "t");
    settleFix(state, "CLOSED");
    expect(state.findings[0]?.status).toBe("confirmed");
    expect(decideAction(state, false)).toBe("launch-fix");
  });

  it("does not refile a bug that is already with a fix thread", () => {
    const state = emptyState();
    recordSighting(state, sighting());
    recordFix(state, "violation:noCrashScreen", "thread", null, "t");
    const again = recordSighting(state, sighting({ sha: SHA_B, evidence: "/state/evidence/n-2" }));
    expect(state.findings).toHaveLength(1);
    expect(again.status).toBe("handed");
    expect(again.sightings).toBe(2);
    expect(again.lastSha).toBe(SHA_B);
    expect(again.evidence).toBe("/state/evidence/n-1");
    expect(decideAction(state, false)).toBe("none");
  });

  it("keeps a fix that was recorded while the night was running", () => {
    const onDisk = emptyState();
    recordSighting(onDisk, sighting());
    recordFix(onDisk, "violation:noCrashScreen", "thread", null, "t");
    const loaded = { ...onDisk.openFix! };
    const mine = structuredClone(onDisk);
    recordFix(onDisk, "violation:noCrashScreen", null, "https://example.test/pr/9", "later");
    adoptOpenFix(mine, loaded, onDisk);
    expect(mine.openFix?.pr).toBe("https://example.test/pr/9");

    const fresh = emptyState();
    recordSighting(fresh, sighting());
    const racing = structuredClone(fresh);
    recordFix(fresh, "violation:noCrashScreen", "thread", null, "t");
    adoptOpenFix(racing, null, fresh);
    expect(racing.findings[0]?.status).toBe("handed");
    expect(decideAction(racing, false)).toBe("none");
  });

  it("counts a timing failure again after its fix closed it", () => {
    const state = emptyState();
    const timing = sighting({ signature: "violation:screenReturns", properties: ["screenReturns"] });
    recordSighting(state, timing);
    recordFix(state, "violation:screenReturns", null, "pr", "t");
    settleFix(state, "MERGED");
    const flake = { ...timing, confirmed: false, reproducible: false };
    expect(recordSighting(state, flake)).toMatchObject({ status: "flake", flakeSightings: 1 });
    expect(recordSighting(state, flake).status).toBe("flake");
    expect(recordSighting(state, flake).status).toBe("confirmed");
  });

  it("keeps a flake out of the fix queue, and reopens a closed finding that comes back", () => {
    const state = emptyState();
    recordSighting(state, sighting({ confirmed: false }));
    expect(state.findings[0]?.status).toBe("flake");
    expect(decideAction(state, false)).toBe("none");
    expect(decideAction(state, true)).toBe("harness-failure");

    recordSighting(state, sighting());
    expect(state.findings[0]?.status).toBe("confirmed");
    recordSighting(state, sighting({ confirmed: false }));
    expect(state.findings[0]?.status).toBe("confirmed");

    recordFix(state, "violation:noCrashScreen", null, "pr", "t");
    settleFix(state, "MERGED");
    recordSighting(state, sighting({ sha: SHA_B }));
    expect(state.findings[0]?.status).toBe("confirmed");
  });

  it("tells exceptions apart by their message, not by where they were thrown", () => {
    // Bombadil 0.8's report for the catch-all property, as printed.
    const log = (error: string, where: string): string =>
      [
        "00:10.000 Clicking <button>",
        "",
        "noUncaughtExceptions was violated:",
        "",
        "as of 00:00.000, it should always be the case that:",
        "",
        '() => uncaughtExceptions.current.every((e) => !e.startsWith("Uncaught") ',
        "",
        "however at 01:04.088:",
        "",
        "uncaughtExceptions = ",
        `  - "Uncaught ${error}\\n    at ${where}"`,
        "",
        "Test finished, finding 1 violation!",
      ].join("\n");
    const sign = (text: string): string => signatureOf("violation", ["noUncaughtExceptions"], "", text);
    const first = sign(log("TypeError: x is undefined", "render (http://127.0.0.1:5012/assets/main-B85AivmU.js:10:17)"));
    const moved = sign(log("TypeError: x is undefined", "paint (http://127.0.0.1:6100/assets/main-Zq3AivmU.js:99:3)"));
    const other = sign(log("RangeError: bad length", "render (http://127.0.0.1:5012/assets/main-B85AivmU.js:10:17)"));
    expect(first).toBe(moved);
    expect(first).not.toBe(other);
    expect(first).toMatch(/^violation:noUncaughtExceptions:[0-9a-f]{10}$/);
    expect(violationText(log("TypeError: x", "a"), "noUncaughtExceptions")).not.toContain("01:04.088");
    expect(signatureOf("violation", ["b", "a"], "", "nothing")).toBe("violation:a+b");
    expect(signatureOf("app-died", [], "Electron exited (exit code 139)", "")).toBe(
      signatureOf("app-died", [], "Electron exited (exit code 11)", ""),
    );
  });

  it("confirms on two matching replays, or on a failure that proves itself", () => {
    expect(judge("violation", ["screenReturns"], 2, 2)).toMatchObject({ confirmed: true, reproducible: true });
    expect(judge("violation", ["screenReturns"], 1, 3)).toMatchObject({ confirmed: false });
    expect(judge("violation", ["noUncaughtExceptions"], 0, 3)).toMatchObject({ confirmed: true, reproducible: false });
    expect(judge("violation", ["noCrashScreen", "screenReturns"], 1, 3)).toMatchObject({ confirmed: true, reproducible: false });
    expect(judge("app-died", [], 0, 3)).toMatchObject({ confirmed: true, reproducible: false });
  });

  it("promotes a flake that keeps coming back", () => {
    const state = emptyState();
    const flake = sighting({ signature: "violation:screenReturns", confirmed: false, reproducible: false });
    for (let i = 1; i < FLAKE_SIGHTINGS_TO_CONFIRM; i += 1) {
      expect(recordSighting(state, flake).status).toBe("flake");
    }
    expect(recordSighting(state, flake)).toMatchObject({ status: "confirmed", reproducible: false });
    expect(decideAction(state, false)).toBe("launch-fix");
  });

  it("writes a brief that asks for a regression test, and a replay only when one works", () => {
    const state = emptyState();
    const finding = recordSighting(state, sighting());
    const brief = fixBrief(finding, SHA_A);
    expect(brief).toContain("make bombadil-replay TRACE=/state/evidence/n-1/trace.bin");
    expect(brief).toContain("bombadil: violation (exit 2)");
    expect(brief).toContain("regression test");
    expect(brief).toContain("Do not weaken");
    const logsOnly = fixBrief({ ...finding, reproducible: false }, SHA_A);
    expect(logsOnly).not.toContain("make bombadil-replay");
    expect(logsOnly).toContain("bombadil browser inspect /state/evidence/n-1/trace.bin");
  });
});

describe("nights", () => {
  it("advances the tested commit only when told to, and caps the history", () => {
    const state = emptyState();
    const night = {
      startedAt: "2026-12-10T11:00:00.000Z",
      finishedAt: "2026-12-10T11:21:00.000Z",
      sha: SHA_A,
      diffClass: "first" as const,
      runs: [],
      action: "harness-failure" as const,
      note: "",
    };
    recordNight(state, night, false);
    expect(state.lastTestedSha).toBeNull();
    for (let i = 0; i < NIGHTS_KEPT + 5; i += 1) recordNight(state, { ...night, action: "none" }, true);
    expect(state.lastTestedSha).toBe(SHA_A);
    expect(state.nights).toHaveLength(NIGHTS_KEPT);
    expect(hoursSinceLastNight(state, new Date("2026-12-11T11:21:00.000Z"))).toBe(24);
    expect(hoursSinceLastNight(emptyState(), new Date())).toBeNull();
  });
});

describe("the heartbeat", () => {
  const run = { timeLimit: "20m", code: 0, detail: "", runDir: "/tmp/x", durationMs: 1 };
  const night = (runs: RunNote[], action: "none" | "harness-failure" | "up-to-date" = "none") => {
    const state = emptyState();
    recordNight(
      state,
      { startedAt: "2026-12-10T11:00:00.000Z", finishedAt: "2026-12-10T14:00:00.000Z", sha: SHA_A, diffClass: "ui", runs, action, note: "" },
      true,
    );
    return state;
  };
  const morning = new Date("2026-12-10T14:30:00.000Z");

  it("passes only a recent night that explored", () => {
    expect(nightHealth(night([{ ...run, mode: "explore", outcome: "clean" }]), morning, 26)).toBe("ok");
    expect(nightHealth(night([{ ...run, mode: "explore", outcome: "violation" }]), morning, 26)).toBe("ok");
    expect(nightHealth(emptyState(), morning, 26)).toBe("stale");
    expect(nightHealth(night([{ ...run, mode: "explore", outcome: "clean" }]), new Date("2026-12-12T00:00:00.000Z"), 26)).toBe("stale");
    expect(nightHealth(night([{ ...run, mode: "explore", outcome: "harness" }], "harness-failure"), morning, 26)).toBe("harness-failure");
  });

  it("passes a night that had nothing new to test", () => {
    expect(nightHealth(night([], "up-to-date"), morning, 26)).toBe("ok");
  });

  it("calls a night that tested nothing idle", () => {
    expect(nightHealth(night([]), morning, 26)).toBe("idle");
    expect(nightHealth(night([{ ...run, mode: "replay", outcome: "violation" }]), morning, 26)).toBe("idle");
  });
});

describe("the runner's parsing", () => {
  it("names the properties Bombadil reports as violated", () => {
    expect(violatedProperties("00:01 Clicking <button>\nTest finished after time limit!\n")).toEqual([]);
    expect(
      violatedProperties(
        "\u001B[31mnoCrashScreen was violated:\u001B[0m\n\nas of 00:00.000\n\nscreenReturns was violated:\n",
      ),
    ).toEqual(["noCrashScreen", "screenReturns"]);
  });
});
