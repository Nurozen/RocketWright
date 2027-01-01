// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import { dist } from "../geom.ts";
import { emptySketch, type P2 } from "../model.ts";
import { boxOf, drawIn, MOST, moved, runOf, type FileCurve, type FileDrawing } from "./curves.ts";
import { readDxf } from "./dxf.ts";
import { readDrawing } from "./read.ts";
import { readSvg } from "./svg.ts";

const dxf = (entities: string, more = ""): string => `${more}0\nSECTION\n2\nENTITIES\n${entities.trim().split(/\s+/).join("\n")}\n0\nENDSEC\n0\nEOF\n`;
const svg = (inside: string, head = 'width="100mm" height="50mm" viewBox="0 0 100 50"'): FileDrawing => readSvg(`<svg xmlns="http://www.w3.org/2000/svg" ${head}>${inside}</svg>`);
const kinds = (d: FileDrawing): string[] => d.curves.map((c) => c.type);
const near = (p: P2 | undefined, x: number, y: number): void => {
  expect(p![0]).toBeCloseTo(x, 6);
  expect(p![1]).toBeCloseTo(y, 6);
};
const only = <T extends FileCurve["type"]>(d: FileDrawing, type: T): Extract<FileCurve, { type: T }> => {
  expect(kinds(d)).toEqual([type]);
  return d.curves[0] as Extract<FileCurve, { type: T }>;
};

