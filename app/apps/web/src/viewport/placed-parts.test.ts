/**
 * Custom parts in the assembly model (no GPU): where a placed part is, its
 * looks a face, its caps, picks and stand-ins, and that a rocket without one
 * is built as it always was. The typed parts are the real rw-wasm GLB of the
 * contract vehicle.
 */
import { readFileSync } from "node:fs";
import { loadRwWasm } from "@rw/rw-wasm";
import type { EvaluatedModel, schema } from "@rw/contracts";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import * as THREE from "three/webgpu";
import { afterEach, describe, expect, it, vi } from "vitest";
import { applyDetail, defaultDetailRegistry } from "../detail/registry.ts";
import { cutMeshForStill, loadManifold } from "../render/section.ts";
import { isWhole } from "../render/thumbnails.ts";
import { loadAssembly, partMeta, type LoadAssemblyOptions } from "./assembly-model.ts";
import { glbModelHash, MESH_OPTIONS, type GlbDeps } from "./glb-source.ts";
import { faceLook, lookFor } from "./materials.ts";
import { projectPartShapes, type EvalComponent, type PartShapes } from "./part-shapes.ts";
import { AssemblyModel, hitPart, pickPart } from "./scene.ts";
import { boxMesh } from "./topoFixture.ts";
import { undrawnAttrs, undrawnText } from "./UndrawnParts.tsx";

const repo = new URL("../../../../../", import.meta.url);
const vehicle = (JSON.parse(readFileSync(new URL("fixtures/contracts/evaluated-model.json", repo), "utf8")) as { payload: EvaluatedModel }).payload;
const wasm = () => loadRwWasm(readFileSync(new URL("../../../../packages/rw-wasm/pkg/rw_wasm_bg.wasm", import.meta.url)));

/** A block 40 x 20 x 10 mm that starts 5 mm aft of the part's origin. */
const block = boxMesh([5, -10, -5], [45, 10, 5], "f1");
const SOLID: schema.PartSolid = { bodies: 1, volume: 8e-6, area: 2.8e-3, center: [0.025, 0, 0], inertia: [0, 0, 0, 0, 0, 0], min: [0.005, -0.01, -0.005], max: [0.045, 0.01, 0.005] };
const NUMBERS: schema.PartNumbers = { bodies: 1, volume_mm3: 8000, area_mm2: 2800, center_mm: [25, 0, 0], min_mm: [5, -10, -5], max_mm: [45, 10, 5] };

const tube = vehicle.components.find((c) => c.shape.type === "body_tube")!;

interface Place {
  shape?: Partial<schema.PlacedPart>;
  [k: string]: unknown;
}

/** The vehicle with one custom part in its first body tube, 100 mm aft of the tube's front. */
function withPart({ shape, ...rest }: Place = {}): EvaluatedModel {
  const c = {
    id: "sled",
    name: "Sled",
    parent: tube.id,
    children: [],
    containment: "inner",
    aero: false,
    cut: false,
    x_fore: tube.x_fore + 0.1,
    x_aft: tube.x_fore + 0.14,
    radial: 0,
    roll: 0,
    attach: { to: `${tube.id}.fore`, at: "fore", offset: 0.1 },
    instances: [{ index: 0, offset: [0, 0, 0], roll: 0 }],
    anchors: [],
    shape: { type: "part", document: "sled", status: "current", key: "row", solid: SOLID, ...shape },
    ...rest,
  } as unknown as EvalComponent;
  return { ...vehicle, model_hash: `${vehicle.model_hash}-${JSON.stringify([shape, rest])}`, components: [...vehicle.components, c], parts: { sled: { status: "current", key: "row" } } };
}

const shapesOf = (bodies: PartShapes["bodies"] = async () => [block]): PartShapes => ({ ...projectPartShapes({ call: () => Promise.reject(new Error("no call")) } as never, "p", "", {} as never), bodies });
const deps = (parts?: PartShapes): GlbDeps => ({ loadWasm: wasm, fetchFixture: () => Promise.reject(new Error("no fixture")), ...(parts !== undefined ? { parts } : {}) });

