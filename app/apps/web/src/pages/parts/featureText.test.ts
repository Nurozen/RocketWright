import { describe, expect, it } from "vitest";
import { explain, lostText, refusalText, sentence, tightText, offerText } from "./featureText.ts";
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

  it("says of an offered size that it builds, also where the face beside it is as wide", () => {
    const fix = { field: "radius", value: "1 mm" };
    expect(offerText(fix, "Too large: “Wall tops, inside” leaves 1 mm of the top face.")).toBe("Use 1 mm, which builds");
    expect(offerText(fix, "Radius 1.5 mm is too large for the faces beside its edges. It builds at 1 mm.")).toBe("Use 1 mm");
  });

  it("reads the two sizes of a round that changes, and that it may roll past the edge beside it", () => {
    const both = { message: "the radius of 5 mm at the start and 4 mm at the other end are both too large", hint: "it builds when they are 2.1 mm and 1.7 mm" };
    expect(explain(both, { fields: { radius: "5 mm", end_radius: "4 mm" } })).toEqual({
      text: "The radius of 5 mm at the start and 4 mm at the other end are both too large. It builds at 2.1 mm and 1.7 mm.",
      fix: { field: "radius", value: "2.1 mm", second: { field: "end_radius", value: "1.7 mm" } },
    });
    expect(explain(both, { fields: { distance: "5 mm", second_distance: "4 mm" } }).fix).toMatchObject({ field: "distance", second: { field: "second_distance" } });
    expect(explain({ message: "the end radius of 6 mm, at the end away from the start, is too large", hint: "it builds with an end_radius of 2 mm" }, { fields: { radius: "1 mm", end_radius: "6 mm" } }).fix).toEqual({ field: "end_radius", value: "2 mm" });

    const size = explain({ ...TOO_LARGE, hint: `${TOO_LARGE.hint}, or with \`overflow\` set to \`roll_past\`` }, { fields: { radius: "1.5 mm" } });
    expect(size).toMatchObject({ text: "Radius 1.5 mm is too large for the faces beside its edges. It builds at 0.9 mm. It also builds where it may roll past the edge beside it.", fix: { field: "radius", value: "0.9 mm" }, past: true });
    const only = explain({ message: "the round runs over an edge beside it", hint: "it builds with `overflow` set to `roll_past`" }, { fields: { radius: "1.5 mm" } });
    expect(only).toEqual({ text: "The round runs over an edge beside it. It builds where it may roll past the edge beside it.", fix: null, past: true });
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

  it("keeps the kernel's own account and its places out of what a person reads", () => {
    const message =
      "could not blend the picked edge (the operation failed: the variable fillet is larger than the faces beside its edges allow (at 1.0): the ball does not fit); 2 edges that the picked edge runs on into smoothly are still sharp because the round takes the picked edges alone (to blend them too, pick them in another fillet, which may fail where the edges meet); a point on each: (78.000, 19.707, 19.707); (78.000, 20.000, 9.500).";
    expect(explain({ message }, { fields: {} }).text).toBe(
      "Could not blend the picked edge; 2 edges that the picked edge runs on into smoothly are still sharp because the round takes the picked edges alone (to blend them too, pick them in another fillet, which may fail where the edges meet).",
    );
    expect(explain({ message: "the wall is thinnest at (1.0, 2.0, 3.0), which is too thin" }, { fields: {} }).text).toBe("The wall is thinnest, which is too thin.");
  });

  it("names an outline that no feature can fill by what its curves are called, with no ids and no coordinates", () => {
    const doc = plate();
    const p = (id: string, at: number[]) => ({ id, type: "point", at });
    const line = (id: string, start: string, end: string) => ({ id, type: "line", start, end });
    const entities = [p("p1", [0, 0]), p("p2", [9, 0]), p("p3", [9, 9]), line("l4", "p1", "p2"), line("l6", "p2", "p3"), { id: "c7", type: "circle", center: "p1", radius: 2 }];
    const drawn = { ...doc, features: doc.features.map((f) => (f.id === "f1" ? { ...f, fields: { ...f.fields, entities } } : f)) };
    const about = { fields: { profiles: { sketch: "f1", pick: "material" } } };
    const said = (why: string) => explain({ message: `the sketch has no closed region: ${why}` }, about, drawn).text;
    expect(said("the loop of l4, l6 is not closed, at [-20.963, 0.000] and [27.762, 26.801]")).toBe("“Outline” has no closed outline: the outline of line 1 and line 2 is open.");
    expect(said("the loop of l4, l6, c7 crosses itself where `l4` and `c7` meet, at [2.000, 0.000]; the loop of c7 encloses no area, at [0.000, 0.000]")).toBe(
      "“Outline” has no closed outline: the outline of line 1, line 2 and circle 1 crosses itself where line 1 and circle 1 meet; the outline of circle 1 encloses no area.",
    );
    expect(said("the loop of a1, a2, a3, a4, a5 crosses itself")).toBe("“Outline” has no closed outline: the outline of 5 curves crosses itself.");
    expect(said("nothing in it goes round")).toBe("“Outline” has no closed outline.");
  });

  it("says what is wrong with an expression without the words of its grammar", () => {
    expect(sentence("`sled_lenght` is not a ref")).toBe("There is no parameter sled_lenght.");
    expect(explain({ message: "`params.a.b` is not a ref" }, { fields: {} }).text).toBe("There is no parameter a.b.");
    expect(sentence("cannot subtract a length and a dimensionless")).toBe("The number to subtract needs a unit, as the length has one.");
    expect(sentence("cannot add a length and a mass")).toBe("Cannot add a length and a mass.");
  });
});