describe("a DXF drawing", () => {
  it("gives its lines, circles and arcs as they are, and says what its unit is", () => {
    const inches = "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1027\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n";
    const got = readDxf(dxf("0 LINE 8 0 10 1 20 2 11 4 21 6 0 CIRCLE 10 5 20 5 40 2.5 0 ARC 10 0 20 0 40 10 50 270 51 0", inches));
    expect(got.unit).toBe(25.4);
    expect(got.curves.slice(0, 2)).toEqual([{ type: "line", a: [1, 2], b: [4, 6] }, { type: "circle", center: [5, 5], radius: 2.5 }]);
    const arc = got.curves[2] as Extract<FileCurve, { type: "arc" }>;
    near(arc.a, 0, -10);
    near(arc.b, 10, 0);
    expect([got.off, got.left]).toEqual([0, []]);
    expect(readDxf(dxf("0 LINE 10 0 20 0 11 1 21 0")).unit).toBeNull();
  });

  it("follows a polyline's bulges to either side, and closes it", () => {
    const got = readDxf(dxf("0 LWPOLYLINE 90 4 70 1 10 0 20 0 10 20 20 0 42 1 10 20 20 10 10 0 20 10 42 -0.5"));
    expect(kinds(got)).toEqual(["line", "arc", "line", "arc"]);
    // A half circle to the right, from below to above; then one that bows inwards.
    const [, half, , inward] = got.curves as [never, Extract<FileCurve, { type: "arc" }>, never, Extract<FileCurve, { type: "arc" }>];
    near(half.center, 20, 5);
    expect(Math.max(...runOf(half).map((p) => p[0]))).toBeCloseTo(25, 6);
    expect(Math.max(...runOf(inward).map((p) => p[0]))).toBeCloseTo(2.5, 2);
    // The same as the older kind of polyline has it.
    const old = readDxf(dxf("0 POLYLINE 66 1 70 1 0 VERTEX 10 0 20 0 0 VERTEX 10 20 20 0 42 1 0 VERTEX 10 20 20 10 0 VERTEX 10 0 20 10 42 -0.5 0 SEQEND"));
    expect(old.curves).toEqual(got.curves);
  });

  it("puts a block where it is placed, turned, mirrored and in rows", () => {
    const block = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nSLOT\n10\n1\n20\n0\n0\nARC\n10\n1\n20\n0\n40\n2\n50\n0\n51\n90\n0\nENDBLK\n0\nENDSEC\n";
    const got = readDxf(dxf("0 INSERT 2 SLOT 10 10 20 0 50 90 0 INSERT 2 SLOT 10 0 20 0 41 -1 0 INSERT 2 SLOT 10 0 20 0 70 3 44 5 0 INSERT 2 LOST 10 0 20 0", block));
    const arcs = got.curves as Extract<FileCurve, { type: "arc" }>[];
    expect(arcs).toHaveLength(5);
    near(arcs[0]!.center, 10, 0);
    near(arcs[0]!.a, 10, 2);
    near(arcs[0]!.b, 8, 0);
    // Mirrored, it still goes against the clock.
    near(arcs[1]!.a, 0, 2);
    near(arcs[1]!.b, -2, 0);
    expect(arcs.slice(2).map((a) => a.center[0])).toEqual([0, 5, 10]);
    expect(got.left).toEqual(["1 block"]);
  });

  it("keeps an ellipse, and makes a piece of one and a spline follow their curves closely", () => {
    const whole = only(readDxf(dxf("0 ELLIPSE 10 5 20 5 11 0 21 10 40 0.4 41 0 42 6.283185307179586")), "ellipse");
    near(whole.major, 5, 15);
    expect(whole.minor).toBeCloseTo(4, 9);
    const piece = readDxf(dxf("0 ELLIPSE 10 0 20 0 11 10 21 0 40 0.5 41 0 42 1.5707963267948966"));
    const s = only(piece, "spline");
    near(s.through[0], 10, 0);
    near(s.through.at(-1), 0, 5);
    for (const [x, y] of runOf(s)) expect(Math.abs(Math.hypot(x / 10, y / 5) - 1)).toBeLessThan(1e-3);
    expect(piece.off).toBeGreaterThan(0);
    expect(piece.off).toBeLessThan(4e-3);
    expect(s.through.length).toBeLessThan(15);
    // Rational, of the second degree: a quarter of a circle.
    const w = Math.SQRT1_2;
    const nurbs = only(readDxf(dxf(`0 SPLINE 70 4 71 2 72 6 73 3 40 0 40 0 40 0 40 1 40 1 40 1 41 1 41 ${w} 41 1 10 10 20 0 10 10 20 10 10 0 20 10`)), "spline");
    for (const p of runOf(nurbs)) expect(Math.hypot(...p)).toBeCloseTo(10, 2);
    // A corner in it stays one.
    const cornered = readDxf(dxf("0 SPLINE 70 0 71 2 40 0 40 0 40 0 40 1 40 1 40 2 40 2 40 2 10 0 20 0 10 5 20 5 10 10 20 0 10 15 20 -5 10 10 20 -10"));
    expect(kinds(cornered)).toEqual(["spline", "spline"]);
    expect(only(readDxf(dxf("0 SPLINE 71 3 74 3 11 0 21 0 11 5 21 5 11 9 21 0")), "spline").through).toEqual([[0, 0], [5, 5], [9, 0]]);
  });

  it("counts what a sketch cannot take, leaves the sheet of the layout alone, and refuses what is no drawing", () => {
    const got = readDxf(dxf("0 LINE 10 0 20 0 11 1 21 0 0 TEXT 1 A 0 MTEXT 1 B 0 DIMENSION 2 D 0 LINE 67 1 10 0 20 0 11 9 21 9"));
    expect(kinds(got)).toEqual(["line"]);
    expect(got.left).toEqual(["2 texts", "1 dimension"]);
    expect(readDxf(dxf("0 LINE 10 0 20 0 11 1 21 0 0 HATCH 0 HATCH 0 MESH 0 MESH 0 3DFACE 0 3DFACE")).left).toEqual(["2 hatches", "2 3D meshes", "2 3D faces"]);
    expect(() => readDxf("hello\nthere")).toThrow("This is not a DXF drawing.");
    expect(() => readDxf("AutoCAD Binary DXF\r\n\x1a\0")).toThrow(/binary DXF/);
  });
});