const made: AssemblyModel[] = [];
async function load(evaluated: EvaluatedModel, parts: PartShapes | undefined = shapesOf(), opts: LoadAssemblyOptions = {}) {
  const out = await loadAssembly(evaluated, deps(parts), opts);
  made.push(out.model);
  return out;
}
afterEach(() => made.splice(0).forEach((m) => m.dispose()));

/** Bounds in the body frame, mm, rounded. World (x, y, z) is body (x, z, -y). */
function bodyBox(m: AssemblyModel, id = "sled"): { lo: number[]; hi: number[] } {
  const b = m.partBounds(id)!;
  const r = (v: number): number => Math.round(v * 1e6) / 1e3 + 0;
  return { lo: [r(b.min.x), r(-b.max.z), r(b.min.y)], hi: [r(b.max.x), r(-b.min.z), r(b.max.y)] };
}
const X = (tube.x_fore + 0.1) * 1e3;
const near = (got: number[], want: number[]): void => got.forEach((v, i) => expect(v).toBeCloseTo(want[i]!, 2));

describe("where a placed part is", () => {
  it("starts at the component's fore end, in millimetres turned to metres", async () => {
    const { model, undrawn } = await load(withPart());
    near(bodyBox(model).lo, [X, -10, -5]);
    near(bodyBox(model).hi, [X + 40, 10, 5]);
    expect(model.parts.get("sled")).toMatchObject({ kind: "part", internal: true });
    expect(undrawn).toEqual([]);
  });

  it("is at the mount's pose when it has one, with the component's roll and copies after it", async () => {
    // A quarter turn about Z: the part's X runs along the body's Y.
    const mount: schema.EvalMount = { on: tube.id, at: "m1", status: "current", pose: { turn: [[0, -1, 0], [1, 0, 0], [0, 0, 1]], at: [0.5, 0, 0.02] } };
    const one = await load(withPart({ shape: { mount } }));
    near(bodyBox(one.model).lo, [490, 5, 15]);
    near(bodyBox(one.model).hi, [510, 45, 25]);

    const two = await load(withPart({ shape: { mount }, radial: 0.03, roll: Math.PI / 2, instances: [{ index: 0, offset: [0, 0, 0], roll: 0 }, { index: 1, offset: [0.1, 0, 0], roll: Math.PI }] }));
    // Copy 0 (roll 90 degrees): y to z, z to -y, and the 30 mm of radial with it. Copy 1 is opposite, 100 mm aft.
    near(bodyBox(two.model).lo, [490, -25, -75]);
    near(bodyBox(two.model).hi, [610, 25, 75]);
    expect(two.model.parts.get("sled")!.meshes).toHaveLength(2);
    expect(two.model.parts.get("sled")!.meshes[0]!.geometry).toBe(two.model.parts.get("sled")!.meshes[1]!.geometry);
  });

  it("stands on the outside of its host with surface containment, and stays there in the exploded view", async () => {
    // An opaque tube: what is in a clear one stays there anyway.
    const parent = vehicle.components.find((c) => c.shape.type === "body_tube" && !lookFor(c.appearance, "body_tube").clear)!.id;
    const { model } = await load(withPart({ parent, containment: "surface" }));
    expect(model.parts.get("sled")!.internal).toBe(false);
    expect(model.plan.follows.get("sled")).toBe(parent);
    const inside = await load(withPart({ parent }));
    expect(inside.model.plan.order).toContain("sled");
  });
});

