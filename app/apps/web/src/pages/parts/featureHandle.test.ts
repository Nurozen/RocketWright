import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import type { Units } from "../../state/index.ts";
import type { FeatureDialog } from "../../state/types.ts";
import { boxMesh } from "../../viewport/topoFixture.ts";
import { featureHandle, roundPulled } from "./featureHandle.ts";
import { formOf, plate } from "./fixtures.ts";

const SI = "mm" as Units;
const base = [boxMesh([0, 0, 0], [40, 40, 4], "Slab")];
const doc = plate();
const at = (kind: string, values: Record<string, unknown>, made: THREE.Vector3[] = [], feature: string | null = null) =>
  featureHandle({ dialog: { kind, form: formOf(kind), feature, values } as unknown as FeatureDialog, doc, base, made, units: SI });
const round = (v: THREE.Vector3) => v.toArray().map((x) => Number(x.toFixed(3)) + 0);
const profiles = { sketch: "f1", pick: "material" };

describe("the handle of a size", () => {
  it("stands on a rounded edge and goes into the corner", () => {
    const h = at("fillet", { edges: [{ edge: "Slab/ex01" }], radius: "2 mm" })!;
    expect(h).toMatchObject({ field: "radius", prefix: "R ", value: 2, positive: true, fixed: false });
    // The front top edge: inward is back and down.
    expect(round(h.origin).slice(1)).toEqual([0, 4]);
    expect(round(h.dir)).toEqual(round(new THREE.Vector3(0, 1, -1).normalize()));
  });

  it("goes along the sketch's normal for an extrusion, the way it was built", () => {
    expect(at("extrude", { profiles, distance: "6 mm" })).toMatchObject({ field: "distance", value: 6, rate: 1 });
    expect(round(at("extrude", { profiles, distance: "6 mm" })!.dir)).toEqual([0, 0, 1]);
    expect(round(at("extrude", { profiles, distance: "6 mm", flip: true })!.dir)).toEqual([0, 0, -1]);
    expect(round(at("extrude", { profiles, distance: "6 mm" }, [new THREE.Vector3(0, 0, 0), new THREE.Vector3(0, 0, -6)])!.dir)).toEqual([0, 0, -1]);
    // Half to each side: the end moves half as far as the value.
    expect(at("extrude", { profiles, distance: "6 mm", extent: "symmetric" })).toMatchObject({ rate: 0.5, pull: 2 });
  });

  it("draws the plane it moves, which nothing else shows", () => {
    const h = at("plane", { base: { face: "Slab/z1" }, offset: "10 mm" })!;
    expect(round(h.dir)).toEqual([0, 0, 1]);
    expect(h.outline!.map((p) => p.z)).toEqual([14, 14, 14, 14]);
  });

  it("holds still for an expression, and is left out where the size means nothing", () => {
    expect(at("fillet", { edges: [{ edge: "Slab/ex01" }], radius: "= params.half" })).toMatchObject({ fixed: true, value: 20 });
    expect(at("extrude", { profiles, extent: "through_all" })).toBeNull();
    expect(at("fillet", { edges: [], radius: "2 mm" })).toBeNull();
    expect(at("fillet", { edges: [{ edge: "gone" }], radius: "2 mm" })).toBeNull();
  });

  it("stands at the size that is drawn, and knows the one that was typed", () => {
    const of = (radius: string) => ({ kind: "fillet", form: formOf("fillet"), feature: null, values: { edges: [{ edge: "Slab/ex01" }], radius } }) as unknown as FeatureDialog;
    const h = featureHandle({ dialog: of("0.999 mm"), typed: of("1.5 mm"), doc, base, made: [], units: SI })!;
    expect(h).toMatchObject({ value: 0.999, text: "0.999 mm", typed: { value: 1.5, text: "1.5 mm" } });
    expect(featureHandle({ dialog: of("1.5 mm"), typed: of("1.5 mm"), doc, base, made: [], units: SI })).toMatchObject({ text: "1.5 mm", typed: null });
  });

  it("pulls in steps that a few pixels make", () => {
    expect(roundPulled(12.347, 5, true)).toBe(12.3);
    expect(roundPulled(12.347, 50, true)).toBe(12.35);
    expect(roundPulled(-3, 5, true)).toBe(0.1);
    expect(roundPulled(-3.04, 5, false)).toBe(-3);
  });
});
