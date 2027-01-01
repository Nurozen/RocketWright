/**
 * The export warnings in the product's voice (`warningCopy.ts`): each code
 * the engine sends (`crates/rw-solid/src/diag.rs` `export_warnings` and
 * `step_volume`), worded as the engine words it, reads as a named lead, what
 * the file holds and a remedy; anything else falls back to the engine's text
 * with ids named. The bed verdict is the engine's, never the app's.
 */
import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { OPTIONS as KIT_OPTIONS } from "./fixtures.ts";
import { bedFit, bedLineParts, bedLineText, componentIndex, fitsParts, fitsText, type ExportOut } from "./model.ts";
import { bedVerdict, listWords, namedText, solidName, warningCopy, warningText, warningTitle, type WarningNames } from "./warningCopy.ts";

type Comp = schema.EvalComponent;
const comp = (id: string, name: string): Comp => ({ id, name }) as unknown as Comp;
const index = componentIndex([comp("ring_fwd", "Forward ring"), comp("ring_aft", "Aft ring"), comp("body", "Body tube"), comp("fins", "Fins"), comp("nose", "Nose cone"), comp("lug", "Launch lug")]);

const OPTIONS: schema.ExportOptionsUsed = { ...KIT_OPTIONS, include_children: false };

function out(over: Partial<schema.ExportOut> = {}): ExportOut {
  return {
    path: "ring_fwd-merged.stl",
    bytes: 1,
    sha256: "0",
    files: [{ path: "ring_fwd-merged.stl", bytes: 1, sha256: "0", component_ids: ["ring_fwd", "ring_aft"], solids: ["ring_fwd-merged"] }],
    solids: [
      { name: "ring_fwd-merged", component_ids: ["ring_fwd", "ring_aft"], size_mm: [94, 94, 94], min_mm: [0, 0, 0], max_mm: [94, 94, 94], volume_mm3: 1, parts: 2, triangles: 1, cuts: 0, tab_slots: 0 },
      { name: "body", component_ids: ["body"], size_mm: [98, 98, 240], min_mm: [0, 0, 0], max_mm: [98, 98, 240], volume_mm3: 1, parts: 1, triangles: 1, cuts: 0, tab_slots: 0 },
      { name: "fins-2", component_ids: ["fins"], instance: 2, size_mm: [100, 84, 3], min_mm: [0, 0, 0], max_mm: [100, 84, 3], volume_mm3: 1, parts: 1, triangles: 1, cuts: 0, tab_slots: 0 },
      { name: "nose-part1", component_ids: ["nose"], size_mm: [98, 98, 160], min_mm: [0, 0, 0], max_mm: [98, 98, 160], volume_mm3: 1, parts: 1, triangles: 1, cuts: 0, tab_slots: 0 },
    ],
    options: OPTIONS,
    ...over,
  } as ExportOut;
}

const names: WarningNames = { index, out: out() };
const w = (code: string, message: string, hint?: string): schema.Diagnostic => ({ code, severity: "warning", message, ...(hint === undefined ? {} : { hint }) });

