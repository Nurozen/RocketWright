/** The Night look without a GPU: which lights a rocket has, and that the studio gets back what Night changed. */
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { STUDIO_ONLY } from "./look.ts";
import { lookFor, PRESET_LOOKS, type PbrLook } from "./materials.ts";
import { dusk, emitterOf, emittersOf, isLit, lampsFor, NIGHT } from "./night.ts";
import { glow, PANES, plain, rocket, stripGeometry } from "./nightFixture.ts";
import { lampColor, physicalMaterial } from "./presets.ts";
import type { AssemblyModel } from "./scene.ts";

const emission = (m: AssemblyModel) => m.parts.get("strip")!.materials.map((x) => x.emissiveIntensity);

describe("the light of a part", () => {
  it("is one rectangle over all its lit faces, facing the way they do", () => {
    const e = emitterOf(new THREE.Mesh(stripGeometry()), [plain, glow])!;
    expect(e.area).toBeCloseTo(PANES * 16, 3);
    expect(e.power).toBeCloseTo(PANES * 16 * 3, 3);
    expect(e.at.toArray().map((x) => Number(x.toFixed(3)))).toEqual([132.5, 0, 0.3]);
    expect([e.width, e.height].map((x) => Math.round(x))).toEqual([253, 5]);
    const shines = new THREE.Vector3(0, 0, -1).applyQuaternion(e.turn!);
    expect(shines.distanceTo(new THREE.Vector3(0, 0, 1))).toBeLessThan(1e-6);
    expect(Math.abs(new THREE.Vector3(1, 0, 0).applyQuaternion(e.turn!).x)).toBeCloseTo(1, 4);
    expect(e.color.getHexString()).toBe("ffcc88");
  });

  it("shines all round when the faces do, and is none for a part with no lit face", () => {
    const ball = new THREE.Mesh(new THREE.SphereGeometry(5));
    expect(emitterOf(ball, [glow])!.turn).toBeNull();
    expect(emitterOf(ball, [plain])).toBeNull();
    expect(emitterOf(ball, [{ ...glow, emissionStrength: 0 }])).toBeNull();
    expect(isLit(null)).toBe(false);
    expect(isLit(rocket(1, [plain, plain]))).toBe(false);
    expect(isLit(rocket(1))).toBe(true);
  });

  it("is one a copy, facing out from the rocket, and gives off no more for being drawn as a few", () => {
    const model = rocket();
    const lamps = lampsFor(model);
    expect(lamps).toHaveLength(4);
    model.root.updateMatrixWorld(true);
    for (const { light } of lamps) {
      const at = light.getWorldPosition(new THREE.Vector3());
      const shines = light.getWorldDirection(new THREE.Vector3()).negate();
      expect(at.x).toBeCloseTo(0.3325, 4);
      const out = new THREE.Vector3(0, at.y, at.z).normalize();
      expect(shines.dot(out)).toBeCloseTo(1, 4);
      expect((light as THREE.RectAreaLight).width).toBeCloseTo(0.253, 3);
    }
    const flux = (m: AssemblyModel) => lampsFor(m).reduce((s, l) => s + l.full * (l.light as THREE.RectAreaLight).width * (l.light as THREE.RectAreaLight).height, 0);
    const many = rocket(20);
    expect(emittersOf(many)).toHaveLength(20);
    expect(lampsFor(many)).toHaveLength(NIGHT.lights);
    expect(flux(many) / flux(rocket(1))).toBeCloseTo(20, 3);
  });

  it("goes out with its part, for the light hangs from it", () => {
    const model = rocket();
    const lamp = lampsFor(model)[0]!.light;
    lamp.visible = true;
    const shown = () => {
      let on = true;
      for (let o: THREE.Object3D | null = lamp; o; o = o.parent) on &&= o.visible;
      return on;
    };
    model.apply({ explode: 0, hidden: [], showInternals: false, section: false });
    expect(shown()).toBe(true);
    model.apply({ explode: 0, hidden: ["strip"], showInternals: false, section: false });
    expect(shown()).toBe(false);
  });
});