describe("its looks", () => {
  const LED = { faces: ["f1/x0"], look: { color: "#3a3a3a", emission: "#ffd9a0", emission_strength: 2 } } as schema.PartLook;
  const BLUE = { bodies: ["f1"], look: { color: "#2f6fb0" } } as schema.PartLook;

  it("a face looks as the entry that names it, else as its body's, else as the component", () => {
    const own = lookFor({ color: "#112233", roughness: 0.9 }, "part");
    expect(faceLook(own, [BLUE, LED], "f1", "f1/x0")).toMatchObject({ color: "#3a3a3a", emission: "#ffd9a0", emissionStrength: 2, roughness: 0.9 });
    expect(faceLook(own, [BLUE, LED], "f1", "f1/x1")).toMatchObject({ color: "#2f6fb0", roughness: 0.9 });
    expect(faceLook(own, [BLUE, LED], "f2", "")).toBe(own);
    // A new emission starts at strength 1, and black puts a light out.
    expect(faceLook(lookFor({ emission: "#ffffff", emission_strength: 5 }, "part"), [{ faces: ["a"], look: { emission: "#ff0000" } }], "f1", "a")).toMatchObject({ emission: "#ff0000", emissionStrength: 1 });
    expect(faceLook(lookFor({ emission: "#ffffff" }, "part"), [{ faces: ["a"], look: { emission: "#000000" } }], "f1", "a").emission).toBeUndefined();
    // A tint colours a clear part and leaves a solid one alone.
    expect(lookFor({ color: "#ffffff", transmission: 1, tint: "#80ff00" }, "part").color).toBe("#80ff00");
    expect(lookFor({ color: "#ffffff", tint: "#80ff00" }, "part").color).toBe("#ffffff");
  });

  it("draws a lit face as lit, and gives each look back after a comparison", async () => {
    const { model } = await load(withPart({ shape: { solid: { ...SOLID, looks: [LED, BLUE] } } }));
    const part = model.parts.get("sled")!;
    expect(part.meshes).toHaveLength(1);
    const [most, led] = part.materials as [THREE.MeshPhysicalNodeMaterial, THREE.MeshPhysicalNodeMaterial];
    const shown = () => part.materials.map((m) => [`#${m.color.getHexString()}`, `#${m.emissive.getHexString()}`, m.emissiveIntensity]);
    const looks = [["#2f6fb0", "#000000", 0], ["#3a3a3a", "#ffd9a0", 2]];
    expect(shown()).toEqual(looks);
    expect(part.look.color).toBe("#2f6fb0");
    // The groups cover the solid once: ten triangles of the body's look, the lit face's two.
    const g = part.meshes[0]!.geometry;
    expect(part.meshes[0]!.material).toEqual([most, led]);
    expect(g.groups.map((x) => [x.count, x.materialIndex])).toEqual([[30, 0], [6, 1]]);
    model.setMarks({ sled: "changed" });
    model.apply({ explode: 0, hidden: [], showInternals: false, section: false });
    expect(new Set(shown().map(([c]) => c)).size).toBe(1);
    model.setMarks(null);
    model.apply({ explode: 0, hidden: [], showInternals: false, section: false });
    expect(shown()).toEqual(looks);
  });

  it("leaves the mesh file as it was, for the next model and the Parts page", async () => {
    const before = block.mesh.triangles.slice();
    await load(withPart({ shape: { solid: { ...SOLID, looks: [LED] } } }));
    expect(block.mesh.triangles).toEqual(before);
  });
});