describe("warning copy", () => {
  it("RW-W300 thin wall: the part and dimension, the limit, and how to change either", () => {
    const c = warningCopy(w("RW-W300", "`ring_fwd`: ring width 0.5 mm is under the minimum wall of 0.8 mm", "thicken it if your printer needs it; pass min_wall to set the limit (0 turns the check off)"), names);
    expect(c.lead).toBe("Forward ring may be too thin to print.");
    expect(c.detail).toBe("Its ring width is 0.5 mm, under the 0.8 mm minimum wall.");
    expect(c.remedy).toBe("Thicken it in the model, or set Minimum wall under Advanced (0 turns the check off).");
    expect(c.title).toBe("Thin wall");
    expect(c.fallback).toBe(false);
  });

  it("RW-W301 too big: the solid by name, both sizes with ×, the axes, and the bed setting", () => {
    const c = warningCopy(w("RW-W301", "`body` is 98 x 98 x 240 mm, larger than the 200 x 200 x 200 mm bed along z", "pass bed with your printer's size, or split the part in the model; the file is written anyway"), names);
    expect(c.lead).toBe("Body tube is larger than the print bed.");
    expect(c.detail).toBe("It is 98 × 98 × 240 mm; the bed is 200 × 200 × 200 mm, so it is too long along Z.");
    expect(c.remedy).toContain("bed size under Advanced");
    const two = warningCopy(w("RW-W301", "`fins-2` is 300.5 x 84 x 3 mm, larger than the 256 x 256 x 256 mm bed along x and y"), names);
    expect(two.lead).toBe("Fins 2 is larger than the print bed.");
    expect(two.detail).toContain("too long along X and Y");
  });

  it("RW-W302 loose merge: the components as the chips name them, the pieces, and Turn off Merge", () => {
    const c = warningCopy(w("RW-W302", "`ring_fwd-merged` is 2 separate pieces because `ring_fwd` and `ring_aft` do not touch", "export them without merge, one part each, or move them so they overlap"), names);
    expect(c.lead).toBe("Forward ring and Aft ring don't touch.");
    expect(c.detail).toBe("The file will hold 2 separate pieces.");
    expect(c.remedy).toBe("Turn off Merge to write one file each.");
    expect(warningText(c)).toBe("Forward ring and Aft ring don't touch. The file will hold 2 separate pieces. Turn off Merge to write one file each.");
    const three = warningCopy(w("RW-W302", "`ring_fwd-merged` is 3 separate pieces because `ring_fwd`, `ring_aft` and `body` do not all touch"), names);
    expect(three.lead).toBe("Forward ring, Aft ring and Body tube don't all touch.");
    expect(three.detail).toBe("The file will hold 3 separate pieces.");
    const one = warningCopy(w("RW-W302", "`body` is 2 separate pieces"), names);
    expect(one.lead).toBe("Body tube comes out as 2 separate pieces.");
    expect(one.remedy).not.toContain("Merge");
  });

  it("RW-W302 says how many pieces hang above the bed when the engine does, in every wording", () => {
    const hang = (n: number) => `; the pieces keep their places in the design, so ${n} of them ${n === 1 ? "hangs" : "hang"} above the bed`;
    const merged = warningCopy(w("RW-W302", `\`ring_fwd-merged\` is 2 separate pieces because \`ring_fwd\` and \`ring_aft\` do not touch${hang(1)}`), names);
    expect(merged.fallback).toBe(false);
    expect(merged.lead).toBe("Forward ring and Aft ring don't touch.");
    expect(merged.detail).toBe("The file will hold 2 separate pieces. 1 of them hangs above the bed: the pieces keep their places in the design.");
    expect(merged.remedy).toBe("Turn off Merge to write one file each.");
    const cut = warningCopy(w("RW-W302", `\`ring_fwd\` is 3 separate pieces because its cuts go right through it; the pieces are written together in one file${hang(2)}`), names);
    expect(cut.detail).toBe("Its cuts go right through it, so the file holds the pieces together. 2 of them hang above the bed: the pieces keep their places in the design.");
    expect(cut.remedy).toContain("add supports");
    const bare = warningCopy(w("RW-W302", `\`body\` is 2 separate pieces${hang(1)}`), names);
    expect(bare.lead).toBe("Body tube comes out as 2 separate pieces.");
    expect(bare.remedy).toContain("add supports");
  });

  it("RW-W302 split bodies: the part, each joint in words, and glue or overlap", () => {
    const c = warningCopy(
      w(
        "RW-W302",
        "`nose` is 2 separate pieces, written one per solid (nose-part1, nose-part2): its shell (nose-part1) and shoulder (nose-part2) meet at x = 160 mm from the nose tip with no material joining them",
        "glue them on assembly, or make them overlap in the model (e.g. a shoulder od past the shell's inner wall, or a thicker shell)",
      ),
      names,
    );
    expect(c.lead).toBe("Nose cone comes out as 2 separate pieces.");
    expect(c.detail).toBe("Each piece is written as its own solid. Its shell and shoulder meet at x = 160 mm from the nose tip with no material joining them.");
    expect(c.remedy).toBe("Glue them on assembly, or make them overlap in the model.");
  });

  it("RW-W303 flat outline: the fin's section is not in the drawing, and the formats that keep it", () => {
    const c = warningCopy(w("RW-W303", "`fins`: the DXF outline holds the planform only, not its airfoil section"), names);
    expect(c.lead).toBe("Fins' airfoil section is not in the drawing.");
    expect(c.detail).toBe("The DXF outline holds the fin's flat shape only.");
    expect(c.remedy).toContain("STL, 3MF or STEP");
  });

  it("RW-W304 sealed cavity: one or several, by the solid's name", () => {
    expect(warningCopy(w("RW-W304", "`nose-part1` encloses 1 sealed cavity"), names).lead).toBe("Nose cone, part 1 has a sealed cavity.");
    const two = warningCopy(w("RW-W304", "`body` encloses 2 sealed cavities"), names);
    expect(two.lead).toBe("Body tube has 2 sealed cavities.");
    expect(two.remedy).toContain("drain hole");
  });

  it("RW-W305 STEP volume: both volumes and the allowance, read from the message, with mm³", () => {
    const c = warningCopy(w("RW-W305", "the exact solid of `body` measures 143700.2 mm^3 and its mesh 143645.5 mm^3, 54.7 mm^3 apart (0.04% of the mesh volume; the tolerance allows 40.1 mm^3)"), names);
    expect(c.lead).toBe("Body tube's STEP solid differs from its mesh.");
    expect(c.detail).toBe("The exact solid measures 143700.2 mm³ and the mesh 143645.5 mm³, 54.7 mm³ apart (0.04%); the tolerance allows 40.1 mm³.");
    expect(c.remedy).toContain("still written");
  });

  it("every code has a title, and the copy never shows a backtick or a raw id it knows", () => {
    for (const code of ["RW-W300", "RW-W301", "RW-W302", "RW-W303", "RW-W304", "RW-W305", "RW-W306", "RW-W307"]) expect(warningTitle(code)).not.toBe(code);
    const all = [
      warningCopy(w("RW-W302", "`ring_fwd-merged` is 2 separate pieces because `ring_fwd` and `ring_aft` do not touch"), names),
      warningCopy(w("RW-W300", "`lug`: tube wall 0.4 mm is under the minimum wall of 0.8 mm"), names),
    ];
    for (const c of all) {
      expect(warningText(c)).not.toMatch(/`|ring_fwd|ring_aft|(^|[^ ])lug\b/);
      expect(c.lead).toMatch(/^[A-Z].*\.$/);
    }
  });

  it("names the components that have a custom part at other values, and what they are", () => {
    const parts = new Map([["ring", "Ring"]]);
    const one = w("RW-W307", "the file has the part `ring` with the values of its document; in the rocket `ring_aft` has ring (length = 0.03 m, gap = 0.002 m)", "to export it as `ring_aft` has it, give `components` [\"ring_aft\"] too (--component ring_aft)");
    const o = out({ solids: [{ ...(out().solids![0]! as schema.ExportedSolid), name: "ring", component_ids: [] }] });
    expect(warningCopy(one, { index, out: o, parts })).toEqual({
      code: "RW-W307",
      title: "Not as the rocket has it",
      lead: "The rocket has Ring at other values than this file.",
      detail: "Aft ring has it with length = 0.03 m, gap = 0.002 m.",
      remedy: "Under Values, choose Aft ring to export it as it is there.",
      fallback: false,
    });
    const two = warningCopy({ ...one, message: `${one.message}; \`ring_fwd\` has ring (length = 0.04 m)` }, { index, out: o, parts });
    expect(two.detail).toBe("Aft ring has it with length = 0.03 m, gap = 0.002 m; Forward ring has it with length = 0.04 m.");
    expect(two.remedy).toBe("Under Values, choose the component to export it as it is there.");
  });

  it("falls back to the engine's message and hint, ids named, as sentences, for a code or wording it does not know", () => {
    const unknown = warningCopy(w("RW-W349", "`ring_aft` is something new for `ring_fwd-merged`", "try `body` instead"), names);
    expect(unknown.fallback).toBe(true);
    expect(unknown.lead).toBe("Aft ring is something new for Forward ring and Aft ring.");
    expect(unknown.remedy).toBe("Try Body tube instead.");
    expect(unknown.title).toBe("RW-W349");
    const changed = warningCopy(w("RW-W302", "`ring_fwd-merged` has come apart"), names);
    expect(changed.fallback).toBe(true);
    expect(changed.title).toBe("Loose parts");
    expect(changed.lead).toBe("Forward ring and Aft ring has come apart.");
    expect(changed.remedy).toBeNull();
  });

  it("names solids by their components, instance or part, and unknown ids as written", () => {
    expect(solidName(names, "ring_fwd-merged")).toBe("Forward ring and Aft ring");
    expect(solidName(names, "fins-2")).toBe("Fins 2");
    expect(solidName(names, "nose-part1")).toBe("Nose cone, part 1");
    expect(solidName(names, "lug")).toBe("Launch lug");
    expect(solidName(names, "mystery")).toBe("mystery");
    expect(namedText("`body` and `mystery`", names)).toBe("Body tube and mystery");
    expect(listWords(["a"])).toBe("a");
    expect(listWords(["a", "b", "c"])).toBe("a, b and c");
  });
});