describe("a DXF drawing some program wrote", () => {
  it("ends where it says, whatever is after it", () => {
    const text = dxf("0 LINE 10 0 20 0 11 1 21 0");
    for (const end of ["\n", "\n\n", "\n\n\n", "  \n\nleft over\nby a program\nhere\n", "\u001a"]) expect(kinds(readDxf(text + end)), JSON.stringify(end)).toEqual(["line"]);
    // Cut off, with blank lines after it.
    for (const end of ["", "\n", "\n\n", "\n\n\n"]) expect(kinds(readDxf(text.replace("0\nEOF\n", "") + end)), JSON.stringify(end)).toEqual(["line"]);
  });

  it("is followed to a hundredth of a millimetre, whatever its unit is", () => {
    const bow = dxf("0 SPLINE 71 3 40 0 40 0 40 0 40 0 40 1 40 1 40 1 40 1 10 0 20 0 10 100 20 90 10 200 20 -90 10 300 20 0");
    const mm = readDxf(bow, 1);
    expect(mm.off).toBeLessThan(0.01);
    const inches = readDxf(bow, 25.4);
    expect(inches.off * 25.4).toBeLessThan(0.01);
    expect(only(inches, "spline").through.length).toBeGreaterThan(only(mm, "spline").through.length);
  });

  it("is refused at once where one thing of it goes on for ever", { timeout: 60_000 }, () => {
    const n = 40_000;
    const knots = Array.from({ length: n - 2 }, (_, i) => `40 ${i}`).join(" ");
    const points = Array.from({ length: n }, (_, i) => `10 ${i} 20 ${i % 2}`).join(" ");
    expect(() => readDxf(dxf(`0 SPLINE 70 0 71 3 40 0 40 0 40 0 ${knots} 40 ${n - 3} 40 ${n - 3} 40 ${n - 3} ${points}`))).toThrow("more than 6,000 points");
    expect(() => svg(`<path d="M0 0${"c1 1 2 -1 3 0".repeat(n)}"/>`)).toThrow("more than 6,000 points");
    const block = `0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nLWPOLYLINE\n${"10\n0\n20\n0\n".repeat(n)}0\nENDBLK\n0\nENDSEC\n`;
    expect(() => readDxf(dxf("0 INSERT 2 A 70 30000 71 30000", block))).toThrow("It has more than 1,000,000 things in it");
  });

  it("leaves out a curve that is not flat", () => {
    expect(readDxf(dxf("0 LINE 10 0 20 0 11 1 21 0 0 CIRCLE 10 0 20 0 40 5 210 1 220 0 230 0")).left).toEqual(["1 tilted curve"]);
  });
});

