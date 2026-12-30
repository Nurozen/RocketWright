/** The committed sled and carrier are what the generator writes, and its check sees what is wrong with a part. */
import { describe, expect, it } from "vitest";
import { check, EXPECTED, shapeProblems, structureProblems, type PartGet } from "../../../scripts/fixtures/night-launch-parts.ts";

it("has the committed parts as the generator writes them", () => {
  expect(check(undefined).problems).toEqual([]);
});

const want = EXPECTED.carrier;
const good = (): PartGet => ({
  part: "carrier",
  state: "current",
  params: [{ name: "carrier_length", resolved: 280 }],
  features: [
    ...want.features.map((name, i) => ({ id: `f${i}`, name, kind: "extrude", status: "ok" })),
    ...Object.entries(want.dimensions).map(([name, d], i) => ({ id: `s${i}`, name, kind: "sketch", status: "ok", fields: { dimensions: d.map((n) => ({ name: n })) } })),
  ],
  numbers: { bodies: 1, volume_mm3: want.volume, min_mm: [0, 0, 0], max_mm: [...want.size] },
});

describe("the check", () => {
  it("passes what is right", () => {
    expect(structureProblems(good(), want)).toEqual([]);
    expect(shapeProblems(good(), want)).toEqual([]);
  });
  it.each<[string, (p: PartGet) => void, string]>([
    ["a parameter with another value", (p) => (p.params[0]!.resolved = 281), "carrier_length"],
    ["features in another order", (p) => p.features.reverse(), "in its place"],
    ["a dimension without its name", (p) => (p.features.at(-1)!.fields = { dimensions: [] }), "Flat width"],
    ["a fillet nobody asked for", (p) => p.features.push({ id: "f99", name: "Round", kind: "fillet", status: "ok" }), "fillets"],
  ])("sees %s", (_, change, why) => {
    const p = good();
    change(p);
    expect(structureProblems(p, want).join("; ")).toContain(why);
  });
  it.each<[string, (p: PartGet) => void, string]>([
    ["a feature in error", (p) => (p.features[0]!.status = "failed"), "failed"],
    ["a lost edge", (p) => (p.features[0]!.lost = [{}]), "lost 1"],
    ["two bodies", (p) => (p.numbers!.bodies = 2), "2 bodies"],
    ["the wrong volume", (p) => (p.numbers!.volume_mm3 += 1), "mm^3"],
    ["the wrong length", (p) => (p.numbers!.max_mm[0] = 281), "along x"],
    ["a part that is not built", (p) => delete p.numbers, "not built"],
  ])("sees %s", (_, change, why) => {
    const p = good();
    change(p);
    expect(shapeProblems(p, want).join("; ")).toContain(why);
  });
});
