// @vitest-environment jsdom
/**
 * The Fabricate previews (R7.4, step 7.8): the 3D scene built from
 * `export.preview` meshes in millimetres and the request's placement, its
 * bounding-box probe against the dry run, the bed, origin and dimension
 * decor, the file layout, and the 1:1 outline read from the preview SVG.
 *
 * Bounds compare at f32 precision (the preview's positions are f32), on
 * meshes whose segment counts are multiples of 4, so the extents land on
 * axis vertices and equal the analytic radius.
 */
import { encodePreviewSolid } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { DEFAULT_PANEL } from "./model.ts";
import { dimensionLabels, previewCaption } from "./PartPreview.tsx";
import { CAPTION_PX, calloutMargins, circleOf, LEGEND_INSET, sheetFoot, layerLines, OutlineShapes, outlineCircles, parseOutlineSvg, pxPerMm, sheetView, subpaths } from "./OutlinePreview.tsx";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { previewRequest, solidsRequest } from "./previewFetch.ts";
import { BED_GRID_MAX_LINES, bedGridStep, bedMesh, buildPreviewScene, dimensionLines, filesOf, layoutFiles, partsWorldBox, solidBounds, type Vec3 } from "./previewScene.ts";
import { previewPose } from "./previewView.ts";

/** A closed ring (annulus) about +Z: `seg` segments, outer `r1`, inner `r0`, from z0 to z1, centred at (cx, cy). */
function ring(seg: number, r0: number, r1: number, z0: number, z1: number, cx = 0, cy = 0): { positions: number[]; indices: number[] } {
  const positions: number[] = [];
  for (let i = 0; i < seg; i++) {
    const a = (2 * Math.PI * i) / seg;
    const c = Math.cos(a);
    const s = Math.sin(a);
    // 4 per station: outer bottom, outer top, inner bottom, inner top.
    positions.push(cx + r1 * c, cy + r1 * s, z0, cx + r1 * c, cy + r1 * s, z1, cx + r0 * c, cy + r0 * s, z0, cx + r0 * c, cy + r0 * s, z1);
  }
  const indices: number[] = [];
  for (let i = 0; i < seg; i++) {
    const j = (i + 1) % seg;
    const [ob, ot, ib, it] = [4 * i, 4 * i + 1, 4 * i + 2, 4 * i + 3];
    const [ob2, ot2, ib2, it2] = [4 * j, 4 * j + 1, 4 * j + 2, 4 * j + 3];
    indices.push(ob, ob2, ot2, ob, ot2, ot); // outer wall
    indices.push(ib, it2, ib2, ib, it, it2); // inner wall
    indices.push(ot, ot2, it2, ot, it2, it); // top
    indices.push(ob, ib2, ob2, ob, ib, ib2); // bottom
  }
  return { positions, indices };
}

const f32 = (v: readonly number[]) => v.map((x) => Math.fround(x));

function solid(name: string, seg: number, r0: number, r1: number, z0: number, z1: number, cx = 0, cy = 0) {
  const m = ring(seg, r0, r1, z0, z1, cx, cy);
  return encodePreviewSolid(name, m.positions, m.indices);
}

