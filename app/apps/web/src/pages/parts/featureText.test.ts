import { describe, expect, it } from "vitest";
import { explain, lostText, refusalText, tightText } from "./featureText.ts";
import { plate } from "./fixtures.ts";

const TOO_LARGE = {
  message: "the fillet is larger than the faces beside its edges allow, at the edge at (20.0, 0.0, 4.0): the kernel could not build it; it builds at a radius of 0.9 mm",
  hint: "it builds with a radius of 0.9 mm",
};
const lost = (kind: string, name: string, label = "") => ({ kind, name, label });

describe("why a feature failed", () => {
  it("names the size that is too large, for what, and the size that builds", () => {
    const about = { fields: { radius: "1.5 mm" }, near: () => "Slab · top face, right edge" };
    expect(explain(TOO_LARGE, about)).toEqual({
      text: "Radius 1.5 mm is too large for the faces beside “Slab · top face, right edge”. It builds at 0.9 mm.",
      fix: { field: "radius", value: "0.9 mm" },
    });
    // Where the page knows what it ran out of, that says why; beside the field the size is there to be read.
    expect(explain(TOO_LARGE, { fields: { radius: "1.5 mm" }, near: () => "x", tight: (_, builds) => (builds === "0.9 mm" ? "the top face is 0.9 mm wide" : null) })).toMatchObject({
      text: "Radius 1.5 mm is too large: the top face is 0.9 mm wide. It builds at 0.9 mm.",
      short: "Too large: the top face is 0.9 mm wide.",
    });
    expect(explain(TOO_LARGE, { fields: { radius: "= params.r" } }).text).toBe("Radius is too large for the faces beside its edges. It builds at 0.9 mm.");
  });

  it("blames a narrow face only where the size that builds is what the face has", () => {
    const top = { noun: "top face", wide: 1, across: "inner", beside: "Wall tops, inside" };
    const none = () => false;
    expect(tightText(top, 0.999, none, "mm")).toBe("“Wall tops, inside” leaves 1 mm of the top face");
    expect(tightText({ ...top, beside: null }, 0.999, none, "mm")).toBe("the top face is 1 mm wide");
    // A wall of 2 mm with a round on each side has 1 mm for each.
    expect(tightText({ ...top, wide: 2, beside: null }, 0.999, (e) => e === "inner", "mm")).toBe("the top face is 2 mm wide, and both its edges are picked");
    expect(tightText({ ...top, wide: 2, beside: null }, 0.999, none, "mm")).toBeNull();
    expect(tightText({ ...top, wide: 0.5 }, 0.999, none, "mm")).toBeNull();
    expect(tightText(null, 1, none, "mm")).toBeNull();
  });

  it("says how many of the picked faces and edges are gone, and which when they had words", () => {
    expect(lostText([lost("edge", "f4:side|f9:x")])).toBe("1 edge it was made on is no longer there.");
    expect(lostText([lost("edge", "a", "front edge"), lost("edge", "b"), lost("face", "c")])).toBe("2 edges and 1 face it was made on are no longer there: front edge.");
    expect(explain({ message: "lost", lost: [lost("vertex", "v")] }, { fields: {} }).text).toBe("1 corner it was made on is no longer there.");
  });

  it("leaves out lasting names, field pointers and the names of tools", () => {
    const doc = plate();
    const text = explain({ message: "`f4` is not joined to `f4:side:c3|f4:end`", hint: "pick another with part_measure, or pass allow_errors; pick another face" }, { fields: {} }, doc).text;
    expect(text).toBe("“Slab” is not joined to something on the part. Pick another face.");
    expect(explain({ message: null }, { fields: {} }).text).toBe("It could not be built.");
    expect(refusalText({ messages: ["`f5` is made on `f4`, which goes"], hint: "delete it too with delete_feature in the same call" }, doc)).toEqual({ messages: ["“Rounded edge” is made on “Slab”, which goes."], hint: null });
  });
});
