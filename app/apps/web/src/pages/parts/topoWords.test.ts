import type { PartMeshFile } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { boxMesh } from "../../viewport/topoFixture.ts";
import { areaText, inUnits, lengthText, massText, pointText, volumeText } from "./partUnits.ts";
import { faceWords, topoWords } from "./topoWords.ts";

describe("faceWords", () => {
  it.each([
    ['flat face of "Battery walls" from `l80`, facing -Y', "Battery walls", "front face"],
    ['flat face of "Extrude plate", facing +Z', "Extrude plate", "top face"],
    ['flat face of "First flat" from `l21`, facing (0.5, 0, 0.866), a copy', "First flat", "sloped face, copied"],
    ['round face of "Rails" from `c23`, diameter 11 mm', "Rails", "round face, diameter 11 mm"],
    ['round of "Fillet edges", radius 1 mm', "Fillet edges", "round, radius 1 mm"],
    ['cut face of "Edge cut", facing +X', "Edge cut", "cut, right face"],
    ['curved face of "The "inner" wall" from `s9`', 'The "inner" wall', "curved face"],
    ["Body 1, side 2", null, "Body 1, side 2"],
  ])("%s", (label, feature, noun) => {
    expect(faceWords(label)).toEqual({ feature, noun });
  });
});