describe("previewScene", () => {
  it("draws each solid in millimetres in its file's frame, so the probe's bounds are the dry run's at f32", () => {
    // The kit's forward ring in print placement: 94 mm across, 6 mm tall, centred, on z = 0.
    const ringFwd = solid("ring_fwd", 64, 19, 47, 0, 6);
    const scene = buildPreviewScene({ solids: [ringFwd], placement: "print", bedMm: [256, 256, 256] });
    const b = solidBounds(scene);
    expect(Object.keys(b)).toEqual(["ring_fwd"]);
    // The dry run reports [-47, -47, 0] to [47, 47, 6]; the drawn geometry matches at f32.
    expect(b["ring_fwd"]!.min).toEqual(f32([-47, -47, 0]));
    expect(b["ring_fwd"]!.max).toEqual(f32([47, 47, 6]));
    expect(scene.solids[0]!.layout).toEqual([0, 0, 0]);
    scene.dispose();
  });

  it("turns the file frame's +Z up into the world's +Y", () => {
    const tube = solid("body", 32, 48, 49, 0, 240);
    const scene = buildPreviewScene({ solids: [tube], placement: "print", bedMm: [256, 256, 256] });
    const w = partsWorldBox(scene);
    expect(w.min.y).toBeCloseTo(0, 4);
    expect(w.max.y).toBeCloseTo(240, 3);
    expect(w.max.x).toBeCloseTo(49, 4);
    expect(w.max.z).toBeCloseTo(49, 4);
    scene.dispose();
  });

  it("stands print placement on the dry run's bed, centred under the solids, as decor", () => {
    const scene = buildPreviewScene({ solids: [solid("ring_fwd", 32, 19, 47, 0, 6)], placement: "print", bedMm: [256, 220, 250] });
    const bed = scene.decor.getObjectByName("rw-fab-bed");
    expect(bed).toBeDefined();
    expect(scene.bedCentre).toEqual([0, 0, 0]);
    const plate = scene.decor.getObjectByName("rw-fab-bed-plate")!;
    const params = (plate as unknown as { geometry: { parameters: { width: number; height: number } } }).geometry.parameters;
    expect([params.width, params.height]).toEqual([256, 220]);
    // Decor is not a solid and not in the framed parts.
    expect(scene.solids.map((s) => s.name)).toEqual(["ring_fwd"]);
    expect(scene.decor.getObjectByName("rw-fab-origin")).toBeUndefined();
    scene.dispose();
  });

  it("draws a bounded number of grid lines at any bed size", () => {
    const lines = (bed: readonly number[]) => {
      const g = bedMesh(bed, [0, 0, 0]);
      let n = 0;
      g.traverse((o) => {
        if (o instanceof THREE.LineSegments) n += (o.geometry.getAttribute("position")?.count ?? 0) / 2;
      });
      return n;
    };
    // An ordinary bed keeps its 10 mm grid: 25 + 21 lines inside 256 x 220.
    expect(lines([256, 220, 250])).toBe(25 + 21);
    for (const bed of [[1e5, 1e5, 1e5], [1e11, 1e11, 1e11], [1e11, 0.5, 10], [Number.MAX_VALUE, 200, 200]]) {
      const n = lines(bed);
      expect(n, JSON.stringify(bed)).toBeLessThanOrEqual(2 * BED_GRID_MAX_LINES);
      expect(n, JSON.stringify(bed)).toBeGreaterThan(0);
    }
    expect(bedGridStep(256)).toBe(10);
    expect(bedGridStep(5000)).toBe(50);
    expect(bedGridStep(1e11) * BED_GRID_MAX_LINES).toBeGreaterThanOrEqual(1e11);
  });

  it("marks the origin in design placement and draws no bed", () => {
    // The nose in the body frame: x from the tip aft.
    const nose = solid("nose", 32, 45, 49, 0, 220);
    const scene = buildPreviewScene({ solids: [nose], placement: "design", bedMm: [256, 256, 256] });
    expect(scene.decor.getObjectByName("rw-fab-bed")).toBeUndefined();
    const origin = scene.decor.getObjectByName("rw-fab-origin");
    expect(origin?.position.toArray()).toEqual([0, 0, 0]);
    expect(scene.bedCentre).toBeNull();
    scene.dispose();
  });

  it("keeps the solids of one 3MF file where the file puts them, and lays separate files apart", () => {
    const a = solid("fins-1", 16, 0, 10, 0, 3, 0, 0);
    const b = solid("fins-2", 16, 0, 10, 0, 3, 30, 0);
    const one = buildPreviewScene({ solids: [a, b], placement: "print", files: [{ solids: ["fins-1", "fins-2"] }], bedMm: [256, 256, 256] });
    expect(one.solids.map((s) => s.layout)).toEqual([
      [0, 0, 0],
      [0, 0, 0],
    ]);
    one.dispose();
    // Two STL files, each centred on its own origin: drawn side by side, never overlapping.
    const c = solid("ring_fwd", 16, 19, 47, 0, 6);
    const d = solid("ring_aft", 16, 19, 47, 0, 6);
    const two = buildPreviewScene({ solids: [c, d], placement: "print", files: [{ solids: ["ring_fwd"] }, { solids: ["ring_aft"] }], bedMm: [256, 256, 256] });
    const [lc, ld] = two.solids.map((s) => s.layout) as [Vec3, Vec3];
    expect(ld[0] - lc[0]).toBeCloseTo(94 + 10, 9);
    // The probe still reads each file's own frame.
    expect(solidBounds(two)["ring_aft"]!.min).toEqual(f32([-47, -47, 0]));
    two.dispose();
    // Design placement reassembles: nothing moves.
    const design = buildPreviewScene({ solids: [c, d], placement: "design", files: [{ solids: ["ring_fwd"] }, { solids: ["ring_aft"] }], bedMm: null });
    expect(design.solids.every((s) => s.layout.every((v) => v === 0))).toBe(true);
    design.dispose();
  });

  it("groups solids into files in the dry run's order", () => {
    const s = (n: string) => solid(n, 8, 0, 1, 0, 1);
    expect(filesOf([s("a"), s("b"), s("c")], [{ solids: ["b", "a"] }])).toEqual([["b", "a"], ["c"]]);
    expect(filesOf([s("a")], undefined)).toEqual([["a"]]);
  });

  it("lays files in rows that wrap at the bed width, centred on the origin", () => {
    const box = (w: number, d: number) => ({ min: [-w / 2, -d / 2, 0] as Vec3, max: [w / 2, d / 2, 5] as Vec3 });
    expect(layoutFiles([box(50, 50)], 256)).toEqual([[0, 0, 0]]);
    const offs = layoutFiles([box(100, 40), box(100, 40), box(100, 40)], 256, 10);
    // Two fit in the first row (100 + 10 + 100 = 210), the third wraps.
    expect(offs[1]![1]).toBeCloseTo(offs[0]![1], 9);
    expect(offs[2]![1]).toBeLessThan(offs[0]![1]);
    const xs = offs.slice(0, 2).map((o) => o[0]);
    expect(xs[1]! - xs[0]!).toBeCloseTo(110, 9);
    // Centred: the first row spans -105 .. 105.
    expect(offs[0]![0] - 50).toBeCloseTo(-105, 9);
  });

  it("puts one dimension line along each axis of a single file, the box's length long", () => {
    const scene = buildPreviewScene({ solids: [solid("ring_fwd", 32, 19, 47, 0, 6)], placement: "print", bedMm: [256, 256, 256] });
    expect(scene.dimensions.map((d) => d.axis)).toEqual([0, 1, 2]);
    for (const d of scene.dimensions) expect(Math.abs(d.b[d.axis] - d.a[d.axis])).toBeCloseTo([94, 94, 6][d.axis]!, 4);
    expect(scene.decor.getObjectByName("rw-fab-dimensions")).toBeDefined();
    scene.dispose();
    const lines = dimensionLines({ min: [0, 0, 0], max: [10, 20, 30] }, 2);
    expect(lines[0]!.mid).toEqual([5, -2, 0]);
  });

  it("draws no dimension lines when asked not to or for several files", () => {
    const a = solid("a", 8, 0, 5, 0, 1);
    const b = solid("b", 8, 0, 5, 0, 1);
    const scene = buildPreviewScene({ solids: [a, b], placement: "print", files: [{ solids: ["a"] }, { solids: ["b"] }], bedMm: null });
    expect(scene.dimensions).toEqual([]);
    scene.dispose();
    const off = buildPreviewScene({ solids: [a], placement: "print", bedMm: null, dimensions: false });
    expect(off.dimensions).toEqual([]);
    off.dispose();
  });

  it("cuts the solids, never the decor, with a plane through their middle", () => {
    const scene = buildPreviewScene({ solids: [solid("ring_fwd", 32, 19, 47, 0, 6, 0, 10)], placement: "print", bedMm: [256, 256, 256] });
    // World z = -file y; the plane keeps the far half (world z <= -10), the camera's side goes.
    expect(scene.section.normal.toArray()).toEqual([0, 0, -1]);
    expect(scene.section.constant).toBeCloseTo(-10, 4);
    expect(scene.section.distanceToPoint(new THREE.Vector3(0, 0, -20))).toBeGreaterThan(0);
    expect(scene.parts.enabled).toBe(false);
    expect(scene.decor.parent).toBe(scene.frame);
    expect(scene.parts.children.length).toBe(1);
    scene.dispose();
  });

  it("frames print parts from above the bed and design parts with the assembly's presets", () => {
    expect(previewPose("iso", "print").up).toEqual([0, 1, 0]);
    expect(previewPose("iso", "print").dir[1]).toBeGreaterThan(0);
    expect(previewPose("top", "print").dir).toEqual([0, 1, 0]);
    expect(previewPose("front", "design").dir).toEqual([-1, 0, 0]);
  });
});