describe("what a part's look says it gives off", () => {
  it("is what the studio draws, before Night, after it and after a comparison", () => {
    const model = rocket();
    expect(emission(model).slice(0, 2)).toEqual([0, 3]);
    model.setEmission(0.2);
    expect(emission(model)[1]).toBeCloseTo(0.6, 6);
    // Marks have a colour of their own, and leave what the look said.
    model.setMarks({ strip: "changed" });
    model.setEmission(0.5);
    expect(emission(model)[1]).toBe(0.25);
    model.setMarks(null);
    expect(emission(model)[1]).toBeCloseTo(1.5, 6);
    model.setEmission(1);
    expect(emission(model)).toEqual([0, 3, 0, 3, 0, 3, 0, 3]);
    expect(model.parts.get("strip")!.materials[1]!.emissive.getHexString()).toBe("ffcc88");
  });

  it("is its colour in a cut rocket, deep enough to be seen on a white strip, and the light again after", () => {
    const model = rocket();
    const led = model.parts.get("strip")!.materials[1]!;
    const own = led.color.getHexString();
    model.showLamps(true);
    const { l } = led.emissive.getHSL({ h: 0, s: 0, l: 0 }, THREE.SRGBColorSpace);
    expect([led.color.getHexString(), led.emissiveIntensity]).toEqual(["000000", 1]);
    expect(l).toBeLessThan(0.7);
    // Only what gives off light.
    expect(emission(model)[0]).toBe(0);
    // A comparison between the two leaves neither behind.
    model.setMarks({ strip: "changed" });
    model.showLamps(false);
    model.setMarks(null);
    expect([led.color.getHexString(), led.emissive.getHexString(), led.emissiveIntensity]).toEqual([own, "ffcc88", 3]);
    expect(lampColor("#ff0000").getHexString()).toBe("ff0000");
    expect(lampColor("#fff2d8").getHSL({ h: 0, s: 0, l: 0 }, THREE.SRGBColorSpace)).toMatchObject({ h: expect.closeTo(0.111, 2), l: expect.closeTo(0.68, 2) });
  });

  it("holds for a component with an emission of its own", () => {
    expect(lookFor({ emission: "#ff0000", emission_strength: 2 } as never, "body_tube")).toMatchObject({ emission: "#ff0000", emissionStrength: 2 });
  });
});

describe("paint in the dark", () => {
  it("is no paler for being white, and is its own again by day", () => {
    const body = (look: PbrLook) => new THREE.Mesh(new THREE.BoxGeometry(), physicalMaterial(look));
    const { composite_white: paint, composite_gray, black_gloss, clear_polycarbonate } = PRESET_LOOKS;
    const parts = [paint, composite_gray, black_gloss, { ...paint, metalness: 1 }, clear_polycarbonate].map(body);
    const sleeve = new THREE.Mesh();
    sleeve.userData[STUDIO_ONLY] = true;
    const all = new THREE.Group().add(...parts, sleeve);
    const colors = () => parts.map((m) => m.material.color.toArray());
    const day = colors();
    dusk(all, true);
    const [w, g, d, m, c] = colors() as [number[], number[], number[], number[], number[]];
    expect(day[0]![1]! / day[1]![1]!).toBeGreaterThan(1.6);
    expect(w[1]! / g[1]!).toBeLessThan(1.2);
    expect([d, m]).toEqual([day[2], day[3]]);
    // Clear plastic has no colour of its own for a warm light to go through.
    expect(new Set(c).size).toBe(1);
    expect(sleeve.visible).toBe(false);
    // Twice is once, and nothing is left of it.
    dusk(all, true);
    expect(colors()[0]).toEqual(w);
    dusk(all, false);
    expect(colors()).toEqual(day);
    expect(sleeve.visible).toBe(true);
  });
});