describe("what the scene does with it", () => {
  const cameraOn = (m: AssemblyModel): THREE.PerspectiveCamera => {
    const cam = new THREE.PerspectiveCamera(30, 1.4, 0.001, 100);
    const c = m.partBounds("sled")!.getCenter(new THREE.Vector3());
    cam.position.set(c.x, c.y + 0.001, c.z + 0.6);
    cam.lookAt(c);
    cam.updateMatrixWorld(true);
    return cam;
  };

  it("the section cuts it with a cap, and a click in the cut picks it", async () => {
    const { model } = await load(withPart());
    const cam = cameraOn(model);
    const state = { explode: 0, hidden: [], showInternals: false, section: false };
    model.apply(state);
    // Closed, the tube is in the way.
    expect(pickPart(model, cam, { x: 0, y: 0 })).toBe(tube.id);
    model.apply({ ...state, section: true });
    expect(pickPart(model, cam, { x: 0, y: 0 })).toBe("sled");
    const part = model.parts.get("sled")!;
    expect(part.meshes[0]!.children.filter((c) => c.userData["rwSectionWriter"] === true && c.visible)).toHaveLength(2);
    // It is the closed solid the cap needs: 20 mm wide, cut through the middle.
    model.root.updateMatrixWorld(true);
    const cut = cutMeshForStill(await loadManifold(), part.meshes[0]!.geometry, part.meshes[0]!.matrixWorld, model.sectionPlane);
    expect(cut.method).toBe("manifold");
    expect(cut.bodyVolume! * 1e9).toBeCloseTo(8000, 1);
    expect(cut.volume! * 1e9).toBeCloseTo(4000, 1);
    expect(cut.capArea * 1e6).toBeCloseTo(400, 2);
  });

  it("the section leaves a part whole that it is told to, and a click in front of the cut picks it", async () => {
    const { model } = await load(withPart());
    const cam = cameraOn(model);
    const state = { explode: 0, hidden: [], showInternals: false, section: true };
    model.apply(state);
    const part = model.parts.get("sled")!;
    const writers = () => part.meshes[0]!.children.filter((c) => c.userData["rwSectionWriter"] === true && c.visible).length;
    const place = part.node.getWorldPosition(new THREE.Vector3()).toArray();
    // From the side, in front of the plane, only what is not cut is in the way.
    const front = () => hitPart(model, cam, { x: 0, y: 0 })!.hit.point.z;
    const cut = front();
    expect(model.apply({ ...state, uncut: ["sled"] })).toBe(true);
    expect([model.isUncut("sled"), part.node.parent === model.whole, writers()]).toEqual([true, true, 0]);
    expect(part.node.getWorldPosition(new THREE.Vector3()).toArray()).toEqual(place.map((v) => expect.closeTo(v, 9)));
    expect(pickPart(model, cam, { x: 0, y: 0 })).toBe("sled");
    expect(front()).toBeGreaterThan(cut + 0.004);
    // Closed or let go, it hangs with the rest again.
    model.apply({ ...state, section: false, uncut: ["sled"] });
    expect(part.node.parent).toBe(model.body);
    model.apply({ ...state, uncut: ["sled"] });
    model.apply(state);
    expect([part.node.parent === model.body, writers()]).toEqual([true, 2]);
  });

  it("the cap also closes a part whose faces have looks of their own", async () => {
    const looks: schema.PartLook[] = [{ faces: ["f1/x0"], look: { color: "#ff0000" } }];
    const { model } = await load(withPart({ shape: { solid: { ...SOLID, looks } } }));
    model.apply({ explode: 0, hidden: [], showInternals: false, section: true });
    const mesh = model.parts.get("sled")!.meshes[0]!;
    expect(cutMeshForStill(await loadManifold(), mesh.geometry, mesh.matrixWorld, model.sectionPlane).method).toBe("manifold");
  });
});