describe("preview request and wording", () => {
  it("asks for solids as STL for STL and STEP, keeps 3MF's layout, and asks DXF and SVG for the outline", () => {
    expect(previewRequest(["nose"], { ...DEFAULT_PANEL, format: "step" })?.format).toBe("stl");
    expect(previewRequest(["body"], { ...DEFAULT_PANEL, format: "3mf", merge: true })).toEqual({ format: "3mf", components: ["body"], merge: true });
    expect(previewRequest(["ring_fwd"], { ...DEFAULT_PANEL, format: "dxf" })?.format).toBe("dxf");
    expect(previewRequest([], DEFAULT_PANEL)).toBeNull();
  });

  it("leaves out what shapes no solid, so the 3D view and the thumbnails ask one question", () => {
    const judged = { ...DEFAULT_PANEL, bed: ["180", "180", "180"] as [string, string, string], minWall: "1.2" };
    for (const format of ["stl", "3mf", "step", "dxf"] as const) {
      expect(previewRequest(["body"], { ...judged, format })).toEqual(previewRequest(["body"], { ...DEFAULT_PANEL, format }));
      expect(previewRequest(["body"], { ...judged, format })).not.toHaveProperty("bed");
    }
    expect(previewRequest(["body"], { ...judged, tolerance: "0.05" })).toMatchObject({ tolerance: "0.05 mm" });
    expect(solidsRequest(["body"], { ...judged, format: "step" })).toEqual(previewRequest(["body"], { ...DEFAULT_PANEL, format: "stl" }));
    expect(solidsRequest(["body"], { ...judged, format: "dxf" })?.format).toBe("stl");
    // A custom part is asked as what it is written as, its bodies one solid in a STEP file and a flat one as its outline.
    expect(previewRequest([], { ...judged, format: "step", placement: "print" }, "sled")).toEqual({ format: "step", part: "sled" });
    expect(previewRequest([], { ...judged, format: "3mf", placement: "print" }, "sled")).toEqual({ format: "3mf", part: "sled", placement: "print" });
    expect(previewRequest([], { ...judged, format: "dxf", placement: "print" }, "plate")).toEqual({ format: "dxf", part: "plate" });
    expect(solidsRequest(["body"], { ...judged, format: "3mf" })).toEqual(previewRequest(["body"], { ...judged, format: "3mf" }));
  });

  it("captions the bed with the dry run's size, or the design origin", () => {
    expect(previewCaption("print", [256, 256, 256], true)).toBe("Print bed · 256 × 256 × 256 mm");
    expect(previewCaption("print", [256, 256, 256], false)).toContain("hidden");
    expect(previewCaption("design", [256, 256, 256], false)).toContain("origin at the nose tip");
  });

  it("labels the dimension lines with the dry run's size_mm, not the mesh's", () => {
    const s = { name: "body-merged", component_ids: ["body", "fins"], size_mm: [194.8, 224.925, 240], min_mm: [0, 0, 0], max_mm: [0, 0, 0], volume_mm3: 1, parts: 1, cuts: 0, tab_slots: 0 };
    expect(dimensionLabels(s)).toEqual(["X 194.8 mm", "Y 224.9 mm", "Z 240.0 mm"]);
    expect(dimensionLabels(undefined)).toEqual([]);
  });
});

