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
    expect(areaText(1330, "mm")).toBe("1330 mm²");
    expect(areaText(1330, "m")).toBe("0.00133 m²");
    expect(volumeText(48731.1191, "cm")).toBe("48.7 cm³");
    expect(volumeText(42410.6637, "mm")).toBe("42,410.7 mm³");
    expect(areaText(1234567, "mm")).toBe("1,234,567 mm²");
    expect(pointText([0, -4.25, 1e-9], "mm")).toBe("0, -4.25, 0 mm");
    expect(massText(0.0604, "mm")).toBe("60.4 g");
    expect(massText(0.0604, "mm", "kg")).toBe("0.0604 kg");
    expect(massText(0.0283495, "in")).toBe("1 oz");
    expect(inUnits("round face, diameter 11 mm", "cm")).toBe("round face, diameter 1.1 cm");
  });
});
