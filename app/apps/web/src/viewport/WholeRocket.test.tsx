/** The whole rocket in small (WholeRocket.tsx) and the outline it is drawn from (profile.ts). */
import { renderToStaticMarkup } from "react-dom/server";
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { profileOf } from "./profile.ts";
import type { AssemblyModel } from "./scene.ts";
import { wholeSize } from "./AssemblyViewport.tsx";
import { WholeRocket, wholeRocketHeight } from "./WholeRocket.tsx";

/** A tube 1 m long and 60 mm across, corners at its ends only, with a block in it from 0.2 to 0.4 m. */
function rocket(): AssemblyModel {
  const body = new THREE.Group();
  body.rotation.x = -Math.PI / 2;
  const part = (id: string, geometry: THREE.BufferGeometry, x: number) => {
    const node = new THREE.Group();
    const mesh = new THREE.Mesh(geometry.translate(x, 0, 0));
    node.add(mesh);
    body.add(node);
    return [id, { id, node, meshes: [mesh] }] as const;
  };
  const parts = new Map([part("tube", new THREE.CylinderGeometry(0.03, 0.03, 1, 24).rotateZ(Math.PI / 2), 0.5), part("block", new THREE.BoxGeometry(0.2, 0.02, 0.02), 0.3)]);
  body.updateMatrixWorld(true);
  return { parts, bounds: () => new THREE.Box3(new THREE.Vector3(0, -0.03, -0.03), new THREE.Vector3(1, 0.03, 0.03)) } as unknown as AssemblyModel;
}

describe("the outline of a rocket", () => {
  it("runs the whole length, its middle too, and is where the part is for a part", () => {
    const all = profileOf(rocket())!;
    expect([all.from, all.to]).toEqual([expect.closeTo(0, 6), expect.closeTo(1, 6)]);
    expect([...all.top].every((v) => Math.abs(v - 0.03) < 1e-3)).toBe(true);
    expect([...all.bottom].every((v) => Math.abs(v + 0.03) < 1e-3)).toBe(true);
    const block = profileOf(rocket(), ["block"])!;
    expect([block.from, block.to]).toEqual([expect.closeTo(0.2, 6), expect.closeTo(0.4, 6)]);
    expect(profileOf(rocket(), ["nothing"])).toBeNull();
  });

  it("is the same with the parts pulled apart", () => {
    const model = rocket();
    model.parts.get("block")!.node.position.set(0.7, 0, 0);
    expect(profileOf(model, ["block"])!.from).toBeCloseTo(0.2, 6);
  });
});

describe("the room of the whole rocket in small", () => {
  // The views of the 1280, 1440 and 1536 px windows, and the panel in each.
  it("is never so little that it cannot be read: where the gizmo leaves less, the gizmo goes under it", () => {
    const [small, middle, large] = [637, 797, 893].map((w) => wholeSize(w, 312, rocket())!) as [NonNullable<ReturnType<typeof wholeSize>>, NonNullable<ReturnType<typeof wholeSize>>, NonNullable<ReturnType<typeof wholeSize>>];
    expect(small).toMatchObject({ w: 305, under: true });
    expect(10 + small.w).toBeLessThanOrEqual(637 - 312);
    for (const wide of [middle, large]) expect(wide).toMatchObject({ w: 330, under: false });
    expect(wholeSize(440, 312, rocket())).toBeNull();
  });
});

describe("the whole rocket in small", () => {
  const stations = [
    { id: "cg", label: "CG", x: 0.5, was: 0.45 },
    { id: "cp", label: "CP", x: 0.7 },
  ];
  const draw = (over: Partial<Parameters<typeof WholeRocket>[0]> = {}) => renderToStaticMarkup(<WholeRocket model={rocket()} width={228} part="block" stations={stations} span={[0.1, 0.6]} whole={false} onWhole={() => undefined} {...over} />);

  it("marks the balance at every width, where it was too, and what the view shows", () => {
    for (const width of [140, 228, 330]) {
      const html = draw({ width });
      expect(html.match(/data-testid="vp.whole-station"/g)).toHaveLength(2);
      expect(html).toContain(">CG<");
      expect(html).toContain(">CP<");
      expect(html).toContain("rw-asm-station__was");
    }
    // 200 px for 1 m, 14 px in: from 0.1 to 0.6 m.
    expect(draw()).toMatch(/data-testid="vp.whole-window" x="34(\.0\d*)?" y="1" width="100/);
    expect(wholeRocketHeight(rocket(), 228)).toBeCloseTo(30 + 12 + 46, 6);
  });

  it("keeps the marks off the frame of what the view shows, wherever that ends", () => {
    const html = draw({ span: [0.1, 0.5] });
    const frame = /data-testid="vp.whole-window"[^>]* y="([\d.]+)"[^>]* height="([\d.]+)"/.exec(html)!;
    const crosses = [...html.matchAll(/M[\d.]+ ([\d.]+)v/g)].map((m) => Number(m[1]));
    expect(crosses.length).toBeGreaterThanOrEqual(2);
    expect(Math.min(...crosses) - Number(frame[1]) - Number(frame[2])).toBeGreaterThanOrEqual(5);
  });

  it("has the way to all of it and back, and none where there is one way to look", () => {
    expect(draw()).toContain(">Fit all<");
    const all = draw({ whole: true });
    expect(all).toContain(">Show the part<");
    expect(all).not.toContain("vp.whole-window");
    expect(draw({ onWhole: undefined })).not.toContain("<button");
  });
});
