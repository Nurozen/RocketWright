/** The faces of a component: fetched one at a time, and found under a point of the rocket that is drawn. */
import { readFileSync } from "node:fs";
import type { schema } from "@rw/contracts";
import { Vector3 } from "three/webgpu";
import { describe, expect, it } from "vitest";
import { RpcCallError } from "../state/rpc.ts";
import { faceCorners, faceFrame, faceUnder, faceWords, frameOfFace, projectComponentFaces } from "./componentFaces.ts";
import type { EvalComponent } from "./part-shapes.ts";
import { boxMesh } from "./topoFixture.ts";

const box = boxMesh([100, -10, -10], [200, 10, 10], "b").mesh;
const name = (p: [number, number, number], n: [number, number, number]) => {
  const i = faceUnder(box, new Vector3(...p), new Vector3(...n));
  return i === null ? null : box.faces[i]!.name;
};
const face = (over: Partial<schema.ComponentFace>): schema.ComponentFace => ({ name: "bore", label: "", exact: true, drawn: true, frame: { origin_mm: [100, 10, 0], x: [1, 0, 0], z: [0, -1, 0] }, ...over });
const tube = { id: "t", x_fore: 0.1, x_aft: 0.2, roll: 0, radial: 0, instances: [], shape: { type: "body_tube", od: 0.024, id: 0.02, length: 0.1 } } as unknown as EvalComponent;

describe("the face under a point", () => {
  it("is the nearest that looks the same way, although the surface drawn is not quite the mesh's", () => {
    expect(name([0.15, 0.0104, 0], [0, 1, 0])).toBe("b/y1");
    expect(name([0.15, 0.002, 0.01], [0, 0, 1])).toBe("b/z1");
    // On the edge of two, the one that is looked at.
    expect(name([0.15, 0.01, 0.01], [0, 0, 1])).toBe("b/z1");
    expect(name([0.15, 0.01, 0.01], [0, 1, 0])).toBe("b/y1");
    expect(name([0.15, 0.013, 0], [0, 1, 0])).toBeNull();
  });

  it("gives its triangles and its frame in the rocket's metres", () => {
    expect([...faceCorners(box, 0)].filter((_, i) => i % 3 === 0).every((x) => Math.abs(x - 0.1) < 1e-6)).toBe(true);
    expect(faceFrame(face({}))!.elements.slice(8, 15)).toEqual([0, -1, 0, 0, 0.1, 0.01, 0]);
    expect(faceFrame(face({ frame: null }))).toBeNull();
  });
});

describe("a face that is a frame of the model", () => {
  it("is called that for a wall, and for an end when the part goes by its own end", () => {
    expect(frameOfFace(tube, face({}), false)).toBe("bore");
    const end = face({ name: "aft", frame: { origin_mm: [200, 0, 0], x: [0, 1, 0], z: [1, 0, 0] } });
    expect(frameOfFace(tube, end, true)).toBe("aft");
    expect(frameOfFace(tube, end, false)).toBeNull();
    // The same name somewhere else, and a name the model does not have.
    expect(frameOfFace(tube, face({ frame: { origin_mm: [120, 10, 0], x: [1, 0, 0], z: [0, -1, 0] } }), true)).toBeNull();
    expect(frameOfFace(tube, face({ name: "aft bore" }), true)).toBeNull();
  });

  it("has words of its own", () => {
    expect(["outer", "aft bore", "flat_a.3", "fore"].map(faceWords)).toEqual(["outer surface", "aft bore", "side A of copy 3", "fore face"]);
  });
});

describe("the faces of a project's components", () => {
  it("come one at a time, the last asked for first, once for each rocket, and one without any is no error", async () => {
    const asked: string[] = [];
    const answers: (() => void)[] = [];
    const client = {
      call: (_m: string, { component }: { component: string }) => {
        asked.push(component);
        return new Promise((ok, no) => answers.push(() => (component === "cord" ? no(new Error("it has no faces")) : ok({ component, faces: [face({})], measured: [{ component, face: "bore" }], note: "there is no mesh" }))));
      },
    };
    const faces = projectComponentFaces(client as never, "p", "", {} as never);
    const got = ["a", "b", "cord", "c"].map((c) => faces.read(c, "h1"));
    void faces.read("b", "h1");
    const order = ["a", "b", "c", "cord"];
    for (let i = 0; i < 4; i++) {
      expect(asked).toEqual(order.slice(0, i + 1));
      answers[i]!();
      await got[["a", "b", "cord", "c"].indexOf(order[i]!)];
      await new Promise((r) => setTimeout(r, 0));
    }
    expect(await got[0]).toMatchObject({ faces: [{ name: "bore" }], mesh: null, measured: [{ component: "a", face: "bore" }] });
    expect(await got[2]).toBeNull();
    void faces.read("a", "h1");
    expect(asked).toHaveLength(4);
    void faces.read("a", "h2");
    expect(asked).toHaveLength(5);
  });

  it("are asked for again after a failure of the moment, and not once the session has said that there are none", async () => {
    const asked: string[] = [];
    let fail: unknown = new RpcCallError("internal", "the sidecar went away");
    let bytes: Uint8Array | null = null;
    const client = {
      call: async (_m: string, { component }: { component: string }) => {
        asked.push(component);
        if (fail !== null) throw fail;
        return { component, faces: [face({})], mesh: { key: "k", body: component, bytes: 1 } };
      },
    };
    const faces = projectComponentFaces(client as never, "p", "", { fetchMesh: async () => bytes, hash: async () => "k" });
    expect(await faces.read("a", "h1")).toBeNull();
    fail = new RpcCallError("api_error", "cad_deadline: it took too long", { code: "cad_failed", message: "" });
    expect(await faces.read("a", "h1")).toBeNull();
    // The mesh it names is not at hand: its frames are, and it is looked for again.
    fail = null;
    expect(await faces.read("a", "h1")).toMatchObject({ faces: [{ name: "bore" }], mesh: null });
    bytes = new Uint8Array(readFileSync(new URL("../../../../../crates/rw-part/tests/mesh/wedge.rwmesh", import.meta.url)));
    const whole = await faces.read("a", "h1");
    expect(whole!.mesh!.faces.length).toBeGreaterThan(0);
    expect(await faces.read("a", "h1")).toBe(whole);
    expect(asked).toHaveLength(4);
    fail = new RpcCallError("api_error", "`cord` has no solid, so it has no faces", { code: "invalid_input", message: "" });
    expect(await faces.read("cord", "h1")).toBeNull();
    expect(await faces.read("cord", "h1")).toBeNull();
    expect(asked).toHaveLength(5);
  });
});
