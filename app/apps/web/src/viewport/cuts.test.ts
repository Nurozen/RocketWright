/**
 * R2.4 cuts in the rendered geometry: the real rw-wasm GLB of a vented tube
 * (four `cut = true` slots through the wall) carries tagged cutter nodes, and
 * `applyCuts` subtracts them from the tube with manifold-3d (the removed
 * volume is the slots' share of the wall), drops the cutter nodes, and leaves
 * every other part alone. Without `cutters` the GLB has no cutter at all.
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { loadRwWasm } from "@rw/rw-wasm";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { applyCuts, cutterNodes } from "./cuts.ts";
import { MESH_OPTIONS } from "./glb-source.ts";
import { AssemblyModel } from "./scene.ts";
import { applyDetail, defaultDetailRegistry } from "../detail/registry.ts";

const FIXTURE = fileURLToPath(new URL("../../../../e2e/fixtures/vented-freeform/", import.meta.url));
/** The printable kit: three vent holes cut in its forward centering ring. */
const KIT = fileURLToPath(new URL("../../../../../fixtures/printable-kit/", import.meta.url));

function files(root: string = FIXTURE): Record<string, string> {
  const out: Record<string, string> = {};
  const walk = (d: string) => {
    for (const n of readdirSync(d)) {
      const p = join(d, n);
      if (statSync(p).isDirectory()) walk(p);
      else if (p.endsWith(".toml")) out[relative(root, p).split("\\").join("/")] = readFileSync(p, "utf8");
    }
  };
  walk(root);
  return out;
}

async function parse(bytes: Uint8Array): Promise<THREE.Object3D> {
  const ab = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  return (await new GLTFLoader().parseAsync(ab, "")).scene;
}

const volumeOf = (o: THREE.Object3D) => {
  let v = 0;
  o.traverse((m) => {
    if (!(m instanceof THREE.Mesh)) return;
    const g = (m.geometry as THREE.BufferGeometry).index ? (m.geometry as THREE.BufferGeometry).toNonIndexed() : (m.geometry as THREE.BufferGeometry);
    const p = g.getAttribute("position");
    const a = new THREE.Vector3();
    const b = new THREE.Vector3();
    const c = new THREE.Vector3();
    for (let i = 0; i + 2 < p.count; i += 3) {
      a.fromBufferAttribute(p, i).applyMatrix4(m.matrix);
      b.fromBufferAttribute(p, i + 1).applyMatrix4(m.matrix);
      c.fromBufferAttribute(p, i + 2).applyMatrix4(m.matrix);
      v += a.dot(b.clone().cross(c)) / 6;
    }
  });
  return Math.abs(v);
};

describe("cut components in the viewport (vented tube)", async () => {
  const rw = await loadRwWasm(readFileSync(new URL("../../../../packages/rw-wasm/pkg/rw_wasm_bg.wasm", import.meta.url)));
  const evaluated = rw.evalModel(files());

  it("evaluates the fixture with a cut vent set on the tube", () => {
    const vents = evaluated.components.find((c) => c.id === "vents")!;
    expect(vents.cut).toBe(true);
    expect(vents.parent).toBe("body");
    expect(vents.instances).toHaveLength(4);
    expect(evaluated.diagnostics.filter((d) => d.severity === "error")).toEqual([]);
  });

  it("writes cutters only on request, tagged with their parent", async () => {
    const plain = await parse(rw.meshModelGlb(evaluated, { ...MESH_OPTIONS, cutters: false }));
    expect(cutterNodes(plain)).toHaveLength(0);
    expect(plain.children.map((n) => n.name)).not.toContain("vents");
    const tagged = await parse(rw.meshModelGlb(evaluated, MESH_OPTIONS));
    const [vents] = cutterNodes(tagged);
    expect(vents?.name).toBe("vents");
    expect(vents?.userData["rw_cut_parent"]).toBe("body");
  });

  it("subtracts the vents from the tube and removes the cutter nodes", async () => {
    const scene = await parse(rw.meshModelGlb(evaluated, MESH_OPTIONS));
    const nose0 = volumeOf(scene.children.find((n) => n.name === "nose")!);
    const body0 = volumeOf(scene.children.find((n) => n.name === "body")!);
    const report = await applyCuts(scene);
    expect(report.failed).toEqual([]);
    expect(report).toMatchObject({ cutters: 1, applied: 1 });
    expect(cutterNodes(scene)).toHaveLength(0);
    expect(scene.children.map((n) => n.name)).not.toContain("vents");
    const row = report.parts["body"]!;
    expect(row.cutters).toEqual(["vents"]);
    // Four 6 mm x 30 mm slots through the 0.8 mm wall: about 4 x 30 x 6 x 0.8 mm³ (the
    // cutter's own 0.5 mm bore and the wall curvature take a little off).
    const removed = row.before - row.after;
    expect(removed).toBeGreaterThan(4 * 30 * 5.2 * 0.8 * 1e-9);
    expect(removed).toBeLessThan(4 * 30 * 6 * 0.8 * 1e-9);
    // The drawn tube lost that volume; the nose is untouched.
    expect(body0 - volumeOf(scene.children.find((n) => n.name === "body")!)).toBeCloseTo(removed, 9);
    expect(volumeOf(scene.children.find((n) => n.name === "nose")!)).toBeCloseTo(nose0, 12);
    // The assembly never shows a cutter as a part.
    const model = new AssemblyModel(scene);
    expect([...model.parts.keys()]).not.toContain("vents");
    // Visual detail never redraws the cut tube uncut (its base mesh, with the holes, stays visible).
    const applied = applyDetail(model, evaluated.components, defaultDetailRegistry());
    expect(applied.report.map((r) => r.id)).not.toContain("body");
    expect(applied.report.map((r) => r.id)).toContain("mmt");
    expect(model.parts.get("body")!.meshes.every((m) => (m.material as THREE.Material).visible)).toBe(true);
  });

  it("drops cutters it cannot apply instead of drawing them solid", async () => {
    const scene = await parse(rw.meshModelGlb(evaluated, MESH_OPTIONS));
    const report = await applyCuts(scene, () => Promise.reject(new Error("no wasm")));
    expect(report.applied).toBe(0);
    expect(report.failed[0]).toMatch(/^vents: manifold-3d unavailable/);
    expect(cutterNodes(scene)).toHaveLength(0);
  });
});

