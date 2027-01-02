/** A sketch tool and the frames of a drag as the Parts page asks for them: through the app server and a real sidecar with the stand-in for a CAD worker. */
import { rmSync } from "node:fs";
import type { schema } from "@rw/contracts";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarBin, standInWorker, tempProject } from "./helpers/harness.ts";

describe("sketch tools and drags through the app server", () => {
  let server: AppServer;
  let app: TestClient;
  let dir: string;
  let projectId: string;
  const worker = process.env.RW_CAD_WORKER;
  const edit = (ops: unknown[]): Promise<schema.PartEditOut> => app.call("part.edit", { projectId, part: "plate", ops: ops as never });

  beforeAll(async () => {
    process.env.RW_CAD_WORKER = standInWorker();
    dir = tempProject("rwsketch", "fixtures/simple");
    server = await AppServer.start({ bin: sidecarBin(), stderr: "ignore", jobPollMs: 50 });
    app = await TestClient.connect(server.rpcUrl, makeValidator());
    projectId = (await app.call("project.open", { dir })).project.projectId;
  }, 600_000);

  afterAll(async () => {
    app?.close();
    await server?.close();
    if (worker === undefined) delete process.env.RW_CAD_WORKER;
    else process.env.RW_CAD_WORKER = worker;
    if (dir !== undefined) rmSync(dir, { recursive: true, force: true });
  }, 60_000);

  it("draws a shape in one step, then drags a corner of it without writing", async () => {
    const drawn = await edit([
      { op: "create_part", name: "Plate" },
      { op: "add_feature", name: "Outline", feature: { kind: "sketch", on: { plane: "xy" } } },
      { op: "sketch_tool", feature: "Outline", tool: { do: "draw", shape: "rectangle", from: [0, 0], to: [30, 20], width: "30 mm" } },
    ]);
    expect(drawn.refused ?? null).toBeNull();
    const change = drawn.sketches![0]!;
    expect(change.freedom).toBeGreaterThan(0);
    expect(change.solved!.regions!.closed).toHaveLength(1);
    const entities = change.sketch!.entities as { id: string; type: string; at?: number[] }[];
    const corner = entities.find((e) => e.type === "point" && e.at![0] === 30 && e.at![1] === 20)!.id;

    const before = await app.call("part.get", { projectId, part: "plate" });
    const frame = await app.call("part.sketch", { projectId, part: "plate", feature: change.feature, sketch: change.sketch!, drag: { of: corner, to: [33, 21] } });
    expect(frame.solved.drag).toMatchObject({ at: [33, 21], reached: true });
    expect(frame.solved.points[corner]).toEqual([33, 21]);
    expect((await app.call("part.get", { projectId, part: "plate" })).revision).toBe(before.revision);

    const refused = await edit([{ op: "sketch_tool", feature: "Outline", tool: { do: "trim", of: "l99", at: [0, 0] } }]);
    expect(refused).toMatchObject({ applied: false, refused: { reason: "op", op: 0 } });
  });

  it("solves, drags and changes a sketch the part does not have, and says where it lies", async () => {
    const before = await app.call("part.get", { projectId, part: "plate" });
    const entities = [
      { id: "p1", type: "point", at: [0, 0] },
      { id: "p2", type: "point", at: [30, 0] },
      { id: "l1", type: "line", start: "p1", end: "p2" },
    ];
    const ask = { projectId, part: "plate", sketch: { on: { plane: "xz" }, entities } };
    const rest = await app.call("part.sketch", ask);
    expect(before.features.map((f) => f.id)).not.toContain(rest.feature);
    expect(rest.frame).toEqual({ origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 0, 1], normal: [0, -1, 0] });
    const frame = await app.call("part.sketch", { ...ask, drag: { of: "p2", to: [33, 21] } });
    expect(frame.solved.points.p2).toEqual([33, 21]);
    // The frames after it send where the pointer is and nothing of the sketch.
    expect(frame.drawing).toBe(rest.drawing);
    const held = { projectId, part: "plate", drawing: rest.drawing! };
    const next = await app.call("part.sketch", { ...held, drag: { of: "p2", to: [35, 22] } });
    expect(next).toMatchObject({ feature: rest.feature, solved: { points: { p2: [35, 22] }, drag: { reached: true } } });
    expect(next.solved.rules).toBeUndefined();
    await expect(app.call("part.sketch", { ...held, drawing: "gone", drag: { of: "p2", to: [35, 22] } })).rejects.toThrow("no drawing `gone` any more");

    const changed = await app.call("part.sketch", { ...ask, tool: { do: "draw", shape: "rectangle", from: [0, 0], to: [30, 20], width: "30 mm" } });
    expect(changed.change!.added!.length).toBeGreaterThan(0);
    expect((changed.change!.sketch!.entities as { id: string }[]).map((e) => e.id)).toContain("l1");
    expect(changed.solved.regions!.closed.length).toBeGreaterThan(0);
    await expect(app.call("part.sketch", { ...ask, tool: { do: "trim", of: "l99", at: [0, 0] } })).rejects.toThrow("no `l99`");
    await expect(app.call("part.sketch", { projectId, part: "plate" })).rejects.toThrow("invalid_params");
    expect((await app.call("part.get", { projectId, part: "plate" })).revision).toBe(before.revision);
  });
});