/** The kit's forward ring as the sidecar's SVG writer draws it (R5.4). */
const RING_SVG = `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="94mm" height="94mm" viewBox="0 0 94 94">
 <path d="M 0,47 A 47,47 0 1 0 94,47 A 47,47 0 1 0 0,47 Z M 28,47 A 19,19 0 1 0 66,47 A 19,19 0 1 0 28,47 Z M 38,14 A 9,9 0 1 0 56,14 A 9,9 0 1 0 38,14 Z M 9.421162,63.5 A 9,9 0 1 0 27.421162,63.5 A 9,9 0 1 0 9.421162,63.5 Z M 66.578838,63.5 A 9,9 0 1 0 84.578838,63.5 A 9,9 0 1 0 66.578838,63.5 Z" fill="none" fill-rule="evenodd" stroke="#000" stroke-width="0.1"/>
</svg>`;

describe("OutlinePreview", () => {
  it("reads the outline and its four holes from the preview SVG", () => {
    const d = parseOutlineSvg(RING_SVG)!;
    expect(d.box).toEqual({ x: 0, y: 0, w: 94, h: 94 });
    expect(d.outlines).toHaveLength(1);
    expect(d.outlines[0]!.holes).toHaveLength(4);
    expect(circleOf(d.outlines[0]!.outer)).toEqual({ cx: 47, cy: 47, r: 47 });
    expect(circleOf(d.outlines[0]!.holes[2]!)).toEqual({ cx: 18.421162, cy: 63.5, r: 9 });
  });

  it("keeps each drawing where the sheet puts it when several parts share one SVG (finding A10)", () => {
    // As `export.preview` lays out the kit's two rings, 10 mm apart: the writer's own path in a translated group.
    const path = RING_SVG.slice(RING_SVG.indexOf("<path"), RING_SVG.indexOf("/>") + 2);
    const two = `<svg xmlns="http://www.w3.org/2000/svg" width="198mm" height="94mm" viewBox="0 0 198 94">
 <g transform="translate(0,0)">${path}</g>
 <g transform="translate(104,0)">${path}</g>
</svg>`;
    const d = parseOutlineSvg(two)!;
    expect(d.outlines.map((o) => [o.dx, o.dy])).toEqual([
      [0, 0],
      [104, 0],
    ]);
    // Centre lines and marks of the second ring are on the second ring.
    const c = outlineCircles(d);
    expect(c.outer).toEqual([
      { cx: 47, cy: 47, r: 47 },
      { cx: 151, cy: 47, r: 47 },
    ]);
    expect(c.marks.map((m) => Math.round(m.cx * 1e6) / 1e6)).toEqual([47, 47, 18.421162, 75.578838, 151, 151, 122.421162, 179.578838]);
    // Contours and fill are drawn in the moved group.
    const svg = renderToStaticMarkup(createElement("svg", null, createElement(OutlineShapes, { drawing: d })));
    expect(svg.match(/<g transform="translate\(104 0\)"/g)).toHaveLength(1);
    expect(svg.match(/<g transform="translate\(0 0\)"/g)).toHaveLength(1);
    // A transform the sheet cannot follow is not drawn in the wrong place.
    expect(parseOutlineSvg(two.replace("translate(104,0)", "rotate(90)"))).toBeNull();
    // Nested groups add up.
    const nested = parseOutlineSvg(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><g transform="translate(5 1)"><g transform="translate(2,3) translate(1)">${path}</g></g></svg>`)!;
    expect([nested.outlines[0]!.dx, nested.outlines[0]!.dy]).toEqual([8, 4]);
  });

  it("finds no circle in a path that is not one", () => {
    expect(circleOf("M 0,0 L 10,0 L 10,5 Z")).toBeNull();
    expect(subpaths("M 0,0 L 1,0 Z M 2,2 L 3,2 Z")).toHaveLength(2);
    expect(parseOutlineSvg("<p>not svg</p>")).toBeNull();
  });

  it("states the layers from the dry run's entity census", () => {
    const out = {
      path: "ring_fwd.dxf",
      bytes: 1,
      sha256: "0".repeat(64),
      files: [
        {
          path: "ring_fwd.dxf",
          bytes: 1,
          sha256: "0".repeat(64),
          entities: [
            { layer: "HOLES", kind: "CIRCLE", count: 4 },
            { layer: "OUTLINE", kind: "CIRCLE", count: 1 },
          ],
        },
      ],
    };
    expect(layerLines(out)).toEqual([
      { layer: "OUTLINE", text: "1 circle" },
      { layer: "HOLES", text: "4 circles" },
    ]);
    expect(layerLines(null)).toEqual([]);
  });

  it("scales the sheet to fit its box", () => {
    expect(pxPerMm({ w: 100, h: 50 }, 800, 800)).toBe(8);
    expect(pxPerMm({ w: 100, h: 200 }, 800, 800)).toBe(4);
  });

  // The drawing and its callouts on screen (px): the drawing box, the height line's label to its right, the width line below.
  const onScreen = (box: { x: number; y: number; w: number; h: number }, r: ReturnType<typeof sheetView>, m: ReturnType<typeof calloutMargins>) => {
    const x0 = (box.x - r.view.x) * r.scale;
    const y0 = (box.y - r.view.y) * r.scale;
    return { x0: x0 - m.left, y0: y0 - m.top, x1: x0 + box.w * r.scale + m.right, y1: y0 + box.h * r.scale + m.bottom };
  };
  const stage = { w: 820, h: 495 };
  /** The legend as one row in the sheet's foot, and as two rows when it wraps on a narrow sheet. */
  const legend = { w: 520, h: 26 };
  const BOXES = [
    ["a ring", { x: 0, y: 0, w: 94, h: 94 }],
    ["a fin", { x: 0, y: 0, w: 100, h: 84 }],
    ["a long strip", { x: 0, y: 0, w: 300, h: 20 }],
    ["a tall strip", { x: 0, y: 0, w: 20, h: 300 }],
    ["a ring off the origin", { x: -47, y: 12, w: 94, h: 94 }],
  ] as const;
  const SHEETS = [stage, { w: 1400, h: 900 }, { w: 1100, h: 620 }, { w: 640, h: 480 }, { w: 420, h: 300 }];

  it.each(BOXES)("keeps %s and its callouts above the foot's caption and legend, inside the sheet", (_, box) => {
    const m = calloutMargins("94.0 mm");
    for (const sheet of SHEETS) {
      for (const l of [legend, { w: 300, h: 48 }]) {
        const r = sheetView(box, sheet, l, m);
        const s = onScreen(box, r, m);
        const foot = sheet.h - sheetFoot(l);
        expect(s.x0, JSON.stringify(sheet)).toBeGreaterThanOrEqual(-1e-6);
        expect(s.x1).toBeLessThanOrEqual(sheet.w + 1e-6);
        expect(s.y0).toBeGreaterThanOrEqual(-1e-6);
        expect(s.y1, JSON.stringify([sheet, l])).toBeLessThanOrEqual(foot + 1e-6);
        // The viewBox has the stage's proportions, so one drawing millimetre is the same on both axes.
        expect(r.view.w / r.view.h).toBeCloseTo(sheet.w / sheet.h, 9);
      }
    }
  });

  it.each(BOXES)("centres %s itself, not its callouts, at every sheet size", (_, box) => {
    // The callouts reach further right and below than left and above: centring them would put the ring left of centre.
    const m = calloutMargins("94.0 mm");
    for (const sheet of SHEETS) {
      const r = sheetView(box, sheet, legend, m);
      const x0 = (box.x - r.view.x) * r.scale;
      const y0 = (box.y - r.view.y) * r.scale;
      expect(x0 + (box.w * r.scale) / 2, JSON.stringify(sheet)).toBeCloseTo(sheet.w / 2, 6);
      expect(y0 + (box.h * r.scale) / 2, JSON.stringify(sheet)).toBeCloseTo((sheet.h - sheetFoot(legend)) / 2, 6);
    }
  });

  it("gives the foot the caption's strip, or the legend's when it wraps taller", () => {
    expect(sheetFoot({ w: 0, h: 0 })).toBe(CAPTION_PX);
    expect(sheetFoot({ w: 120, h: 12 })).toBe(CAPTION_PX);
    expect(sheetFoot(legend)).toBe(26 + LEGEND_INSET.bottom + LEGEND_INSET.air);
    expect(sheetFoot({ w: 300, h: 48 })).toBe(48 + LEGEND_INSET.bottom + LEGEND_INSET.air);
  });
});