describe("a part that is not at hand", () => {
  const pending = { status: "pending", solid: null } as const;

  it("is a marked box at its last size while it waits for its build, and never a cut solid", async () => {
    const parts = shapesOf();
    await load(withPart(), parts);
    const { model, undrawn } = await load(withPart({ shape: pending }), parts);
    near(bodyBox(model).lo, [X, -10, -5]);
    near(bodyBox(model).hi, [X + 40, 10, 5]);
    expect(undrawn).toEqual([{ id: "sled", name: "Sled", why: "pending", box: true }]);
    expect(undrawnAttrs(undrawn)).toEqual({ "data-stand-ins": "sled", "data-not-drawn": "" });
    const part = model.parts.get("sled")!;
    expect(part.materials[0]!.opacity).toBeLessThan(1);
    model.apply({ explode: 0, hidden: [], showInternals: false, section: true });
    expect(part.meshes[0]!.children.some((c) => c.userData["rwSectionWriter"] === true)).toBe(false);
    // It can still be picked, so its problem can be looked up.
    expect(model.pickables()).toContain(part.meshes[0]);
    // No picture of it is kept under this model's name, nor one of the rocket with the box in it.
    const ids = new Set(["sled"]);
    expect(isWhole(model, "sled", "tree", ids)).toBe(false);
    expect(isWhole(model, "", "snap", ids)).toBe(false);
    expect(isWhole(model, tube.id, "tree", ids)).toBe(!model.parts.get(tube.id)!.look.clear);
    expect(isWhole(model, "", "snap", new Set())).toBe(true);
  });

  it("hangs by the point it is attached by, which is all a part without a length has", async () => {
    const parts = shapesOf();
    await load(withPart(), parts);
    const x = tube.x_fore + 0.2;
    const { model } = await load(withPart({ shape: pending, x_fore: x, x_aft: x, attach: { to: `${tube.id}.mid`, at: "mid", offset: 0 } }), parts);
    expect(bodyBox(model).lo[0]).toBeCloseTo(x * 1e3 - 20, 2);
  });

  it("stands in at the size the session keeps of its last build, in a window that never saw it built, and before what this one saw", async () => {
    const last = { min: [0.005, -0.02, -0.005], max: [0.065, 0.02, 0.005] } as const;
    const parts = shapesOf();
    await load(withPart(), parts);
    for (const p of [shapesOf(), parts]) {
      const { model, undrawn } = await load(withPart({ shape: { ...pending, last_box: last as never } }), p);
      expect(undrawn).toMatchObject([{ why: "pending", box: true }]);
      near(bodyBox(model).lo, [X, -20, -5]);
      near(bodyBox(model).hi, [X + 60, 20, 5]);
    }
  });

  it("is said to be missing when nothing is known of its size", async () => {
    const { model, undrawn } = await load(withPart({ shape: pending }));
    expect(model.parts.has("sled")).toBe(false);
    expect(undrawn).toEqual([{ id: "sled", name: "Sled", why: "pending", box: false }]);
    expect(undrawnText(undrawn[0]!)).toBe("Sled is not built yet. It is not drawn.");
    expect(undrawnText({ ...undrawn[0]!, box: true })).toBe("Sled is not built yet. The box is its last size.");
  });

  it("is a box when it is built and its shape cannot be had", async () => {
    vi.spyOn(console, "warn").mockImplementation(() => undefined);
    for (const parts of [undefined, shapesOf(async () => null), shapesOf(() => Promise.reject(new Error("gone")))]) {
      const { undrawn, model } = await loadAssembly(withPart(), deps(parts));
      made.push(model);
      expect(undrawn).toEqual([{ id: "sled", name: "Sled", why: "missing", box: true }]);
      near(bodyBox(model).hi, [X + 40, 10, 5]);
    }
  });

  it("is a box while its shape takes its time, and says when it is in", async () => {
    let answer!: (b: [typeof block]) => void;
    const parts = shapesOf(() => new Promise((r) => (answer = r)));
    const first = await load(withPart(), parts, { patience: 5 });
    expect(first.undrawn).toHaveLength(1);
    answer([block]);
    await first.late;
    expect((await load(withPart(), shapesOf(), { patience: 5 })).undrawn).toEqual([]);
  });
});

