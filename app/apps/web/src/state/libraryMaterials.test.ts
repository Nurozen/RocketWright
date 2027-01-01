import type { EvaluatedModel, PatchOp } from "@rw/contracts";
import { beforeAll, describe, expect, it } from "vitest";
import { litCore, litFiles } from "../pages/assembly/placementFixture.ts";
import { libraryMaterials } from "./libraryMaterials.ts";

let core: Awaited<ReturnType<typeof litCore>>;
beforeAll(async () => {
  core = await litCore();
});

describe("a material of the project's library, in the preview", () => {
  const files = litFiles();
  const place: PatchOp[] = [{ op: "add", path: "/c/led2", value: { type: "part", document: "sled", attach: { to: "airframe.mid", at: "mid" }, material: "asa" } } as PatchOp];
  const withAsa = (m: EvaluatedModel): EvaluatedModel => ({ ...m, materials: { ...m.materials, asa: { density: 1070 }, mylar: { surface_density: 0.1 }, cord: { line_density: 0.02, yield_strength: 3e7 } } }) as EvaluatedModel;

  it("gives the part its mass, and is no material that is not defined", () => {
    const { evaluated, check } = core.applyAndCheck({ files, ops: [] });
    const without = core.applyAndCheck({ files, ops: place });
    // What the core makes of it by itself.
    expect(without.check.diagnostics.map((d) => d.code)).toContain("RW-E063");
    expect(without.check.mass.liftoff).toBeCloseTo(check.mass.liftoff, 9);

    const lent = libraryMaterials(files, withAsa(evaluated));
    const got = core.applyAndCheck({ files, ops: [...lent, ...place] });
    expect(got.check.diagnostics.map((d) => d.code)).not.toContain("RW-E063");
    expect(got.check.mass.liftoff - check.mass.liftoff).toBeGreaterThan(0.04);
    expect(got.evaluated.materials!["asa"]).toEqual({ density: 1070 });
    expect(got.evaluated.materials!["cord"]).toEqual({ line_density: 0.02, yield_strength: 3e7 });
  });

  it("is lent only where the project does not write it, and a rocket without a library is as it was", () => {
    const { evaluated } = core.applyAndCheck({ files, ops: [] });
    expect(libraryMaterials(files, evaluated)).toEqual([]);
    expect(libraryMaterials(files, null)).toEqual([]);
    expect(libraryMaterials(files, withAsa(evaluated)).map((o) => o.path)).toEqual(["/materials/asa", "/materials/mylar", "/materials/cord"]);
  });
});
