/** The light a lit part gives its neighbours at Night, without a GPU: where it comes from, how it falls off, and what keeps it in. */
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { GLOWS, glowLines, glowShare } from "./glow.ts";
import { emittersOf } from "./night.ts";
import { glow, plain, rocket } from "./nightFixture.ts";
import { deepened, physicalMaterial, lightEdges } from "./presets.ts";
import { PRESET_LOOKS } from "./materials.ts";
import type { AssemblyModel } from "./scene.ts";

const show = (m: AssemblyModel, hidden: string[] = []) => {
  m.apply({ explode: 0, hidden, showInternals: false, section: false });
  return glowLines(m, emittersOf(m));
};
const clear = (copies = 4) => rocket(copies, [plain, glow], "clear_polycarbonate");

describe("the light next to a lit part", () => {
  it("is one line along the strips, as wide as the clear tube they are in", () => {
    const { lines, through } = show(clear());
    expect(lines).toHaveLength(1);
    const [l] = lines;
    // Four strips round the axis: the line is the rocket's own.
    expect(Math.abs(l!.from.y) + Math.abs(l!.from.z)).toBeLessThan(1e-4);
    expect([l!.from.x, l!.to.x].sort()).toEqual([expect.closeTo(0.206, 3), expect.closeTo(0.459, 3)]);
    expect(l!.radius).toBeCloseTo(0.033, 3);
    expect([...through]).toEqual(["tube"]);
    // Twice the strips, twice the light.
    expect(show(clear(8)).lines[0]!.strength / l!.strength).toBeCloseTo(2, 3);
  });

  it("is none for a light shut in by an opaque tube, or hidden", () => {
    expect(show(rocket()).lines).toEqual([]);
    expect(show(clear(), ["strip"])).toEqual({ lines: [], through: new Set() });
    // With the tube out of the way the strips shine again, from where they are.
    const open = show(rocket(), ["tube"]);
    expect(open.lines).toHaveLength(1);
    expect(open.lines[0]!.radius).toBeLessThan(0.02);
  });

  it("fades along the body from where the tube ends, and is on every side of it", () => {
    const [l] = show(clear()).lines;
    const side = (x: number, a = 0) => glowShare(l!, new THREE.Vector3(x, 0.033 * Math.cos(a), 0.033 * Math.sin(a)), new THREE.Vector3(0, Math.cos(a), Math.sin(a)));
    const along = [0.47, 0.52, 0.6, 0.7, 0.8].map((x) => side(x));
    expect(along).toEqual([...along].sort((a, b) => b - a));
    expect(along[0]!).toBeGreaterThan(0.45);
    expect(along[4]!).toBeLessThan(0.15 * along[0]!);
    // Bright at the rim and soon gone: two widths of the body on it is a trace, and the rest of the rocket is in the dark.
    expect(along[2]!).toBeLessThan(0.15 * along[0]!);
    expect(side(0.52, 2)).toBeCloseTo(side(0.52, 5), 2);
    // The floor under the tube is lit more than the floor away from it, and what faces away less than what faces it.
    const floor = (x: number, z: number, up = 1) => glowShare(l!, new THREE.Vector3(x, -0.08, z), new THREE.Vector3(0, up, 0));
    expect(floor(0.33, 0)).toBeGreaterThan(3 * floor(0.33, 0.4));
    expect(floor(0.33, 0, -1)).toBeLessThan(0.05 * floor(0.33, 0));
    // Behind the LEDs, on the carrier, there is little of it.
    expect(glowShare(l!, new THREE.Vector3(0.33, 0.012, 0), new THREE.Vector3(0, 1, 0))).toBeLessThan(0.15 * along[0]!);
  });

  it("keeps the light of more parts than it draws", () => {
    const m = clear(1);
    const one = emittersOf(m)[0]!;
    const many = Array.from({ length: GLOWS + 2 }, (_, i) => ({ ...one, part: `p${i}` }));
    m.isVisible = () => true;
    const sum = (n: number) => glowLines(m, many.slice(0, n)).lines.reduce((s, l) => s + l.strength, 0);
    expect(glowLines(m, many).lines).toHaveLength(GLOWS);
    expect(sum(GLOWS + 2) / sum(1)).toBeCloseTo(GLOWS + 2, 6);
  });
});

describe("the colour of a light in the dark", () => {
  it("is deeper than by day, and a white or a pure one is what it was", () => {
    const warm = new THREE.Color("#fff2d8");
    const deep = deepened(warm);
    expect(deep.r).toBeCloseTo(warm.r, 6);
    expect(deep.b / deep.r).toBeLessThan(0.6 * (warm.b / warm.r));
    expect(deep.g).toBeGreaterThan(deep.b);
    // Warm white and not amber: what it falls on is lit, not stained.
    expect(deep.b / deep.r).toBeGreaterThan(0.2);
    for (const same of ["#ffffff", "#ff0000", "#000000"]) expect(deepened(new THREE.Color(same)).getHexString()).toBe(same.slice(1));
  });

  it("is on the edges of a clear part, which have none in the studio", () => {
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(), physicalMaterial(PRESET_LOOKS.clear_polycarbonate));
    const edges = () => (mesh.material.userData["rwEdges"] as { share: { value: number }; color: { value: THREE.Vector3 }; ends: { value: number } });
    const daylight = edges().color.value.toArray();
    expect(edges().share.value).toBe(0);
    lightEdges(mesh, 0.5, new THREE.Color(1, 0.5, 0.2));
    expect([edges().share.value, ...edges().color.value.toArray()]).toEqual([0.5, 1, 0.5, 0.2]);
    // None on the ends of a tube: a ring that thin against the next part is a row of dots.
    expect(edges().ends.value).toBe(0);
    lightEdges(mesh, 0);
    expect([edges().share.value, ...edges().color.value.toArray()]).toEqual([0, ...daylight]);
    expect(edges().ends.value).toBe(1);
  });
});
