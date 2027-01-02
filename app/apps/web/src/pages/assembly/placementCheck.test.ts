/** The words for what the design check found, each made from the report it comes from. */
import type { CheckReport, EvaluatedModel, schema } from "@rw/contracts";
import { beforeAll, describe, expect, it } from "vitest";
import type { Component } from "./placement.ts";
import { draftedReport } from "../../state/selectors.ts";
import { draftedCheck, flightNow, flightRows, partResults, rocketVerdict } from "./placementCheck.ts";
import { DONE, litCore, litFiles } from "./placementFixture.ts";

let model: EvaluatedModel;
let base: CheckReport;
let all: Component[];

beforeAll(async () => {
  const core = await litCore();
  const files = litFiles();
  const got = core.applyAndCheck({ files, ops: [] });
  model = got.evaluated;
  base = got.check;
  all = model.components as Component[];
});

const with_ = (solids: schema.SolidsReport | null, diagnostics: schema.Diagnostic[] = []): CheckReport => ({ ...base, solids, diagnostics });
const say = (code: string, path: string, message = "why", severity: "error" | "warning" = "error"): schema.Diagnostic => ({ code, severity, path, message }) as schema.Diagnostic;
const of = (check: CheckReport | null) => partResults("carrier", all, check, "mm");
const met = (how: schema.SolidMeets, over: Partial<schema.SolidMeeting> = {}): schema.SolidMeeting => ({ a: { component: "carrier" }, b: { component: "payload_coupler" }, how, ...over });

