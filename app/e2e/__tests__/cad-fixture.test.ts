/** The committed parts and the rockets they are placed in are what the generators write, and the checks see what is wrong with one. */
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { check, EXPECTED, shapeProblems, sourceOf, structureProblems, type PartGet } from "../../../scripts/fixtures/night-launch-parts.ts";
import { check as checkPlaced, FIXTURES, differences, placeProblems, textProblems } from "../../../scripts/fixtures/night-launch-lit.ts";
import { documents, evidenceProblems, pinned, sortedNames, staleProblems, type Evidence } from "../../../scripts/bar/cad-pins.ts";
import { REPO_ROOT } from "../bar/paths.ts";

it("has the committed parts as the generator writes them", () => {
  expect(check(undefined).problems).toEqual([]);
  expect(checkPlaced(undefined).problems).toEqual([]);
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
    ["a fillet on an edge another fillet left", (p) => p.features.push({ id: "f99", name: "Round", kind: "fillet", status: "ok", fields: { edges: [{ edge: "f98:edge:1" }] } }), "which no extrude made"],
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

describe("the rockets with parts in them", () => {
  it.each<[string, string, string]>([
    ["a part in another place", 'to = "electronics_bay.mid"', 'to = "electronics_bay.fore"'],
    ["a strip on nothing", 'mount = { frame = "mid", on = "carrier.f45" }\n', ""],
    ["a part that is not placed", '[c.sled]\ntype = "part"', '[c.sled]\ntype = "mass"'],
    ["another change to the rocket", "Night launch", "Day launch"],
  ])("are not the script's with %s", (_, was, is) => {
    const dir = mkdtempSync(join(tmpdir(), "rw-placed-"));
    try {
      cpSync(join(REPO_ROOT, "fixtures/night-launch-lit"), dir, { recursive: true });
      expect(textProblems("night-launch-lit", dir)).toEqual([]);
      const file = join(dir, "rocket.rw.toml");
      const text = readFileSync(file, "utf8").replace(/^#.*\n/gm, "");
      expect(text).toContain(was);
      writeFileSync(file, text.replace(was, is));
      expect(textProblems("night-launch-lit", dir)).toHaveLength(1);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  type Model = Parameters<typeof placeProblems>[0];
  const placed = (): Model => {
    const quarter = [0, 1, 2, 3].map((n) => ({ roll: (n * Math.PI) / 2, offset: [0, 0, 0] }));
    const one = (id: string, parent: string, x_fore: number, x_aft: number, more: object = {}) => ({ id, parent, x_fore, x_aft, radial: 0, roll: 0, instances: [quarter[0]!], shape: { status: "current" }, ...more });
    const pose = { turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]], at: [0.2172, 0, 0.018274572] };
    return {
      components: [
        one("payload_tube", "nose", 0.2, 0.5),
        one("electronics_bay", "payload_tube", 0.5, 0.78),
        one("sled", "electronics_bay", 0.565, 0.715),
        one("carrier", "payload_tube", 0.21, 0.49),
        one("light_strip", "payload_tube", 0.2172, 0.4828, { instances: quarter, shape: { status: "current", mount: { status: "current", pose } } }),
      ],
    } as Model;
  };
  const strip = (m: Model) => m.components.at(-1)!;
  it("are right with each part where the brief has it", () => {
    expect(placeProblems(placed(), "night-launch-lit")).toEqual([]);
    expect(FIXTURES["night-launch-lit"]!.placed.map((p) => p.part)).not.toContain("led");
  });
  it.each<[string, (m: Model) => void, string]>([
    ["a sled moved along", (m) => (m.components[2]!.x_fore += 0.001), "sled reaches"],
    ["a strip off its flat", (m) => (strip(m).shape.mount!.pose!.at[2] = 0.019), "from the axis"],
    ["a strip on its side", (m) => (strip(m).shape.mount!.pose!.turn = [[1, 0, 0], [0, 0, 1], [0, 1, 0]]), "turned on its mount"],
    ["a mount that is lost", (m) => (strip(m).shape.mount!.status = "lost"), "is lost"],
    ["three strips", (m) => strip(m).instances!.pop(), "3 times"],
    ["strips off the flats", (m) => strip(m).instances!.forEach((i) => (i.roll += 0.1)), "evenly"],
    ["a part without its numbers", (m) => (m.components[3]!.shape.status = "pending"), "carrier is pending"],
    ["no carrier", (m) => m.components.splice(3, 1), "carrier is not in the rocket"],
  ])("are wrong with %s", (_, change, why) => {
    const m = placed();
    change(m);
    expect(placeProblems(m, "night-launch-lit").join("; ")).toContain(why);
  });

  it("have a lock that may differ in the last digits and nothing else", () => {
    const row = (volume: number, key = "k") => ({ parts: { sled: { rows: [{ key, volume }] } } });
    expect(differences(row(4.873111908e-5), row(4.873111909e-5))).toEqual([]);
    expect(differences(row(4.873111908e-5), row(4.8732e-5))).toHaveLength(1);
    expect(differences(row(1), row(1, "other"))).toHaveLength(1);
    expect(differences(row(1), {})).toHaveLength(1);
  });
});

describe("the pin evidence", () => {
  const had = (): Evidence => JSON.parse(readFileSync(pinned().file, "utf8")) as Evidence;
  it("is of the pinned kernel and has every part document as it is, with all its names", () => {
    expect(had().kernel_pin).toBe(pinned().pin);
    expect(staleProblems(had(), documents())).toEqual([]);
    expect(Object.values(had().documents).flatMap((d) => d.files)).toContain("fixtures/night-launch-lit/parts/light_strip.part.toml");
    for (const d of Object.values(had().documents)) {
      expect(d.shared_names).toEqual([]);
      expect(d.names["face"]).toHaveLength(d.numbers.faces);
      expect(d.names["body"]).toHaveLength(d.numbers.bodies);
    }
  });
  it("is of the kernel, whatever of ours is around it", () => {
    expect(sourceOf("v0.79.0@5aa5+579d1e6c2bee.1")).toBe("v0.79.0@5aa5");
    expect(sourceOf("v0.79.0@5aa5")).toBe("v0.79.0@5aa5");
  });
  it("is the same with other timings or another worker, and not the same with anything else changed", () => {
    const now = had();
    now.timings = { ...now.timings, rebuilds: 1, rebuild_ms: { led: { fastest: 1, median: 9e9 } }, rebuild_cpu: {} };
    expect(evidenceProblems(had(), now)).toEqual([]);
    const changed = (change: (e: Evidence) => void) => {
      const e = had();
      change(e);
      return evidenceProblems(had(), e);
    };
    expect(changed((e) => (e.documents["led"]!.numbers.volume_mm3 *= 1.0001)).join()).toContain("documents.led.numbers.volume_mm3");
    expect(changed((e) => e.documents["led"]!.names["face"]!.pop())).toHaveLength(1);
    expect(changed((e) => (e.documents["led"]!.names["edge"]![3] = "f1:other"))).toHaveLength(1);
    expect(changed((e) => delete e.documents["led"])).toHaveLength(1);
    expect(changed((e) => (e.kernel_pin = "v9.9.9@0"))).toHaveLength(1);
    // The worker's size is for a person to read: our own code changes it too.
    expect(changed((e) => (e.worker = { platform: "linux-x64", bytes: 1 }))).toEqual([]);
  });
  it("is out of date when a document changed, came or went", () => {
    const now = documents();
    now["led"]!.sha256 = "0";
    now["other"] = { id: "other", files: ["fixtures/x/parts/other.part.toml"], sha256: "1" };
    delete now["sled"];
    expect(
      staleProblems(had(), now)
        .map((p) => p.split(":")[0])
        .sort(),
    ).toEqual(["led.sha256", "other", "sled"]);
  });
  it("lists names in one order, and apart what shares its name", () => {
    const n = (kind: string, name: string, exact = true) => ({ kind, name, label: `the ${name}`, exact });
    expect(sortedNames([n("face", "b"), n("edge", "z", false), n("face", "a")])).toEqual({ names: { edge: [], face: ["a", "b"] }, shared_names: ["edge the z"] });
  });
});
