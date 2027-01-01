/** The names of a placement (callouts.ts), over a rocket seen from the side: a tube, a part in it, and strips on that part. */
import { describe, expect, it } from "vitest";
import { bridged, layoutCallouts, type CalloutAnchor } from "./callouts.ts";
import { leaderSegments, rectsOverlap, segmentHitsRect, segmentsCross, type PlacedLabel, type Rect } from "./labels.ts";

const TUBE = { id: "tube", x: 0, y: 300, w: 900, h: 90 };
const CARRIER = { x: 140, y: 318, w: 380, h: 52 };
const PANEL: Rect = { x: 580, y: 0, w: 320, h: 330 };
const anchors: CalloutAnchor[] = [
  { id: "mate", text: "Mate", width: 30, points: [[330, 345]], aside: true },
  { id: "carrier", text: "Light carrier", width: 76, accessory: 26, points: [[330, 326], [216, 364], [444, 326]] },
  { id: "tube", text: "Clear payload tube", width: 116, points: [[330, 304], [170, 386], [500, 304]] },
  { id: "strip", text: "Light strip", width: 62, points: [[330, 345], [220, 345], [440, 345]] },
  { id: "sled", text: "Electronics sled", width: 98, points: [[720, 350], [660, 350]] },
];

function check(labels: readonly PlacedLabel[], view: { width: number; height: number }, avoid: readonly Rect[]): void {
  for (const l of labels) {
    // It ends where its own part is, and leaves its name on the side it came from.
    expect(anchors.find((a) => a.id === l.id)!.points).toContainEqual(l.start);
    const dir = Math.sign(l.end[0] - l.elbow[0]);
    expect((l.elbow[0] - l.start[0]) * dir).toBeGreaterThanOrEqual(0);
    expect(dir > 0 ? l.box.x : -(l.box.x + l.box.w)).toBe(dir * l.end[0]);
    for (const s of leaderSegments(l)) expect(segmentHitsRect(s, { x: l.box.x + 1, y: l.box.y, w: l.box.w - 2, h: l.box.h })).toBe(false);
    expect(l.box.x).toBeGreaterThanOrEqual(0);
    expect(l.box.x + l.box.w).toBeLessThanOrEqual(view.width);
    expect(rectsOverlap(l.box, TUBE, 0)).toBe(false);
    for (const a of avoid) expect(rectsOverlap(l.box, a, 0)).toBe(false);
    for (const o of labels) {
      if (o === l) continue;
      expect(rectsOverlap(l.box, o.box, 0)).toBe(false);
      expect(leaderSegments(l).some((s) => segmentHitsRect(s, o.box, 0) || leaderSegments(o).some((t) => segmentsCross(s, t)))).toBe(false);
    }
  }
}