describe("an SVG picture", () => {
  it("follows a gently bent curve as closely as any, and knows an arc of any turn", () => {
    const wide = 'width="400mm" height="200mm" viewBox="0 0 400 200"';
    for (const d of ["M0 100C80 92 200 75 300 75", "M0 100C100 97 200 102 300 100"]) {
      const got = svg(`<path d="${d}"/>`, wide);
      expect(kinds(got), d).toEqual(["spline"]);
      expect(got.off).toBeLessThanOrEqual(0.01);
    }
    for (const deg of [5, 30, 60, 90]) {
      const [r, by] = [150, (deg * Math.PI) / 180];
      const k = (4 / 3) * Math.tan(by / 4) * r;
      const on = (t: number): P2 => [r * Math.cos(t), r * Math.sin(t)];
      const d = [0, 1, 2].map((i) => {
        const [s, e] = [by * i, by * (i + 1)];
        const [p, q] = [on(s), on(e)];
        return `C${[p[0] - k * Math.sin(s), p[1] + k * Math.cos(s), q[0] + k * Math.sin(e), q[1] - k * Math.cos(e), ...q].map((v) => v.toFixed(3)).join(" ")}`;
      });
      const arc = only(svg(`<path d="M150 0${d.join("")}"/>`, wide), "arc");
      expect(Math.hypot(...arc.center), String(deg)).toBeLessThan(0.5);
      expect(Math.abs(dist(arc.center, arc.a) - r), String(deg)).toBeLessThan(0.5);
    }
  });

  it("has what it declares put in, and passes over what nobody declared where nothing is read", () => {
    const own = (of: string, inside: string): FileDrawing =>
      readSvg(`<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
<!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
${of}]><svg xmlns:x="&ns_extend;" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">${inside}</svg>`);
    expect(kinds(own("", '<path id="A &amp; B" d="M0 0L5 0"/>'))).toEqual(["line"]);
    expect(kinds(own("", '<path x:what="&lost;" d="M0 0L5 0"/>'))).toEqual(["line"]);
    expect(kinds(own("<!ENTITY off 'display:none'>\n<!ENTITY way \"M0 0L5 0L5 5\">\n", '<path style="&off;" d="M0 0L5 0"/><path d="&way;"/>'))).toEqual(["line", "line"]);
    expect(() => own("", '<path d="&way;"/>')).toThrow('&way; in its "d" is not text that it declares');
    // One made of others made of others is not followed.
    const bomb = Array.from({ length: 40 }, (_, i) => `<!ENTITY a${i + 1} "${`&a${i};`.repeat(10)}">`).join("");
    expect(() => own(`<!ENTITY a0 "M0 0L1 1">${bomb}`, '<path d="&a40;"/>')).toThrow("&a40;");
    expect(() => own(`<!ENTITY a "${"1".repeat(4000)}">`, `<path d="${"&a;".repeat(1_000_000)}"/>`)).toThrow("too long with its entities put in");
  });

  it("is as large as it says, with y going up", () => {
    const got = svg('<path d="M10 10h20v-5l-20 0z"/>');
    expect(kinds(got)).toEqual(["line", "line", "line", "line"]);
    near((got.curves[0] as { a: P2 }).a, 10, -10);
    near((got.curves[1] as { b: P2 }).b, 30, -5);
    // Twice as large as it is drawn, and in pixels where it has no size.
    near((svg('<line x2="10" y2="0"/>', 'width="20cm" viewBox="0 0 100 50"').curves[0] as { b: P2 }).b, 20, 0);
    near((svg('<line x2="96" y2="0"/>', "").curves[0] as { b: P2 }).b, 25.4, 0);
  });

  it("knows circles and arcs that are drawn as Béziers", () => {
    const k = 0.5522847498;
    const c = (a: string): string => a.replaceAll("k", String(k)).replace(/[\d.]+/g, (n) => String(Number(n)));
    const circle = only(svg(`<path transform="translate(20 20) scale(10)" d="${c(`M1 0C1 ${k} ${k} 1 0 1C-${k} 1-1 ${k}-1 0C-1-${k}-${k}-1 0-1C${k}-1 1-${k} 1 0z`)}"/>`), "circle");
    near(circle.center, 20, -20);
    expect(circle.radius).toBeCloseTo(10, 2);
    const arc = only(svg('<path d="M10 0A10 10 0 0 1 0 10"/>'), "arc");
    near(arc.center, 0, 0);
    near(arc.a, 0, -10);
    near(arc.b, 10, 0);
    // The long way round, and with its flags run together.
    const round = only(svg('<path d="M10 0a10 10 0 10-10 10"/>'), "arc");
    near(round.center, 0, 0);
    expect(boxOf([round])!.min).toEqual([expect.closeTo(-10, 1), expect.closeTo(-10, 1)]);
    expect(boxOf([round])!.max).toEqual([expect.closeTo(10, 1), expect.closeTo(10, 1)]);
  });

  it("makes smooth curves one spline that stops at a corner", () => {
    const got = svg('<path d="M0 0C5 10 15 10 20 0S35-10 40 0C40 10 50 10 50 0"/>');
    expect(kinds(got)).toEqual(["spline", "spline"]);
    const [wave] = got.curves as [Extract<FileCurve, { type: "spline" }>];
    expect(wave.closed).toBe(false);
    near(wave.through[0], 0, 0);
    near(wave.through.at(-1), 40, 0);
    expect(got.off).toBeLessThan(0.013);
    const egg = only(svg('<path d="M0 0C0 20 30 20 30 0C30-30 0-30 0 0z"/>'), "spline");
    expect(egg.closed).toBe(true);
    // A drop comes to a point where it closes.
    expect(only(svg('<path d="M20 0C40 20 30 30 20 30S0 20 20 0z"/>'), "spline").closed).toBe(false);
  });

  it("takes the basic shapes through their groups, and names what it leaves", () => {
    const got = svg('<defs><circle r="3"/></defs><g transform="translate(10 0)"><g transform="rotate(90)"><rect x="0" y="0" width="20" height="10" rx="2"/></g></g><polygon points="0,0 4,0 4,4"/><ellipse cx="50" cy="20" rx="10" ry="4"/><circle style="display:none" r="1"/><text>Hi</text><use href="#x"/>');
    expect(kinds(got)).toEqual(["line", "line", "line", "line", "arc", "arc", "arc", "arc", "line", "line", "line", "ellipse"]);
    expect(boxOf(got.curves.slice(0, 8))).toMatchObject({ min: [expect.closeTo(0, 6), expect.closeTo(-20, 6)], max: [expect.closeTo(10, 6), expect.closeTo(0, 6)] });
    expect(got.left).toEqual(["1 text", "1 copy of a symbol"]);
    expect(svg('<path d="M0 0H4"/><use href="#x"/><use href="#x"/><foreignObject/><foreignObject/><image/><image/>').left).toEqual(["2 copies of a symbol", "2 pieces of another document", "2 pictures"]);
    // Leaning, a circle is an ellipse.
    const leaning = only(svg('<circle cx="0" cy="0" r="10" transform="skewX(30)"/>'), "ellipse");
    expect(dist(leaning.center, leaning.major) * leaning.minor).toBeCloseTo(100, 6);
    expect(() => readSvg("<html/>")).toThrow(/not an SVG/);
  });
});