describe("the bed verdict", () => {
  const solo = (over: Partial<schema.ExportOut>) => out({ solids: [out().solids![1]! as schema.ExportedSolid], files: [{ path: "body.stl", bytes: 1, sha256: "0", component_ids: ["body"], solids: ["body"] }], path: "body.stl", ...over });

  it("fits when the engine raised no bed warning where it looked (print placement, a solid)", () => {
    const o = solo({});
    expect(bedFit(o)).toEqual({ fits: true, bedMm: [256, 256, 256], solids: 1, loose: [] });
    expect(bedVerdict(o, { index, out: o })).toEqual({ fits: true, state: "fits", text: "Fits", parts: [{ text: "Fits", tone: "good" }] });
    // The bed is a setting: it reads as entered, not as a measured size.
    expect(fitsText({ fits: true, bedMm: [256, 256, 256], solids: 1, loose: [] })).toBe("Fits the 256 × 256 × 256 mm bed");
    expect(fitsText({ fits: true, bedMm: [200, 200, 180.5], solids: 3, loose: [] })).toBe("Every part fits the 200 × 200 × 180.5 mm bed");
    // Other warnings say nothing about the bed.
    const other = solo({ diagnostics: [w("RW-W304", "`body` encloses 1 sealed cavity")] });
    expect(bedVerdict(other, { index, out: other })?.fits).toBe(true);
  });

  it("is the engine's bed warning when it raised one, whatever the sizes say", () => {
    // Sizes under the bed, and still the engine's warning: the app never compares.
    const o = solo({ diagnostics: [w("RW-W301", "`body` is 98 x 98 x 240 mm, larger than the 200 x 200 x 200 mm bed along z")] });
    expect(bedFit(o)?.fits).toBe(false);
    expect(bedVerdict(o, { index, out: o })).toEqual({ fits: false, state: "over", text: "Body tube is larger than the print bed.", parts: [{ text: "Body tube is larger than the print bed.", tone: "warning" }] });
  });

  it("never answers loose pieces with a bare Fits: the size fits, and what is known of the pieces", () => {
    const o = solo({ solids: [{ ...(out().solids![1]! as schema.ExportedSolid), parts: 2 }] });
    const fit = bedFit(o);
    expect(fit).toMatchObject({ fits: true, loose: [{ name: "body", parts: 2 }] });
    // Unread pieces: only the engine's count.
    // The size fits in the good tone; only the pieces, which may hang, are the warning.
    expect(bedVerdict(o, { index, out: o })).toEqual({ fits: false, state: "loose", text: "Size fits · 2 separate pieces", parts: [{ text: "Size fits", tone: "good" }, { text: "2 separate pieces", tone: "warning" }] });
    // One piece hangs above the bed (the preview's meshes say so).
    expect(bedVerdict(o, { index, out: o }, 1)).toEqual({ fits: false, state: "loose", text: "Size fits · 1 of 2 pieces hangs above the bed", parts: [{ text: "Size fits", tone: "good" }, { text: "1 of 2 pieces hangs above the bed", tone: "warning" }] });
    // Every piece rests on the bed: it fits, and the pieces are named.
    expect(bedVerdict(o, { index, out: o }, 0)).toEqual({ fits: true, state: "fits", text: "Fits · 2 separate pieces, all on the bed", parts: [{ text: "Fits", tone: "good" }, { text: "2 separate pieces, all on the bed", tone: "good" }] });
    if (fit?.fits !== true) throw new Error("expected a fit");
    expect(fitsText(fit)).toBe("Size fits the 256 × 256 × 256 mm bed · 2 separate pieces");
    expect(fitsText(fit, 2)).toBe("Size fits the 256 × 256 × 256 mm bed · 2 of 2 pieces hang above the bed");
    expect(fitsText(fit, 0)).toBe("Fits the 256 × 256 × 256 mm bed · 2 separate pieces, all on the bed");
    expect(fitsParts(fit, 1)).toEqual([{ text: "Size fits the 256 × 256 × 256 mm bed", tone: "good" }, { text: "1 of 2 pieces hangs above the bed", tone: "warning" }]);
    expect(fitsParts(fit, 0).map((p) => p.tone)).toEqual(["good", "good"]);
  });

  it("a plate whose row of parts is longer than the bed does not fit, though each part does", () => {
    const row = w("RW-W306", "the 7 solids of body.3mf lie in one row 670 mm long along X, longer than the 256 x 256 x 256 mm bed", "pass bed with your printer's size, move some parts to the next plate in your slicer, or export fewer parts per file; the file is written anyway");
    const o = solo({ path: "body.3mf", files: [{ path: "body.3mf", bytes: 1, sha256: "0", component_ids: ["body", "nose"], solids: ["body", "nose-part1"] }], diagnostics: [row] });
    const fit = bedFit(o);
    expect(fit?.fits).toBe(false);
    expect(bedLineText(fit!, 7)).toBe("Each part fits the 256 × 256 × 256 mm bed, but side by side they make a row 670 mm long");
    expect(bedLineParts(fit!, 7)).toEqual([{ text: "Each part fits the 256 × 256 × 256 mm bed, but side by side they make a row 670 mm long", tone: "warning" }]);
    const verdict = bedVerdict(o, { index, out: o });
    expect(verdict).toMatchObject({ fits: false, state: "over" });
    expect(verdict!.text).not.toMatch(/fits/i);
    const c = warningCopy(row, { index, out: o });
    expect(c.fallback).toBe(false);
    expect(c.title).toBe("Row longer than the bed");
    expect(c.lead).toBe("Side by side, the 7 parts in body.3mf make a row 670 mm long, longer than the print bed.");
    expect(c.detail).toBe("The file lays its parts in one row along X; the bed is 256 × 256 × 256 mm.");
    expect(c.remedy).toBe("Set your printer's bed size under Advanced, move some parts to another plate in your slicer, or export fewer parts per file. The file is still written.");
    // With a part that is itself too big, the line says that, never that each part fits.
    const both = solo({ diagnostics: [row, w("RW-W301", "`body` is 98 x 98 x 300 mm, larger than the 256 x 256 x 256 mm bed along z")] });
    expect(bedLineText(bedFit(both)!, 7)).toBe("1 of 7 parts is larger than the 256 × 256 × 256 mm bed");
    expect(bedLineText(bedFit(solo({ diagnostics: [w("RW-W301", "`body` is 98 x 98 x 300 mm, larger than the 256 x 256 x 256 mm bed along z")] }))!, 1)).toBe("Larger than the 256 × 256 × 256 mm bed");
  });

  it("says nothing where the engine does not check: design position, an outline, no answer", () => {
    expect(bedFit(solo({ options: { ...OPTIONS, placement: "design" } }))).toBeNull();
    expect(bedFit(solo({ path: "ring_fwd.dxf", files: [{ path: "ring_fwd.dxf", bytes: 1, sha256: "0" }] }))).toBeNull();
    expect(bedFit(null)).toBeNull();
    expect(bedFit(solo({ options: null }))).toBeNull();
  });
});