describe("a part's results", () => {
  it("say it fits with what is to spare, and what it touches", () => {
    expect(of(with_(DONE))).toMatchObject({ fit: { tone: "good", text: "Fits, 10 mm sideways to Payload coupler", detail: "The room across, between the part and Payload coupler, where they are closest anywhere along the part. 12.5 mm to the bare Clear payload tube." }, interference: { tone: "good", text: "None", detail: "Touches Light strip (4)." }, findings: [] });
  });

  it("say what it cuts into and by how much, and that it is too wide", () => {
    const check = with_({ state: "done", meetings: [met("overlap", { volume: 2.5e-7 })], fits: [{ a: { component: "carrier" }, tube: "payload_coupler", clearance: -0.001 }] }, [say("RW-E159", "/c/carrier"), say("RW-E158", "/c/carrier")]);
    const { fit, interference, findings } = of(check);
    expect(fit).toMatchObject({ tone: "bad", text: "Too wide by 1 mm" });
    expect(interference).toMatchObject({ tone: "bad", text: "Overlaps Payload coupler", detail: expect.stringContaining("250") });
    // Said above already.
    expect(findings).toEqual([]);
    expect(rocketVerdict(all, check, "mm")).toMatchObject({ tone: "bad", text: "Light carrier overlaps Payload coupler" });
    const more = (b: string, a = "carrier") => ({ a: { component: a }, b: { component: b }, how: "overlap" as const });
    expect(rocketVerdict(all, with_({ state: "done", meetings: [more("payload_coupler"), more("nose")] }), "mm").text).toBe("Light carrier overlaps 2 parts");
    expect(rocketVerdict(all, with_({ state: "done", meetings: [more("payload_coupler"), more("bay_coupler", "sled")] }), "mm").text).toBe("2 overlaps");
  });

  it("name the nearest wall: that of the tube where nothing is nearer, or what the part runs into inside it", () => {
    const fit = (over: Partial<schema.SolidFit>, found: schema.Diagnostic[] = []) => of(with_({ state: "done", meetings: [], fits: [{ a: { component: "carrier" }, tube: "payload_tube", ...over }] }, found)).fit;
    expect(fit({ clearance: 0.0125, wall: { component: "payload_tube" }, tube_clearance: 0.0125 })).toMatchObject({ text: "Fits, 12.5 mm sideways to Clear payload tube", detail: "The room across, between the part and Clear payload tube, where they are closest anywhere along the part." });
    // A report from before the wall was said.
    expect(fit({ clearance: 0.0125 }).text).toBe("Fits, 12.5 mm sideways to Clear payload tube");
    // Which of several, by its number.
    expect(fit({ clearance: 0.001, wall: { component: "light_strip", copy: 3 } }).text).toBe("Fits, 1 mm sideways to Light strip 3");
    // It fits the tube, and a ring in it is in the way: no number says by how much there.
    expect(fit({ clearance: -0.002, wall: { component: "payload_coupler" }, tube_clearance: 0.0125 }, [say("RW-E158", "/c/carrier")])).toEqual({ tone: "bad", text: "Runs into Payload coupler", detail: "It is in the way inside Clear payload tube. 12.5 mm to the bare Clear payload tube." });
    // Contact is no collision.
    expect(fit({ clearance: -1e-8, wall: { component: "payload_coupler" } })).toMatchObject({ tone: "good", text: "Fits, 0 mm sideways to Payload coupler" });
    // Too wide is too wide for the tube, whatever else is in there.
    expect(fit({ clearance: -0.004, wall: { component: "payload_coupler" }, tube_clearance: -0.0015 }, [say("RW-E159", "/c/carrier")])).toMatchObject({ tone: "bad", text: "Too wide by 1.5 mm" });
  });

  it("are never a pass while they are not in, or could not be had", () => {
    for (const [check, tone, whole] of [
      [null, "wait", "Checking interference"],
      [with_({ state: "pending" }), "wait", "Checking interference"],
      [with_({ state: "unavailable" }, [say("RW-W158", "", "The CAD worker is not installed.", "warning")]), "unknown", "Interference not checked"],
      [with_(null), "unknown", "Interference not checked"],
    ] as const) {
      expect(of(check).fit.tone).toBe(tone);
      expect(of(check).interference.tone).toBe(tone);
      expect(rocketVerdict(all, check, "mm")).toMatchObject({ tone, text: whole });
    }
    expect(of(with_({ state: "unavailable" }, [say("RW-W158", "", "The CAD worker is not installed.", "warning")])).fit.detail).toBe("The CAD worker is not installed.");
  });

  it("are not those of where it was while it is being moved, and then those of the draft", () => {
    const saved = with_(DONE, [say("RW-E158", "/c/sled"), say("RW-E159", "/c/carrier", "was too wide"), say("RW-W100", "/c/fins")]);
    const preview = with_(null, [say("RW-W100", "/c/fins")]);
    for (const solids of [null, { state: "checking" }] as const) {
      expect(of(draftedCheck(preview, solids) as CheckReport)).toMatchObject({ fit: { tone: "wait", text: "Checking" }, interference: { tone: "wait" } });
      // Where there is no preview of the draft, the saved check stands in for it, and its shapes do not.
      expect(rocketVerdict(all, draftedCheck(saved, solids), "mm")).toMatchObject({ tone: "wait", text: "Checking interference" });
    }
    // All the session says of it with the draft: one that stays can have other words, and is there once.
    const diagnostics = [say("RW-W100", "/c/fins"), say("RW-E158", "/c/sled", "overlaps by 3 mm3, no more by 9"), say("RW-E158", "/c/carrier")];
    const now = draftedCheck(preview, { state: "done", report: { state: "done", meetings: [met("overlap", { volume: 1e-9 })], fits: DONE.fits! }, diagnostics })!;
    expect(now.diagnostics).toEqual(diagnostics);
    expect(of(now as CheckReport)).toMatchObject({ fit: { tone: "good" }, interference: { tone: "bad", text: "Overlaps Payload coupler" } });
    expect(of(draftedCheck(preview, { state: "failed", message: "It took too long." }) as CheckReport).fit).toEqual({ tone: "unknown", text: "Not checked", detail: "It took too long." });
    expect(of(draftedCheck(preview, null, "no such length") as CheckReport).fit).toMatchObject({ tone: "unknown", detail: expect.stringContaining("once the placement works") });
  });

  it("say which comparison was not made, in the whole rocket's line too", () => {
    const check = with_({ state: "done", meetings: [met("not_checked", { why: "the shape is open" })], fits: [{ a: { component: "carrier" }, tube: "payload_tube", why: "no section" }] });
    expect(of(check)).toMatchObject({ fit: { tone: "unknown", detail: "In Clear payload tube: no section." }, interference: { tone: "unknown", text: "Not checked with Payload coupler", detail: "the shape is open" } });
    expect(rocketVerdict(all, check, "mm")).toMatchObject({ tone: "unknown", text: "No interference found, 2 checks not made" });
  });

  it("P21: are no pass for a part that the comparison leaves out: not built, or not where it belongs", () => {
    for (const d of [say("RW-W151", "/c/carrier/document", "not built", "warning"), say("RW-W153", "/c/carrier/mount", "not worked out", "warning"), say("RW-E083", "/c/carrier/mount/on", "no such frame"), say("RW-E078", "/c/carrier/document", "a circle")]) {
      const check = with_({ state: "done", meetings: [], fits: [] }, [d]);
      expect(of(check), d.code).toMatchObject({ fit: { tone: "unknown", text: "Not checked", detail: d.message }, interference: { tone: "unknown", text: "Not checked", detail: d.message } });
      expect(rocketVerdict(all, check, "mm"), d.code).toMatchObject({ tone: "unknown", text: "No interference found, 1 part not checked", detail: `Light carrier: ${d.message}` });
      // Another part's is that part's.
      expect(partResults("sled", all, check, "mm").interference.tone).toBe("good");
    }
    // Without a word on it in the check, the part itself says so.
    const circle = all.map((c) => (c.id === "carrier" ? { ...c, shape: { ...c.shape, status: "cyclic" } } : c)) as Component[];
    expect(partResults("carrier", circle, with_({ state: "done", meetings: [], fits: [] }), "mm").interference.tone).toBe("unknown");
    expect(rocketVerdict(circle, with_({ state: "done", meetings: [], fits: [] }), "mm").tone).toBe("unknown");
    // What was found all the same comes first.
    const both = with_({ state: "done", meetings: [met("not_checked", { a: { component: "sled" }, why: "open" })], fits: [] }, [say("RW-W151", "/c/carrier/document", "not built", "warning")]);
    expect(rocketVerdict(all, both, "mm").text).toBe("No interference found, 1 part not checked, 1 check not made");
  });

  it("carry the part's other findings: tight, covered, thin and too large for the bed", () => {
    const codes = ["RW-W154", "RW-W155", "RW-W156", "RW-W157"];
    const check = with_(DONE, [...codes.map((c) => say(c, "/c/carrier", c, "warning")), say("RW-W155", "/c/sled", "another part's", "warning")]);
    expect(of(check).findings.map((f) => f.code)).toEqual(codes);
    expect(of(check).fit.tone).toBe("warn");
  });
});