describe("a drawing brought into a sketch", () => {
  it("has its ends together, nothing twice, and nothing said of it", () => {
    const box = readDxf(dxf("0 LINE 10 0 20 0 11 10 21 0 0 LINE 10 10.0000001 20 0 11 10 21 5 0 LINE 10 10 20 5 11 0 21 0 0 LINE 10 10 20 0 11 0 21 0 0 CIRCLE 10 5 20 2 40 1 0 CIRCLE 10 5 20 2 40 1"));
    const f = drawIn(emptySketch({ plane: "xy" }), box.curves.map((c) => moved(c, 25.4, [1, 0])), true).fields;
    expect(f.entities.filter((e) => e.type === "point")).toHaveLength(4);
    expect(f.entities.filter((e) => e.type === "line")).toHaveLength(3);
    expect(f.entities.filter((e) => e.type === "circle")).toMatchObject([{ radius: 25.4, construction: true }]);
    expect([f.constraints, f.dimensions, f.shapes]).toEqual([[], [], []]);
    expect(f.entities[0]).toMatchObject({ at: [1, 0] });
  });

  it("keeps an arc that goes all the way round, counts what is too small to draw, and leaves no point behind", () => {
    const at = (deg: number, r = 10): P2 => [r * Math.cos((deg * Math.PI) / 180), r * Math.sin((deg * Math.PI) / 180)];
    const got = drawIn(
      emptySketch({ plane: "xy" }),
      [
        { type: "arc", center: [0, 0], a: at(0), b: at(-0.001) },
        { type: "arc", center: [50, 0], a: [60, 0], b: [60, 1e-4] },
        { type: "line", a: [80, 0], b: [80, 1e-4] },
        { type: "circle", center: [90, 0], radius: 1e-4 },
        { type: "ellipse", center: [95, 0], major: [99, 0], minor: 1e-4 },
      ],
      false,
    );
    expect(got.small).toBe(4);
    expect(got.fields.entities.map((e) => e.type)).toEqual(["point", "circle"]);
    expect(got.fields.entities[1]).toMatchObject({ radius: 10 });
  });

  it("is refused where there is nothing in it, or far too much", () => {
    expect(() => readDrawing("a.dxf", dxf("0 TEXT 1 A"))).toThrow("There is no curve in it a sketch can take, only 1 text.");
    expect(() => readDrawing("a.png", "")).toThrow("Choose a DXF or an SVG file.");
    const many = Array.from({ length: MOST + 1 }, (_, i) => `0 LINE 10 ${i} 20 0 11 ${i} 21 1`).join(" ");
    expect(() => readDrawing("a.DXF", dxf(many))).toThrow(/^It has 1,501 curves, and a sketch takes 1,500 at the most/);
  });
});
