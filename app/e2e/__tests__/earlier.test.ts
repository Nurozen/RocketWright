/** A surface's part cut back to an earlier feature, and the ops that make the rest of it again. */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { cutBack, restoreOps } from "../bar/earlier.ts";
import { REPO_ROOT } from "../bar/paths.ts";
import { loadSurfaces } from "../bar/surfaces.ts";

const SLED = readFileSync(join(REPO_ROOT, "fixtures/night-launch-lit/parts/sled.part.toml"), "utf8");
const names = (text: string) => [...text.matchAll(/^\[\[features\]\]\nid = "(f\d+)"\nname = "(.*)"$/gm)].map((m) => m[2]);

describe("a part as it was earlier", () => {
  it("keeps the features up to one, gives the next id back and drops the parameters made later", () => {
    const cut = cutBack(SLED, "Rails", ["wall_height", "wall_length"]);
    expect(names(cut)).toEqual(["Sketch 1", "Extrude plate", "Plate corners", "Rail ends", "Rails"]);
    expect(cut).toMatch(/^next_id = 35$/m);
    expect([...cut.matchAll(/^\[params\.(\w+)\]$/gm)].map((m) => m[1])).toEqual(["sled_length"]);
    expect(() => cutBack(SLED, "No such", [])).toThrow(/no feature No such/);
    expect(() => cutBack(SLED, "Fillet edges", [])).toThrow(/nothing comes after/);
  });

  it("is made whole again by the studio's steps: each later feature once, in order", () => {
    const { earlier, steps } = loadSurfaces()["s-parts-studio"].seed!;
    const cut = names(cutBack(SLED, earlier!.upTo, []));
    expect([...cut, ...steps!.flatMap((s) => s.restore?.features ?? [])]).toEqual(names(SLED));
  });

  it("makes a sketch with everything drawn in it, and a parameter before what uses it", () => {
    const part = {
      name: "Block",
      params: [{ name: "w", value: "10 mm", kind: "length" }],
      features: [
        { id: "f1", name: "Base", kind: "sketch", status: "ok", fields: { on: { plane: "xy" } } },
        { id: "f2", name: "Outline", kind: "sketch", status: "ok", fields: { on: { plane: "xy" }, entities: [{ id: "p3", type: "point", at: [0, 0] }] } },
        { id: "f4", name: "Block", kind: "extrude", status: "ok", fields: { distance: "w" } },
      ],
    } as unknown as Parameters<typeof restoreOps>[0];
    expect(restoreOps(part, ["Outline", "Block"], ["w"])).toEqual([
      { op: "set_param", name: "w", value: "10 mm", kind: "length", add: true },
      { op: "add_feature", name: "Outline", feature: { kind: "sketch", on: { plane: "xy" } } },
      { op: "edit_sketch", feature: "f2", entities: [{ id: "p3", type: "point", at: [0, 0] }] },
      { op: "add_feature", name: "Block", feature: { kind: "extrude", distance: "w" } },
    ]);
    expect(() => restoreOps(part, ["Hole"])).toThrow(/no feature Hole/);
  });
});