/**
 * A cut that names a centering ring is the ring's child (D10), so the GLB
 * tags the ring as the part to cut and the holes appear in the ring, not in
 * the tube around it.
 */
describe("cut components in the viewport (holes in a ring)", async () => {
  const rw = await loadRwWasm(readFileSync(new URL("../../../../packages/rw-wasm/pkg/rw_wasm_bg.wasm", import.meta.url)));
  const evaluated = rw.evalModel(files(KIT));

  it("evaluates the kit with its vents as a child of the forward ring", () => {
    const vents = evaluated.components.find((c) => c.id === "vents")!;
    expect(vents.cut).toBe(true);
    expect(vents.parent).toBe("ring_fwd");
    expect(vents.instances).toHaveLength(3);
    expect(evaluated.components.find((c) => c.id === "ring_fwd")!.children).toEqual(["vents"]);
    expect(evaluated.diagnostics.filter((d) => d.severity === "error")).toEqual([]);
  });

  it("tags the cutter with the ring", async () => {
    const tagged = await parse(rw.meshModelGlb(evaluated, MESH_OPTIONS));
    const [vents] = cutterNodes(tagged);
    expect(cutterNodes(tagged)).toHaveLength(1);
    expect(vents?.name).toBe("vents");
    expect(vents?.userData["rw_cut_parent"]).toBe("ring_fwd");
  });

  it("subtracts the vents from the ring and from nothing else", async () => {
    const scene = await parse(rw.meshModelGlb(evaluated, MESH_OPTIONS));
    const part = (id: string) => scene.children.find((n) => n.name === id)!;
    const before = Object.fromEntries(["ring_fwd", "ring_aft", "body", "mount"].map((id) => [id, volumeOf(part(id))]));
    const report = await applyCuts(scene);
    expect(report.failed).toEqual([]);
    expect(report).toMatchObject({ cutters: 1, applied: 1 });
    expect(Object.keys(report.parts)).toEqual(["ring_fwd"]);
    expect(cutterNodes(scene)).toHaveLength(0);
    const row = report.parts["ring_fwd"]!;
    expect(row.cutters).toEqual(["vents"]);
    // Three 18 mm holes through the 6 mm ring: 3 x pi x 9² x 6 mm³, less what the faceted circles miss.
    const holes = 3 * Math.PI * 9 * 9 * 6 * 1e-9;
    const removed = row.before - row.after;
    expect(removed).toBeGreaterThan(0.97 * holes);
    expect(removed).toBeLessThanOrEqual(holes);
    // The drawn ring lost that volume; the tube, the mount and the other ring are untouched.
    expect(before["ring_fwd"]! - volumeOf(part("ring_fwd"))).toBeCloseTo(removed, 9);
    for (const id of ["ring_aft", "body", "mount"]) expect(volumeOf(part(id))).toBeCloseTo(before[id]!, 12);
    expect([...new AssemblyModel(scene).parts.keys()]).not.toContain("vents");
  });
});
