/**
 * The decisions of a Bombadil campaign, without processes or files
 * (`campaign.ts` does those). See docs/dev/bombadil-campaign.md.
 */
import { createHash } from "node:crypto";

export type DiffClass = "first" | "unchanged" | "docs" | "engine" | "ui";

/** Trees whose changes the fuzzer can reach through the window. */
const UI_PREFIXES = [
  "app/apps/web/",
  "app/apps/desktop/",
  "app/apps/server/",
  "app/packages/",
  "schema/",
  "app/bombadil/",
  "scripts/bombadil/",
];

function isDoc(file: string): boolean {
  return file.startsWith("docs/") || file.endsWith(".md");
}

/** `files` is `git diff --name-only <last>..HEAD`; null when there is no usable last commit. */
export function classifyDiff(lastSha: string | null, headSha: string, files: readonly string[] | null): DiffClass {
  if (lastSha === null || files === null) return "first";
  if (lastSha === headSha || files.length === 0) return "unchanged";
  if (files.some((file) => UI_PREFIXES.some((prefix) => file.startsWith(prefix)))) return "ui";
  if (files.every(isDoc)) return "docs";
  return "engine";
}

/** Runs for a UI change when neither a stop time nor a run count bounds the night. */
export const UNBOUNDED_UI_RUNS = 6;

/**
 * A UI change spends the window; any other change gets one run; a commit that
 * was already tested gets none. The window is a stop time or a run count.
 * With neither, a UI change gets a fixed number, so a night always ends.
 */
export function plannedRuns(diffClass: DiffClass, maxRuns: number | null, hasStop: boolean): number {
  if (diffClass === "unchanged") return 0;
  if (diffClass !== "ui") return 1;
  if (maxRuns !== null) return maxRuns;
  return hasStop ? Number.POSITIVE_INFINITY : UNBOUNDED_UI_RUNS;
}

/** `HH:MM` on the day of `now`, local time. */
export function clockToday(now: Date, clock: string): Date {
  const match = /^(\d{1,2}):(\d{2})$/.exec(clock);
  if (match === null) throw new Error(`expected HH:MM, got ${JSON.stringify(clock)}`);
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (hours > 23 || minutes > 59) throw new Error(`expected HH:MM, got ${JSON.stringify(clock)}`);
  const at = new Date(now);
  at.setHours(hours, minutes, 0, 0);
  return at;
}

/** Startup and shutdown around one run, on top of its time limit. */
export const RUN_OVERHEAD_MS = 90_000;

/** A run may start only if it would be over by `stop`. No `stop`: always. */
export function canStart(now: Date, runMs: number, stop: Date | null): boolean {
  if (stop === null) return true;
  return now.getTime() + runMs + RUN_OVERHEAD_MS <= stop.getTime();
}

export type FindingKind = "violation" | "app-died";
/**
 * confirmed: replayed twice, waiting for a fix thread.
 * handed: a fix thread owns it. flake: a replay disagreed. closed: fixed, or
 * it no longer replays.
 */
export type FindingStatus = "confirmed" | "handed" | "flake" | "closed";

export interface Finding {
  signature: string;
  kind: FindingKind;
  properties: string[];
  detail: string;
  status: FindingStatus;
  firstSha: string;
  lastSha: string;
  firstSeen: string;
  lastSeen: string;
  sightings: number;
  /** Unconfirmed sightings in a row since it was last confirmed or closed. */
  flakeSightings: number;
  /** Its trace replayed to the same failure. False: the logs are the evidence. */
  reproducible: boolean;
  /** Directory with `trace.bin`, the logs, and `result.json` of the newest sighting. */
  evidence: string;
}

export interface OpenFix {
  signature: string;
  thread: string | null;
  pr: string | null;
  since: string;
}

export interface RunNote {
  mode: "explore" | "replay";
  timeLimit: string | null;
  outcome: string;
  code: number;
  detail: string;
  runDir: string;
  durationMs: number;
}

/** `up-to-date`: nothing landed since the last tested commit, so nothing ran. */
export type Action = "none" | "up-to-date" | "launch-fix" | "waiting" | "harness-failure";

export interface Night {
  startedAt: string;
  finishedAt: string;
  sha: string;
  diffClass: DiffClass;
  runs: RunNote[];
  action: Action;
  note: string;
}