describe("the names of a placement", () => {
  it("are one a part at every size, each line ending on its own part and none of them folded or crossed", () => {
    for (const height of [430, 520, 700]) {
      const bar: Rect = { x: 180, y: height - 40, w: 540, h: 40 };
      const labels = layoutCallouts(anchors, { width: 900, height, avoid: [PANEL, bar], obstacles: [TUBE, CARRIER] });
      expect(labels.map((l) => l.id)).toEqual(anchors.map((a) => a.id));
      check(labels, { width: 900, height }, [PANEL, bar]);
    }
  });

  it("leave out what has no place, and never what is asked for first", () => {
    const labels = layoutCallouts([...anchors.slice(0, 2), { id: "gone", text: "Behind the panel", points: [] }], { width: 900, height: 430, avoid: [PANEL], obstacles: [TUBE] });
    expect(labels.map((l) => l.id)).toEqual(["mate", "carrier"]);
  });

  describe("of the part being placed", () => {
    // A 1280 x 800 window: the part and the strip on it are small blocks in one another, so only one of them has a line.
    const view = { width: 637, height: 486 };
    const rocket: Rect = { x: 0, y: 336, w: 637, h: 51 };
    const avoid: Rect[] = [{ x: 221, y: 0, w: 104, h: 120 }, { x: 0, y: 0, w: 221, h: 116 }, { x: 12, y: 424, w: 613, h: 62 }, { x: 317, y: 0, w: 320, h: 324 }];
    const mate: CalloutAnchor = { id: "mate", text: "Mate", width: 31, points: [[144, 361]], aside: true };
    const carrier: CalloutAnchor = { id: "carrier", text: "Light carrier", width: 75, accessory: 26, keep: true, points: [[35, 357], [33, 357], [32, 357]] };
    const others: CalloutAnchor[] = [
      { id: "tube", text: "Clear payload tube", width: 116, points: [[144, 361], [95, 361], [194, 361], [231, 361]] },
      { id: "strip", text: "Light strip", width: 61, points: [[40, 361]] },
      { id: "sled", text: "Electronics sled", width: 97, points: [[321, 357], [319, 357], [323, 357], [318, 357], [325, 357]] },
      { id: "chute", text: "Parachute", width: 62, points: [[601, 361], [587, 361], [616, 361], [577, 361], [626, 361]] },
    ];
    const named = (all: CalloutAnchor[], obstacles: Rect[] = [rocket]) => layoutCallouts(all, { ...view, avoid, obstacles });

    it("is there where another part has the same place and a shorter line", () => {
      expect(named([mate, carrier, ...others]).map((l) => l.id)).toEqual(["mate", "carrier", "tube", "sled", "chute"]);
    });

    it("is there where more of the others would have theirs without it", () => {
      // Across the one row under the rocket.
      const wide = { ...carrier, width: 500 };
      const without = named([{ ...wide, keep: false }, ...others]);
      const labels = named([wide, ...others]);
      expect(without.map((l) => l.id)).toEqual(["tube", "strip", "sled", "chute"]);
      expect(labels.map((l) => l.id)).toContain("carrier");
      expect(labels.length).toBeLessThan(without.length);
    });

    it("is there where the part is no wider than the mate's axis", () => {
      expect(named([mate, { ...carrier, points: [[143, 357]] }]).map((l) => l.id)).toContain("carrier");
    });

    it("goes over the rocket only where there is no room beside it", () => {
      const all: Rect = { x: 0, y: 118, w: 637, h: 306 };
      expect(named([mate, { ...carrier, keep: false }, ...others], [all])).toEqual([]);
      const over = named([mate, carrier, ...others], [all]);
      expect(over.map((l) => l.id)).toEqual(["carrier"]);
      for (const r of avoid) expect(rectsOverlap(over[0]!.box, r, 0)).toBe(false);
      for (const l of named([mate, carrier, ...others])) expect(rectsOverlap(l.box, rocket, 0)).toBe(false);
    });
  });

  it("are as wide as their text, with the button right after it", () => {
    const [label] = layoutCallouts([anchors[1]!], { width: 900, height: 700, obstacles: [TUBE] });
    expect(label!.box.w).toBe(76 + 12 + 26);
    expect(label!.accessory).toBe(26);
  });

  it("leave the mate's axis free, also where the mate itself has no room for its name", () => {
    // Where a click finds the carrier is right over the mate first.
    const labels = layoutCallouts([{ ...anchors[0]!, width: 2000 }, ...anchors.slice(1)], { width: 900, height: 700, avoid: [PANEL], obstacles: [TUBE, CARRIER] });
    expect(labels.map((l) => l.id)).not.toContain("mate");
    expect(labels.map((l) => l.id)).toContain("carrier");
    for (const l of labels) expect(Math.abs(l.start[0] - 330)).toBeGreaterThanOrEqual(8);
  });

  it("do not start in line with one another where there is another place", () => {
    const labels = layoutCallouts(anchors, { width: 900, height: 700, obstacles: [TUBE] });
    const xs = labels.map((l) => l.start[0]).sort((a, b) => a - b);
    for (let i = 1; i < xs.length; i++) expect(xs[i]! - xs[i - 1]!).toBeGreaterThanOrEqual(16);
  });
});

describe("the rocket they stay off", () => {
  it("is whole where a plain tube has corners at its ends only", () => {
    const ends = [
      { id: "tube", x: 0, y: 300, w: 10, h: 90 },
      { id: "tube", x: 890, y: 310, w: 10, h: 70 },
      { id: "ring", x: 400, y: 290, w: 4, h: 110 },
    ];
    const all = bridged(ends);
    const at = (x: number) => all.filter((r) => r.id === "tube" && x >= r.x && x <= r.x + r.w);
    for (const x of [5, 100, 450, 700, 895]) expect(at(x).length).toBeGreaterThan(0);
    expect(at(450)[0]!.y).toBeCloseTo(305, 0);
    expect(all.filter((r) => r.id === "ring")).toHaveLength(1);
  });
});
