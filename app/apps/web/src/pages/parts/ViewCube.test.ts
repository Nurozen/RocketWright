import { describe, expect, it } from "vitest";
import { cameraBasis } from "../../viewport/views.ts";
import { createPartsUi, DEFAULT_SECTION, STANDARD_VIEWS, standardPose } from "./partsUi.ts";
import { FACING, onScreen, outlineAt, viewOf } from "./ViewCube.tsx";
import { tagAt } from "./PartPicking.tsx";

describe("the view cube", () => {
  it("turns the named side to the viewer in each standard view, the right way up", () => {
    const normals = { front: [0, -1, 0], back: [0, 1, 0], right: [1, 0, 0], left: [-1, 0, 0], top: [0, 0, 1], bottom: [0, 0, -1] } as const;
    for (const [view, n] of Object.entries(normals)) {
      const basis = cameraBasis(standardPose(view as keyof typeof normals));
      const toViewer = onScreen(basis, n)[2];
      expect(toViewer, view).toBeGreaterThan(0.999);
      expect(viewOf(basis)).toBe(view);
      for (const [other, m] of Object.entries(normals)) if (other !== view) expect(onScreen(basis, m)[2], `${other} in ${view}`).toBeLessThan(FACING);
      // Front, back, left and right stand on the part's -Z.
      if (!["top", "bottom"].includes(view)) expect(onScreen(basis, [0, 0, 1])[1], view).toBeCloseTo(-1);
    }
    const iso = cameraBasis(standardPose("iso"));
    for (const f of ["front", "right", "top"] as const) expect(onScreen(iso, normals[f])[2]).toBeGreaterThan(FACING);
    expect(viewOf(iso)).toBe("iso");
    expect(STANDARD_VIEWS).toHaveLength(7);
  });

  it("knows a part the person has turned from a standard view", () => {
    const p = standardPose("front");
    expect(viewOf(cameraBasis({ ...p, dir: [0.2, 0, 0.98] }))).toBeNull();
  });

  it("measures its outline: a square from the front, wider seen by a corner", () => {
    const front = cameraBasis(standardPose("front"));
    expect(outlineAt(front, 1, 0, 28)).toBeCloseTo(28);
    expect(outlineAt(cameraBasis(standardPose("iso")), 1, 0, 28)).toBeGreaterThan(28);
  });
});

describe("the page's view state", () => {
  it("asks for the same view again after a turn, and starts another axis from its middle", () => {
    const ui = createPartsUi();
    let told = 0;
    const off = ui.subscribe(() => told++);
    ui.look("top");
    const first = ui.get().pose;
    ui.look("top");
    expect(ui.get().pose).toEqual(first);
    expect(ui.get().pose).not.toBe(first);
    ui.setSection({ on: true, at: 12 });
    ui.setSection({ flip: true });
    expect(ui.get().section).toEqual({ on: true, axis: "y", at: 12, flip: true });
    ui.setSection({ axis: "x" });
    expect(ui.get().section).toMatchObject({ axis: "x", at: null });
    expect(told).toBe(5);
    off();
    ui.fold(true);
    expect(told).toBe(5);
    expect(DEFAULT_SECTION.on).toBe(false);
  });
});

describe("the words of a mark on the part", () => {
  it("hang up and to the right of it, to the left near the edge, and past the view's name", () => {
    const chip = { right: 200, bottom: 50 };
    expect(tagAt({ x: 300, y: 300 }, 900, chip)).toEqual({ x: 330, y: 262 });
    expect(tagAt({ x: 700, y: 300 }, 900, chip)).toEqual({ x: 670, y: 262 });
    expect(tagAt({ x: 100, y: 75 }, 640, chip)).toEqual({ x: 220, y: 37 });
    // Longer words turn sooner, and not where the left has no room for them either.
    expect(tagAt({ x: 560, y: 300 }, 900, chip)).toEqual({ x: 590, y: 262 });
    expect(tagAt({ x: 560, y: 300 }, 900, chip, 330)).toEqual({ x: 530, y: 262 });
    expect(tagAt({ x: 100, y: 75 }, 540, chip, 330)).toEqual({ x: 220, y: 37 });
    // It stays in the view.
    expect(tagAt({ x: 300, y: 10 }, 900, chip)).toEqual({ x: 330, y: 32 });
  });
});