export interface State {
  version: 1;
  lastTestedSha: string | null;
  openFix: OpenFix | null;
  findings: Finding[];
  nights: Night[];
}

export const NIGHTS_KEPT = 60;

export function emptyState(): State {
  return { version: 1, lastTestedSha: null, openFix: null, findings: [], nights: [] };
}

/**
 * What Bombadil printed for one violated property, without the parts that
 * change between two runs of the same bug: colors, run times, ports, temp
 * paths, hashes in bundle names, line and column numbers.
 */
export function violationText(log: string, property: string): string {
  // eslint-disable-next-line no-control-regex
  const lines = log.replace(/\u001B\[[0-9;]*m/g, "").split("\n");
  const start = lines.findIndex((line) => line.trim() === `${property} was violated:`);
  if (start === -1) return "";
  const body: string[] = [];
  for (const line of lines.slice(start + 1)) {
    if (line.trim().endsWith(" was violated:") || line.trim().startsWith("Test finished")) break;
    body.push(
      line
        .replace(/\b\d{2}:\d{2}\.\d{3}\b/g, "T")
        .replace(/127\.0\.0\.1:\d+/g, "127.0.0.1")
        .replace(/\/tmp\/[\w./-]+/g, "/tmp")
        .replace(/-[A-Za-z0-9_-]{8}\.js/g, ".js")
        .replace(/:\d+(:\d+)?/g, "")
        .trim(),
    );
  }
  return body.filter((line) => line !== "").join("\n");
}

/**
 * The first error a catch-all property lists. Bombadil prints the offending
 * values as `- "<message>\n    at <stack>"` under the formula; the stack moves
 * between builds, so only the message counts.
 */
export function errorLine(text: string): string | null {
  const value = text.split("\n").find((line) => line.startsWith("- "));
  if (value === undefined) return null;
  return (value.split("\\n")[0] ?? value).slice(0, 300);
}

/** Every thrown error fails one of these, so the property alone is not the bug. */
const CATCH_ALL = ["noUncaughtExceptions", "noUnhandledPromiseRejections"];

/**
 * Two sightings are the same bug when they share a signature: the kind, the
 * failed properties, and for the catch-all exception properties the error line.
 */
export function signatureOf(kind: FindingKind, properties: readonly string[], detail: string, log: string): string {
  if (kind === "app-died") {
    const what = detail.replace(/\d+/g, "N");
    return `app-died:${createHash("sha256").update(what).digest("hex").slice(0, 10)}`;
  }
  const names = [...properties].sort().join("+") || "unknown";
  const texts = properties.filter((name) => CATCH_ALL.includes(name)).map((name) => violationText(log, name));
  const error = texts.map((text) => errorLine(text) ?? text.split("\n")[0] ?? "").find((line) => line !== "");
  if (error === undefined) return `violation:${names}`;
  return `violation:${names}:${createHash("sha256").update(error).digest("hex").slice(0, 10)}`;
}

export interface Sighting {
  signature: string;
  kind: FindingKind;
  properties: string[];
  detail: string;
  sha: string;
  at: string;
  evidence: string;
  confirmed: boolean;
  reproducible: boolean;
}

/** Properties whose report carries the proof: a thrown error and its stack, or the crash screen. */
export const SELF_EVIDENT = ["noUncaughtExceptions", "noUnhandledPromiseRejections", "noCrashScreen"];
/** Replays tried per finding; two that fail the same way make it reproducible. */
export const REPLAY_ATTEMPTS = 3;
/** A flake seen on this many runs is no longer a coincidence. */
export const FLAKE_SIGHTINGS_TO_CONFIRM = 3;

export interface Judgment {
  confirmed: boolean;
  reproducible: boolean;
  why: string;
}

/**
 * Whether a failure goes to a fix. Replays are a bonus, not the test: Bombadil
 * replays without the pauses of the original run, so after a reload the next
 * recorded click is often not on screen yet and the replay stops with
 * "reproduction and original test diverged". A thrown error or a dead app is
 * a defect whether or not its trace replays. The timing properties
 * (`screenReturns`, `serverStaysUp`, ...) can fail on a slow machine, so those
 * need a replay, or three sightings.
 */
export function judge(kind: FindingKind, properties: readonly string[], reproduced: number, attempts: number): Judgment {
  if (reproduced >= 2) return { confirmed: true, reproducible: true, why: `${reproduced} of ${attempts} replays failed the same way` };
  const selfEvident = kind === "app-died" || properties.some((name) => SELF_EVIDENT.includes(name));
  if (selfEvident) {
    return {
      confirmed: true,
      reproducible: false,
      why: `${reproduced} of ${attempts} replays failed the same way; the logged failure stands on its own`,
    };
  }
  return { confirmed: false, reproducible: false, why: `${reproduced} of ${attempts} replays failed the same way` };
}

/**
 * Records a sighting. A flake never demotes a finding that was confirmed, a
 * flake that keeps coming back is promoted, and a confirmed sighting of a
 * closed finding reopens it: the fix did not hold. A finding that is with a
 * fix keeps the evidence the fix was given.
 */
export function recordSighting(state: State, sighting: Sighting): Finding {
  const existing = state.findings.find((finding) => finding.signature === sighting.signature);
  if (existing === undefined) {
    const created: Finding = {
      signature: sighting.signature,
      kind: sighting.kind,
      properties: sighting.properties,
      detail: sighting.detail,
      status: sighting.confirmed ? "confirmed" : "flake",
      firstSha: sighting.sha,
      lastSha: sighting.sha,
      firstSeen: sighting.at,
      lastSeen: sighting.at,
      sightings: 1,
      flakeSightings: sighting.confirmed ? 0 : 1,
      reproducible: sighting.reproducible,
      evidence: sighting.evidence,
    };
    state.findings.push(created);
    return created;
  }
  existing.lastSha = sighting.sha;
  existing.lastSeen = sighting.at;
  existing.sightings += 1;
  // A fix thread is working from this finding's evidence. Count the sighting and leave the rest alone.
  if (existing.status === "handed") return existing;
  if (sighting.confirmed) {
    existing.flakeSightings = 0;
  } else {
    // A closed finding that shows up again starts a fresh count.
    existing.flakeSightings = existing.status === "closed" ? 1 : existing.flakeSightings + 1;
    if (existing.status === "closed") existing.status = "flake";
  }
  const promoted = existing.status === "flake" && existing.flakeSightings >= FLAKE_SIGHTINGS_TO_CONFIRM;
  if (sighting.confirmed || promoted) {
    existing.evidence = sighting.evidence;
    existing.detail = sighting.detail;
    existing.reproducible = sighting.reproducible;
    existing.flakeSightings = 0;
    existing.status = "confirmed";
  }
  return existing;
}

/** The finding a fix thread should get next: the oldest confirmed one. */
export function nextToFix(state: State): Finding | null {
  if (state.openFix !== null) return null;
  return state.findings.find((finding) => finding.status === "confirmed") ?? null;
}

export function decideAction(state: State, harnessFailed: boolean): Action {
  if (nextToFix(state) !== null) return "launch-fix";
  if (state.findings.some((finding) => finding.status === "confirmed")) return "waiting";
  return harnessFailed ? "harness-failure" : "none";
}

/** The fix thread took the finding, or reported its pull request. */
export function recordFix(
  state: State,
  signature: string,
  thread: string | null,
  pr: string | null,
  at: string,
): OpenFix {
  const finding = state.findings.find((candidate) => candidate.signature === signature);
  if (finding === undefined) throw new Error(`no finding with signature ${signature}`);
  if (state.openFix !== null && state.openFix.signature !== signature) {
    throw new Error(`a fix is already open for ${state.openFix.signature}`);
  }
  finding.status = "handed";
  state.openFix = {
    signature,
    thread: thread ?? state.openFix?.thread ?? null,
    pr: pr ?? state.openFix?.pr ?? null,
    since: state.openFix?.since ?? at,
  };
  return state.openFix;
}

/**
 * The open fix's pull request merged or closed. Merged closes the finding;
 * closed without a merge puts it back in line. Either way the slot is free.
 */
export function settleFix(state: State, prState: "MERGED" | "CLOSED"): void {
  const open = state.openFix;
  if (open === null) return;
  const finding = state.findings.find((candidate) => candidate.signature === open.signature);
  if (finding !== undefined) finding.status = prState === "MERGED" ? "closed" : "confirmed";
  state.openFix = null;
}

/**
 * `record-fix` can run while a night is in progress: the fix thread of an
 * earlier night reports its pull request whenever it opens one. Before a night
 * saves, it takes the fix slot from the file as it is now, unless nothing
 * changed there since the night loaded it.
 */
export function adoptOpenFix(mine: State, loaded: OpenFix | null, onDisk: State): void {
  if (JSON.stringify(onDisk.openFix) === JSON.stringify(loaded)) return;
  mine.openFix = onDisk.openFix;
  if (onDisk.openFix === null) return;
  const signature = onDisk.openFix.signature;
  const finding = mine.findings.find((candidate) => candidate.signature === signature);
  if (finding !== undefined) finding.status = "handed";
}

export function recordNight(state: State, night: Night, advanceSha: boolean): void {
  state.nights.push(night);
  if (state.nights.length > NIGHTS_KEPT) state.nights.splice(0, state.nights.length - NIGHTS_KEPT);
  if (advanceSha) state.lastTestedSha = night.sha;
}

/** What a fix thread must do, whatever tool launches it. */
export function fixBrief(finding: Finding, sha: string): string {
  const what =
    finding.kind === "violation"
      ? `the Bombadil ${finding.properties.length === 1 ? "property" : "properties"} ${finding.properties.join(", ") || "(unnamed)"} failed`
      : "the app died while Bombadil was driving it";
  const trace = `${finding.evidence}/trace.bin`;
  const reproduce = finding.reproducible
    ? `1. Reproduce on ${sha}: \`make bombadil-replay TRACE=${trace}\` ends with \`bombadil: ${finding.kind === "violation" ? "violation (exit 2)" : "app-died (exit 3)"}\`. \`bombadil browser inspect ${trace}\` shows the steps.`
    : `1. The trace did not replay (replays skip the original pauses and often diverge after a reload), so work from the evidence: the failure and its stack are in bombadil.log, the app's output is in electron.log, and \`bombadil browser inspect ${trace}\` shows every step with a screenshot. Reproduce it by hand or in a test on ${sha}.`;
  const prove = finding.reproducible
    ? "4. Prove it: the same `make bombadil-replay` ends with `bombadil: clean (exit 0)`, and so does `make bombadil TIME_LIMIT=2m`."
    : "4. Prove it: the regression test fails on this commit and passes with the fix, and `make bombadil TIME_LIMIT=2m` ends with `bombadil: clean (exit 0)`.";
  return [
    `On commit ${sha}, ${what}: ${finding.detail}`,
    `Signature: ${finding.signature}. Seen ${finding.sightings} time(s) since ${finding.firstSha.slice(0, 7)}.`,
    `Evidence: ${finding.evidence} (trace.bin, bombadil.log, electron.log, result.json).`,
    "",
    reproduce,
    "2. Fix the product. Do not weaken or remove a property in app/bombadil/specification.ts. Change the specification only if it asserted something that is not a bug, and say why in the pull request.",
    "3. Add a regression test that fails before the fix and passes after it (a unit test beside the code, or an e2e spec). A trace stops replaying once the UI changes, so it is not the regression test.",
    prove,
    "5. One bug per pull request, branched from this commit, with a conventional commit title and the repository's pull request template.",
  ].join("\n");
}

/** Hours since the last night finished; null when no night ran. */
export function hoursSinceLastNight(state: State, now: Date): number | null {
  const last = state.nights.at(-1);
  if (last === undefined) return null;
  return (now.getTime() - new Date(last.finishedAt).getTime()) / 3_600_000;
}

export type Health = "ok" | "stale" | "harness-failure" | "idle";

/**
 * Whether the last night did its job. A night with nothing new to test did.
 * A night can also finish on time and still test nothing it should have: it started too close to its stop time, or every run went to
 * replays. That is `idle`, and it is as much a missed night as `stale`.
 */
export function nightHealth(state: State, now: Date, maxAgeHours: number): Health {
  const age = hoursSinceLastNight(state, now);
  const last = state.nights.at(-1);
  if (age === null || last === undefined || age > maxAgeHours) return "stale";
  if (last.action === "harness-failure") return "harness-failure";
  if (last.action === "up-to-date") return "ok";
  const explored = last.runs.some((run) => run.mode === "explore" && run.outcome !== "harness");
  return explored ? "ok" : "idle";
}