describe("the flight numbers", () => {
  const now = () => ({ mass: base.mass.liftoff, cg: base.mass.cg, stability: base.stability.liftoff });
  const none = { ops: [], previewCheck: null, delta: null };

  it("stand alone until something is placed", () => {
    expect(flightNow(base, none, null)).toEqual({ now: now(), before: null });
    expect(flightRows({ now: now(), before: null }, "mm").every((r) => r.change === undefined)).toBe(true);
    expect(flightNow(null, none, null)).toBeNull();
  });

  it("are the draft's beside the saved ones, from the preview or else from the session's own answer", () => {
    const ops = [{ op: "remove", path: "/c/x" } as const];
    const moved = { ...base, mass: { ...base.mass, cg: base.mass.cg + 0.0012 } };
    expect(flightNow(base, { ...none, ops, previewCheck: moved }, null)).toEqual({ now: { ...now(), cg: moved.mass.cg }, before: now() });
    const delta = { changed: { "mass.liftoff": [base.mass.liftoff, base.mass.liftoff + 0.004] }, new_diagnostics: [], resolved_diagnostics: [] };
    expect(flightNow(base, { ...none, ops, delta: delta as never }, null)!.now.mass).toBeCloseTo(base.mass.liftoff + 0.004, 9);
    // Until there is either, nothing is said to have changed.
    expect(flightNow(base, { ...none, ops }, null)).toEqual({ now: now(), before: null });
    const report = draftedReport(base, { ...none, ops, delta: { ...delta, changed: { ...delta.changed, "aero.cp": [base.aero.cp, 1], "mass.cg": [base.mass.cg, null] } } as never });
    expect(report).toEqual({ ...base, mass: { ...base.mass, liftoff: base.mass.liftoff + 0.004 }, aero: { ...base.aero, cp: 1 } });
  });

  it("say what the last placement did, only while the rocket is as it left it", () => {
    const before = { mass: base.mass.liftoff - 0.0045, cg: base.mass.cg - 0.002, stability: base.stability.liftoff + 0.05 };
    expect(flightNow(base, none, { modelHash: "another", before })!.before).toBeNull();
    const rows = flightRows(flightNow(base, none, { modelHash: base.model_hash, before })!, "mm");
    expect(rows.map((r) => r.change)).toEqual(["+4.5 g", "2 mm aft", "−0.05"]);
  });
});
