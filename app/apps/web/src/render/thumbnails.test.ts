/** M3.6 part thumbnails: keys and subjects (the GPU render is covered by e2e/thumbnails.spec.ts). */
import { readFileSync } from "node:fs";
import type { EvaluatedModel } from "@rw/contracts";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { describe, expect, it } from "vitest";
import { glbModelHash } from "../viewport/glb-source.ts";
import { AssemblyModel } from "../viewport/scene.ts";
import { bakeKeys, bakeOrder, broadsideInstance, liftedColor, luminance, parseThumbKey, rollApart, SNAPSHOT_KEY, thumbKey, thumbKeys, thumbSubject, THUMB_MIN_LUMINANCE, THUMB_SIZES } from "./thumbnails.ts";
import * as THREE from "three";

const repo = new URL("../../../../../", import.meta.url);
const glbBytes = readFileSync(new URL("app/apps/web/public/fixtures/contract-vehicle.glb", repo));
const evaluated = (JSON.parse(readFileSync(new URL("fixtures/contracts/evaluated-model.json", repo), "utf8")) as { payload: EvaluatedModel }).payload;

async function fixtureModel(): Promise<AssemblyModel> {
  const ab = glbBytes.buffer.slice(glbBytes.byteOffset, glbBytes.byteOffset + glbBytes.byteLength) as ArrayBuffer;
  const gltf = await new GLTFLoader().parseAsync(ab, "");
  const meta = Object.fromEntries(evaluated.components.map((c) => [c.id, { name: c.name, appearance: c.appearance ?? null, parent: c.parent ?? null }]));
  return new AssemblyModel(gltf.scene, meta, glbModelHash(glbBytes));
}

describe("thumbnail keys", () => {
  it("are the component id (tree) and <id>--card, and parse back", () => {
    expect(thumbKey("recovery_bay")).toBe("recovery_bay");
    expect(thumbKey("recovery_bay", "card")).toBe("recovery_bay--card");
    expect(parseThumbKey("recovery_bay--card")).toEqual({ id: "recovery_bay", variant: "card" });
    expect(parseThumbKey("fins")).toEqual({ id: "fins", variant: "tree" });
    expect(thumbKeys(["a", "b"])).toEqual(["a", "a--card", "b", "b--card"]);
    // Keys are valid cache file names (server ThumbCache: [A-Za-z0-9_-]).
    for (const k of thumbKeys(evaluated.components.map((c) => c.id))) expect(k).toMatch(/^[A-Za-z0-9_-]{1,128}$/);
    expect(THUMB_SIZES.card[0] / THUMB_SIZES.card[1]).toBe(2);
    // The Results snapshot: one key for the whole rocket, kept current with the parts.
    expect(thumbKey("anything", "snap")).toBe(SNAPSHOT_KEY);
    expect(parseThumbKey(SNAPSHOT_KEY)).toEqual({ id: "", variant: "snap" });
    expect(bakeKeys(["a"])).toEqual(["a", "a--card", SNAPSHOT_KEY]);
    expect(SNAPSHOT_KEY).toMatch(/^[A-Za-z0-9_-]{1,128}$/);
  });
});

describe("the order the pictures are made in", () => {
  it("is the tree's rows first, and a clear part, whose first picture takes long, after the others", () => {
    const keys = bakeKeys(["nose", "tube", "fins"]);
    expect(bakeOrder(keys, (id) => id === "tube")).toEqual(["nose", "fins", "tube", "nose--card", "fins--card", "tube--card", SNAPSHOT_KEY]);
    // What the cache lacks may be only some of them.
    expect(bakeOrder(["fins--card", "tube", "fins"], () => false)).toEqual(["tube", "fins", "fins--card"]);
  });
});

describe("thumbnail subjects", () => {
  it("draw a part alone, and a clear carrier with the contents riding in it", async () => {
    const m = await fixtureModel();
    const clear = [...m.parts.values()].find((p) => p.look.clear);
    expect(clear, "the contract vehicle has a clear bay").toBeDefined();
    const subject = thumbSubject(m, clear!.id);
    expect(subject[0]).toBe(clear!.id);
    expect(subject.length).toBeGreaterThan(1);
    for (const rider of subject.slice(1)) expect(m.plan.follows.get(rider)).toBe(clear!.id);
    const opaque = [...m.parts.values()].find((p) => !p.look.clear)!;
    expect(thumbSubject(m, opaque.id)).toEqual([opaque.id]);
    expect(thumbSubject(m, "no-such-part")).toEqual([]);
    m.dispose();
  });
});

describe("thumbnail colours on the dark panels", () => {
  const linear = (hex: string): [number, number, number] => {
    const c = new THREE.Color(hex);
    return [c.r, c.g, c.b];
  };

  it("lifts a black gloss or carbon part to the floor and leaves light parts as they are", () => {
    for (const hex of ["#18191b", "#2a2d30", "#000000"]) {
      const out = liftedColor(linear(hex));
      expect(luminance(out), hex).toBeGreaterThanOrEqual(THUMB_MIN_LUMINANCE - 1e-9);
      expect(luminance(out), hex).toBeLessThan(THUMB_MIN_LUMINANCE * 1.05);
    }
    for (const hex of ["#e6e5e0", "#a3a7a9", "#c6cacf", "#e0621c", "#b48a5a"]) expect(liftedColor(linear(hex)), hex).toEqual(linear(hex));
  });

  it("keeps a dark colour's hue as it lifts it", () => {
    const red = liftedColor(linear("#3a0808"));
    expect(red[0]).toBeGreaterThan(red[1] * 3);
    expect(red[1]).toBeCloseTo(red[2], 6);
  });
});

describe("one fin for a fin set's thumbnail", () => {
  const axis: [number, number, number] = [1, 0, 0];
  const at = (deg: number): [number, number, number] => [0.05, Math.cos((deg * Math.PI) / 180) * 0.09, Math.sin((deg * Math.PI) / 180) * 0.09];

  it("picks the fin seen most nearly broadside", () => {
    // Camera looking along -Z: a fin radial along Y lies in the X-Y plane, facing it.
    expect(broadsideInstance([at(90), at(210), at(330)], axis, [0, 0, 1])).toBe(1);
    expect(broadsideInstance([at(90), at(0), at(180)], axis, [0, 0, 1])).toBe(1);
    // A camera above the Y axis still sees the Y-radial fin broadside.
    expect(broadsideInstance([at(0), at(90)], axis, [0, 0.2, 1])).toBe(0);
    expect(broadsideInstance([[1, 0, 0]], axis, [0, 0, 1])).toBe(-1);
  });

  it("groups a fin's meshes by roll about the axis", () => {
    expect(rollApart(at(10), at(14), axis)).toBeLessThan((12 * Math.PI) / 180);
    expect(rollApart(at(0), at(120), axis)).toBeCloseTo((120 * Math.PI) / 180, 6);
    expect(rollApart([1, 0, 0], at(0), axis)).toBe(Math.PI);
  });
});