describe("topoWords", () => {
  const relabel = (mesh: PartMeshFile, labels: Record<string, string>): PartMeshFile => ({ ...mesh, faces: mesh.faces.map((f) => ({ ...f, label: labels[f.name] ?? f.label })) });
  const base = boxMesh([0, 0, 0], [1, 1, 1], "Slab");
  const at = (list: readonly { name: string }[], name: string) => list.findIndex((x) => x.name === name);

  it("words an edge by the faces that meet there, and never shows a stored name", () => {
    const mesh = relabel(base.mesh, { "Slab/x1": 'round face of "Post" from `c9`, diameter 6 mm' });
    const words = topoWords([{ body: "f4", mesh }], { features: [{ id: "f4", name: "Slab" }, { id: "f9", name: "Post" }, { id: "f12", name: "Posts" }], bodyName: () => "Slab" });
    const edge = (name: string) => words.of({ kind: "edge", body: "f4", index: at(mesh.edges, name), name });
    expect(edge("Slab/ex01")).toEqual({ maker: "f4", text: "Slab · edge between the front and top faces" });
    expect(edge("Slab/ey11")).toEqual({ maker: "f9", text: "Post · edge of the round face, at Slab" });
    expect(words.of({ kind: "vertex", body: "f4", index: at(mesh.vertices, "Slab/v001"), name: "Slab/v001" }).text).toBe("Slab · corner between the left, front and top faces");
    expect(words.of({ kind: "vertex", body: "f4", index: at(mesh.vertices, "Slab/v101"), name: "Slab/v101" }).text).toBe("Post · corner of the round face, at Slab");
    expect(words.of({ kind: "body", body: "f4", index: 0, name: "f4" })).toEqual({ maker: "f4", text: "Slab · whole body" });
    for (const kind of ["face", "edge", "vertex"] as const)
      for (let i = 0; i < 6; i++) expect(words.of({ kind, body: "f4", index: i, name: "x" }).text).not.toMatch(/`|\/|:/);
  });
});

/** One body of several blocks, each a feature's; blocks of one name are one feature's. */
function join(...blocks: [string, readonly number[], readonly number[]][]): PartMeshFile {
  const out = { positions: [] as number[], normals: [] as number[], triangles: [] as number[], faces: [] as PartMeshFile["faces"], edges: [] as PartMeshFile["edges"], vertices: [] as PartMeshFile["vertices"] };
  blocks.forEach(([name, min, max], i) => {
    const { mesh } = boxMesh(min, max, name);
    const [v, t] = [out.positions.length / 3, out.triangles.length / 3];
    out.positions.push(...mesh.positions);
    out.normals.push(...mesh.normals);
    out.triangles.push(...[...mesh.triangles].map((k) => k + v));
    out.faces.push(...mesh.faces.map((f) => ({ ...f, name: `${i}/${f.name}`, firstTriangle: f.firstTriangle + t })));
    out.edges.push(...mesh.edges.map((e) => ({ ...e, name: `${i}/${e.name}` })));
    out.vertices.push(...mesh.vertices.map((x) => ({ ...x, name: `${i}/${x.name}` })));
  });
  return { ...out, positions: new Float32Array(out.positions), normals: new Float32Array(out.normals), triangles: new Uint32Array(out.triangles) };
}

describe("the narrow face beside an edge", () => {
  const { mesh } = boxMesh([0, 0, 0], [70, 2, 20], "Walls");
  // The inner top edge is rounded by 1 mm already: a slope stands in for the round.
  const rounded = { ...mesh, positions: mesh.positions.map((v, i) => (i % 3 === 1 && v === 2 && mesh.positions[i + 1] === 20 ? 1 : v)) };
  const words = (m: PartMeshFile) => topoWords([{ body: "f1", mesh: m }], { features: [{ id: "f1", name: "Walls" }], bodyName: () => "Walls" });

  it("is measured across, to the edge on its other side", () => {
    const [near, far] = [mesh.edges.find((e) => e.name === "Walls/ex01")!, mesh.edges.find((e) => e.name === "Walls/ex11")!];
    expect([...near.points].filter((_, i) => i % 3 === 1)).toEqual([0, 0]);
    expect(words(mesh).tightAt([35, 0, 20])).toEqual({ noun: "top face", wide: 2, across: far.name, beside: null });
  });

  it("says which feature took the rest of it", () => {
    const at = (name: string) => rounded.edges.findIndex((e) => e.name === name);
    const edges = rounded.edges.map((e, i) => (i === at("Walls/ex11") ? { ...e, points: new Float32Array(e.points).map((v, k) => (k % 3 === 1 ? 1 : v)) } : e));
    const faces = rounded.faces.map((f) => (f.name === "Walls/y1" ? { ...f, label: 'round of "Wall tops, inside", radius 1 mm' } : f));
    const m = { ...rounded, positions: new Float32Array(rounded.positions), edges, faces };
    expect(words(m).tightAt([35, 0, 20])).toEqual({ noun: "top face", wide: 1, across: "Walls/ex11", beside: "Wall tops, inside" });
  });
});

describe("a wall", () => {
  const mesh = join(["Plate", [0, -29, -3], [150, 29, 0]], ["Walls", [78, -20, 0], [148, -18, 20]], ["Walls", [78, 18, 0], [148, 20, 20]]);
  const words = topoWords([{ body: "f1", mesh }], { features: [{ id: "f1", name: "Plate" }, { id: "f2", name: "Walls" }], bodyName: () => "Plate" });
  const face = (name: string) => ({ kind: "face", body: "f1", index: mesh.faces.findIndex((f) => f.name === name), name }) as const;
  const edge = (name: string) => ({ kind: "edge", body: "f1", index: mesh.edges.findIndex((e) => e.name === name), name }) as const;

  it("has an outer and an inner side by where it stands on the part, whichever way it looks", () => {
    expect(["1/Walls/y0", "1/Walls/y1", "2/Walls/y0", "2/Walls/y1", "1/Walls/x1", "1/Walls/z1"].map((n) => words.of(face(n)).text)).toEqual(["Walls · outer face", "Walls · inner face", "Walls · inner face", "Walls · outer face", "Walls · end face", "Walls · top face"]);
    // A plate is none, however thin it lies.
    expect(words.of(face("0/Plate/y0")).text).toBe("Plate · front face");
    expect(words.of(edge("1/Walls/ex01")).text).toBe("Walls · top outer edge");
  });

  it("is told from its twin in a list", () => {
    expect([edge("1/Walls/ex01"), edge("2/Walls/ex11")].map(words.full)).toEqual(["Walls · top outer edge, −Y side", "Walls · top outer edge, +Y side"]);
    expect(words.full(face("0/Plate/z1"))).toBe("Plate · top face");
  });
});

describe("the feature that made it", () => {
  it("is the pattern for a copy, once the session has said so", () => {
    const { mesh } = boxMesh([0, 0, 0], [1, 1, 1], "Post");
    const features = [{ id: "f4", name: "Post" }, { id: "f9", name: "Posts" }];
    const face = { kind: "face", body: "f4", index: 0, name: "Post/x0" } as const;
    expect(topoWords([{ body: "f4", mesh }], { features, bodyName: () => "Post" }).of(face).maker).toBe("f4");
    const told = topoWords([{ body: "f4", mesh }], { features, bodyName: () => "Post", makers: { "Post/x0": "f9" } });
    expect(told.of(face)).toEqual({ maker: "f9", text: "Post · left face" });
    // An edge belongs to the last of the features that meet there.
    const edge = mesh.edges.findIndex((e) => e.name === "Post/ez00");
    expect(told.of({ kind: "edge", body: "f4", index: edge, name: "" }).maker).toBe("f9");
  });
});

describe("the project's units", () => {
  it("scales the session's millimetres and keeps what they say", () => {
    expect(lengthText(150, "mm")).toBe("150 mm");
    expect(lengthText(25.4, "in")).toBe("1 in");
    expect(areaText(1330, "mm")).toBe("1,330 mm²");
    expect(lengthText(-1250.5, "mm")).toBe("-1,250.5 mm");
    expect(massText(1.2345, "mm")).toBe("1,234.5 g");
    expect(pointText([1500, 999, 0], "mm")).toBe("1,500, 999, 0 mm");
    expect(areaText(1330, "m")).toBe("0.00133 m²");
    expect(volumeText(48731.1191, "cm")).toBe("48.7 cm³");
    expect(volumeText(42410.6637, "mm")).toBe("42,410.7 mm³");
    expect(areaText(1234567, "mm")).toBe("1,234,567 mm²");
    expect(pointText([0, -4.25, 1e-9], "mm")).toBe("0, -4.25, 0 mm");
    expect(massText(0.0604, "mm")).toBe("60.4 g");
    expect(massText(0.0604, "mm", "kg")).toBe("0.0604 kg");
    expect(massText(0.0283495, "in")).toBe("1 oz");
    expect(inUnits("round face, diameter 11 mm", "cm")).toBe("round face, diameter 1.1 cm");
    // A volume and an area go by the cube and the square, and a point as a whole.
    expect(inUnits("Volume 30300 mm³, was 30000 mm^3 (+1%)", "in")).toBe(`Volume ${volumeText(30300, "in")}, was ${volumeText(30000, "in")} (+1%)`);
    expect(inUnits("Volume 30300 mm³", "in")).toBe("Volume 1.85 in³");
    expect(inUnits("Area 1330 mm², was 1000 mm^2", "cm")).toBe("Area 13.3 cm², was 10 cm²");
    expect(inUnits("Centre (12, 0, 50.8) mm, was (12.7, -25.4, 0) mm", "in")).toBe("Centre (0.4724, 0, 2) in, was (0.5, -1, 0) in");
    expect(inUnits("Box (0, 0, 0) to (254, 25.4, 2.54) mm", "in")).toBe("Box (0, 0, 0) to (10, 1, 0.1) in");
    expect(inUnits("Volume 30300 mm³ at (1, 2, 3) mm", "mm")).toBe("Volume 30300 mm³ at (1, 2, 3) mm");
  });
});