describe("the shapes of a project's parts", () => {
  const placed = (over: Partial<schema.PlacedPart> = {}): schema.PlacedPart => ({ document: "sled", status: "current", key: "row", solid: SOLID, ...over });
  const session = (numbers = NUMBERS) => {
    const calls: [string, Record<string, unknown>][] = [];
    const call = async (method: string, params: Record<string, unknown>) => {
      calls.push([method, params]);
      return { numbers, meshes: [{ body: "f1", key: "m1", bytes: 1 }] };
    };
    const fetched: string[] = [];
    // 404: only what is asked is under test; `kernel-source.test.ts` reads the files.
    const shapes = projectPartShapes({ call } as never, "p", "http://h", { fetchMesh: async (url) => (fetched.push(url), null), hash: async () => "" });
    return { shapes, calls, fetched };
  };

  it("asks the document for its own values, and a dry run for a component's", async () => {
    const own = session();
    await own.shapes.bodies(placed(), "row");
    expect(own.calls).toEqual([["part.get", { projectId: "p", part: "sled", outline: true, meshes: true }]]);
    expect(own.fetched).toEqual(["http://h/api/projects/p/parts/meshes/m1"]);
    const other = session();
    await other.shapes.bodies(placed({ key: "other", params: { length: { value: 0.07, dim: "length" }, turn: { value: 0.5, dim: "angle" }, holes: { value: 4, dim: "dimensionless" } } }), "row");
    expect(other.calls).toEqual([
      ["part.edit", { projectId: "p", part: "sled", dry_run: true, ops: [{ op: "set_param", name: "length", value: "70 mm" }, { op: "set_param", name: "turn", value: "0.5 rad" }, { op: "set_param", name: "holes", value: 4 }] }],
    ]);
  });

  it("does not take the shape of another version of the part", async () => {
    const newer = session({ ...NUMBERS, volume_mm3: 7999 });
    expect(await newer.shapes.bodies(placed(), "row")).toBeNull();
    expect(newer.fetched).toEqual([]);
    // A row that is not the document's now, with no values of its own to ask for, is an old one.
    const old = session();
    expect(await old.shapes.bodies(placed({ key: "old" }), "row")).toBeNull();
    expect(old.calls).toEqual([]);
  });
});

describe("a rocket without custom parts", () => {
  it("is built exactly as it was before there were any", async () => {
    const bytes = (await wasm()).meshModelGlb(vehicle, MESH_OPTIONS);
    const { scene } = await new GLTFLoader().parseAsync(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer, "");
    const before = new AssemblyModel(scene, partMeta(vehicle.components), glbModelHash(bytes));
    made.push(before);
    before.onDispose(applyDetail(before, vehicle.components, defaultDetailRegistry()).dispose);
    const { model, undrawn, late } = await load(vehicle, shapesOf(() => Promise.reject(new Error("asked for a part"))));
    expect([undrawn, late]).toEqual([[], null]);
    const drawn = (m: AssemblyModel): unknown[] => {
      const out: unknown[] = [];
      m.root.updateMatrixWorld(true);
      m.root.traverse((o) => {
        if (!(o instanceof THREE.Mesh)) return;
        const g = o.geometry as THREE.BufferGeometry;
        const sum = (a: ArrayLike<number> | undefined): number => Array.from(a ?? []).reduce((s, v, i) => s + v * ((i % 97) + 1), 0);
        out.push({
          name: o.name,
          at: o.matrixWorld.elements.slice(),
          geometry: [sum(g.getAttribute("position")?.array), sum(g.getAttribute("normal")?.array), sum(g.getIndex()?.array), g.groups.length],
          materials: [o.material as THREE.MeshPhysicalNodeMaterial | THREE.MeshPhysicalNodeMaterial[]].flat().map((x) => [x.color?.getHexString(), x.emissive?.getHexString(), x.emissiveIntensity, x.opacity, x.transparent, x.roughness, x.metalness, x.transmission, x.visible]),
        });
      });
      return out;
    };
    expect(drawn(model)).toEqual(drawn(before));
    expect(drawn(model).length).toBeGreaterThan(vehicle.components.length);
    expect(model.plan).toEqual(before.plan);
  });
});
