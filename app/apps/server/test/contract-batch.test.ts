/**
 * The U13 contract batch against the real sidecar: the thin wrappers over
 * existing tools, `export.file`'s role check on `allow_outside`, and the stubs
 * that answer `internal` until their step lands. Every frame is validated
 * against the IF10 schemas (`TestClient`).
 */
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { decodePreviewSolid, type RpcResult } from "@rw/contracts";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarBin, tempProject } from "./helpers/harness.ts";

const validator = makeValidator();
const SEED = "fixtures/research-vehicle";
/** A synthetic curve: ThrustCurve data is never committed. */
const ENG = "; synthetic\nC6 18 70 0-3-5 0.0110 0.0240 Synth\n   0.050 6.000\n   0.200 12.000\n   0.400 6.000\n   1.500 4.500\n   1.800 0.000\n";

describe("contract batch (U13)", () => {
  let server: AppServer;
  let c: TestClient;
  let dir: string;
  let outside: string;
  let projectId: string;

  beforeAll(async () => {
    dir = tempProject("rwc", SEED);
    outside = mkdtempSync("/tmp/rwc-out-");
    server = await AppServer.start({ bin: sidecarBin(), stderr: "ignore", jobPollMs: 50, backoff: { initialMs: 50, maxMs: 400 } });
    c = await TestClient.connect(server.rpcUrl, validator);
    projectId = (await c.call("project.open", { dir })).project.projectId;
  }, 600_000);

  afterAll(async () => {
    c?.close();
    await server?.close();
    for (const d of [dir, outside]) if (d !== undefined) rmSync(d, { recursive: true, force: true });
  });

  it("refuses export.file with allow_outside and writes nothing", async () => {
    const path = join(outside, "out.csv");
    const r = await c.request("export.file", { projectId, format: "ork", path, allow_outside: true });
    expect(r).toMatchObject({ ok: false, error: { code: "forbidden" } });
    expect(existsSync(path)).toBe(false);
  });

  it("export.file with allow_outside writes outside the project on main's socket only (D11)", async () => {
    const main = await TestClient.connect(server.rpcUrl, validator);
    try {
      await main.call("host.register", { token: server.mainToken });
      const path = join(outside, "from-main.ork");
      await main.call("export.file", { projectId, format: "ork", path, allow_outside: true });
      expect(existsSync(path)).toBe(true);
      const again = join(outside, "from-page.ork");
      expect(await c.request("export.file", { projectId, format: "ork", path: again, allow_outside: true })).toMatchObject({ ok: false, error: { code: "forbidden" } });
      expect(existsSync(again)).toBe(false);
    } finally {
      main.close();
    }
  });

  it("export.file writes inside the project without allow_outside", async () => {
    const out = await c.call("export.file", { projectId, format: "ork", path: "exports/rocket.ork" });
    expect(out.bytes).toBeGreaterThan(0);
    expect(existsSync(join(dir, out.path))).toBe(true);
    expect(await c.request("export.file", { projectId, format: "nope" as never, path: "exports/a" })).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  });

  it("export.file passes dry_run and the part options through to the sidecar", async () => {
    // A dry run computes the export and writes nothing, so it may name no path: the result is the bare file name.
    const dry = await c.call("export.file", { projectId, format: "glb", dry_run: true });
    expect(dry).toMatchObject({ path: "rocket.glb", dry_run: true });
    expect(dry.bytes).toBeGreaterThan(0);
    expect(dry.writable_formats).toEqual(expect.arrayContaining(["ork", "glb", "stl"]));
    expect(existsSync(join(dir, "rocket.glb"))).toBe(false);
    const named = await c.call("export.file", { projectId, format: "glb", path: "exports/dry.glb", dry_run: true });
    expect(named).toMatchObject({ path: "exports/dry.glb", bytes: dry.bytes, sha256: dry.sha256, dry_run: true });
    expect(existsSync(join(dir, "exports/dry.glb"))).toBe(false);
    // Only a dry run may leave the path out.
    expect(await c.request("export.file", { projectId, format: "glb" })).toMatchObject({ ok: false, error: { code: "invalid_params" } });

    // Each part option reaches the sidecar, which is the one to say it does not apply to a whole-rocket format.
    const options = {
      components: ["fins"],
      include_children: true,
      merge: true,
      instances: "all",
      placement: "design",
      tolerance: "0.05 mm",
      tab_slots: false,
      slot_clearance: "0.2 mm",
      min_wall: "1 mm",
      bed: ["200 mm", "200 mm", "180 mm"],
    } as const;
    for (const [key, value] of Object.entries(options)) {
      const r = await c.request("export.file", { projectId, format: "glb", dry_run: true, [key]: value });
      expect(r, key).toMatchObject({ ok: false, error: { code: "api_error", message: `\`${key}\` does not apply to glb, which holds the whole rocket` } });
    }
    // The part formats are in the contract; a malformed option never reaches the sidecar.
    // 3MF holds the whole rocket like STL (one object per solid); the others need chosen parts.
    expect(await c.call("export.file", { projectId, format: "3mf", dry_run: true })).toMatchObject({ path: "rocket.3mf", dry_run: true });
    for (const format of ["step", "dxf", "svg"] as const) {
      expect(await c.request("export.file", { projectId, format, dry_run: true }), format).toMatchObject({ ok: false, error: { code: "api_error" } });
    }
    for (const bad of [{ components: "fins" }, { instances: "two" }, { placement: "upright" }, { tolerance: 0.05 }, { bed: ["200 mm", "200 mm"] }, { tab_slots: "no" }]) {
      expect(await c.request("export.file", { projectId, format: "stl", dry_run: true, ...(bad as object) }), JSON.stringify(bad)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    }
  });

  it("export.file refuses a field it does not know instead of dropping it, and writes nothing", async () => {
    const path = join(dir, "exports/misspelled.stl");
    // `dryRun` for `dry_run`: dropped, it would make this a write over `path`.
    const r = await c.request("export.file", { projectId, format: "stl", components: ["fins"], path: "exports/misspelled.stl", dryRun: true } as never);
    expect(r).toMatchObject({ ok: false, error: { code: "invalid_params", message: "dryRun: unknown field" } });
    expect(existsSync(path)).toBe(false);
    expect(await c.request("export.preview", { projectId, format: "stl", components: ["fins"], merged: true } as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    expect(await c.request("render", { projectId, view: "iso", scale: 2 } as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  });

  it("export.file passes the approved dry run through, and the sidecar refuses a write the design has outrun (A3)", async () => {
    const request = { projectId, format: "stl" as const, components: ["fins"] };
    const dry = await c.call("export.file", { ...request, dry_run: true });
    const approval = dry.approval;
    expect(approval, "a dry run reports what it approves").toMatchObject({ model_hash: expect.stringMatching(/^[0-9a-f]{64}$/), files: (dry.files ?? []).map((f) => f.path.split("/").at(-1)), options_digest: expect.stringMatching(/^[0-9a-f]{64}$/) });
    // A design that changed since: the sidecar's `conflict`, and nothing written.
    const stale = { ...approval!, model_hash: "0".repeat(64) };
    const refused = await c.request("export.file", { ...request, path: "exports/stale/", approved: stale });
    expect(refused).toMatchObject({ ok: false, error: { code: "api_error", api: { code: "conflict" } } });
    expect(existsSync(join(dir, "exports/stale"))).toBe(false);
    // Files other than the approved ones: refused the same way.
    const other = await c.request("export.file", { ...request, path: "exports/other/", approved: { ...approval!, files: ["elsewhere.stl"] } });
    expect(other).toMatchObject({ ok: false, error: { code: "api_error", api: { code: "conflict" } } });
    expect(existsSync(join(dir, "exports/other"))).toBe(false);
    // The approved request writes.
    const out = await c.call("export.file", { ...request, path: "exports/approved/", approved: approval! });
    expect(out.approval).toEqual(approval);
    expect(existsSync(join(dir, "exports/approved", approval!.files[0]!))).toBe(true);
    // A malformed approval never reaches the sidecar.
    for (const bad of [{ approved: "yes" }, { approved: { ...approval!, extra: 1 } }, { approved: { files: approval!.files } }, { approved: { model_hash: approval!.model_hash, files: approval!.files } }, { approved: { ...approval!, model_hash: "ABC" } }, { approved: { ...approval!, files: [3] } }]) {
      expect(await c.request("export.file", { ...request, path: "exports/bad/", ...(bad as object) } as never), JSON.stringify(bad)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    }
    expect(existsSync(join(dir, "exports/bad"))).toBe(false);
    // A preview writes nothing, so an approval is dropped there like `path`.
    expect(await c.request("export.preview", { ...request, approved: approval! } as never)).toMatchObject({ ok: true });
  });

  it("export.preview checks the request as a dry run and forwards it to the sidecar's internal export_preview", async () => {
    // A malformed option never reaches the sidecar.
    for (const bad of [{}, { format: "nope" }, { components: "fins" }, { instances: "two" }, { tolerance: 0.05 }, { bed: ["200 mm"] }]) {
      expect(await c.request("export.preview", { projectId, ...(bad as object) } as never), JSON.stringify(bad)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    }
    // `path`, `allow_outside` and `dry_run` are dropped, not refused: a preview writes nothing, so a page socket may send its dry-run request as it is.
    const path = join(outside, "preview.stl");
    const request = { projectId, format: "stl" as const, components: ["fins"] };
    const r = await c.request("export.preview", { ...request, path, allow_outside: true, dry_run: true } as never);
    expect(existsSync(path)).toBe(false);
    expect(r, JSON.stringify(r).slice(0, 400)).toMatchObject({ ok: true });
    if (!r.ok) return;
    const preview = r.result as RpcResult<"export.preview">;
    const dry = await c.call("export.file", { ...request, dry_run: true });
    expect(preview.svg).toBeNull();
    expect(preview.coarsened).toBe(false);
    expect(preview.solids.length).toBeGreaterThan(0);
    expect(preview.solids.map((s) => s.name)).toEqual((dry.solids ?? []).map((s) => s.name));
    for (const [k, s] of preview.solids.entries()) {
      const { positions, indices } = decodePreviewSolid(s);
      expect(indices.length, s.name).toBeGreaterThan(0);
      expect(indices.length / 3, s.name).toBe(dry.solids![k]!.triangles);
      // The bounds are the dry run's, and the f32 positions reach them.
      expect(s.min_mm, s.name).toEqual(dry.solids![k]!.min_mm);
      expect(s.max_mm, s.name).toEqual(dry.solids![k]!.max_mm);
      for (let a = 0; a < 3; a++) {
        let lo = Infinity;
        let hi = -Infinity;
        for (let i = a; i < positions.length; i += 3) {
          lo = Math.min(lo, positions[i]!);
          hi = Math.max(hi, positions[i]!);
        }
        expect(Math.abs(lo - s.min_mm[a]!), s.name).toBeLessThan(1e-3);
        expect(Math.abs(hi - s.max_mm[a]!), s.name).toBeLessThan(1e-3);
      }
    }
  });

  it("motor.search answers the built-in library", async () => {
    const { motors } = await c.call("motor.search", { projectId, query: "C6", limit: 5 });
    expect(motors.length).toBeGreaterThan(0);
    expect(motors[0]!.id).toMatch(/:/);
  });

  it("reads a typed ~ as home for both import and export (D18)", async () => {
    vi.stubEnv("HOME", outside);
    try {
      writeFileSync(join(outside, "Tilde_C6.eng"), ENG);
      expect((await c.call("import.file", { projectId, path: "~/Tilde_C6.eng", kind: "motor", dry_run: true })).dry_run).toBe(true);
      // Home is outside the project, so a renderer's export there is refused rather than landing in a folder called `~`.
      expect(await c.request("export.file", { projectId, format: "ork", path: "~/out.ork" })).toMatchObject({ ok: false, error: { code: "api_error" } });
      expect(existsSync(join(dir, "~"))).toBe(false);
      expect(existsSync(join(outside, "out.ork"))).toBe(false);
    } finally {
      vi.unstubAllEnvs();
    }
  });

  it("import.file reads a motor from outside the project", async () => {
    const path = join(outside, "Acme_T1.eng");
    writeFileSync(path, "; test motor\nT1 18 70 0 0.0125 0.0242 RW\n0.05 10.0\n0.5 8.0\n1.0 0.0\n");
    const out = await c.call("import.file", { projectId, path, kind: "motor", dry_run: true });
    expect(out.dry_run).toBe(true);
    expect(await c.request("import.file", { projectId, path, kind: "nope" as never })).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  });

  it("component.remove previews through the sidecar and refuses an unknown part", async () => {
    const { components } = (await c.call("model.get", { projectId })).model!;
    const leaf = components.find((x) => !components.some((y) => y.parent === x.id))!;
    const dry = await c.call("component.remove", { projectId, id: leaf.id, dry_run: true });
    expect(dry.dry_run).toBe(true);
    expect(await c.request("component.remove", { projectId, id: "no-such-part" })).toMatchObject({ ok: false, error: { code: "api_error" } });
  });

  it("a misspelled dry-run flag is refused, never dropped into a real change", async () => {
    const before = (await c.call("model.get", { projectId })).model!;
    const part = before.components[0]!;
    const ops = [{ op: "replace", path: `/c/${part.id}/name`, value: "Renamed by dryRun" }];
    expect(await c.request("model.patch", { projectId, ops, dryRun: true } as never)).toMatchObject({ ok: false, error: { code: "invalid_params", message: "dryRun: unknown field" } });
    expect(await c.request("history.restore", { projectId, version: "step:1", dryRun: true } as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    expect(await c.request("run.delete", { projectId, run: "baseline/aaaaaaaaaaaa", dryRun: true } as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
    const after = (await c.call("model.get", { projectId })).model!;
    expect(after.components.find((x) => x.id === part.id)?.name).toBe(part.name);
  });

  it("render draws a 2D view and validates the view", async () => {
    const out = await c.call("render", { projectId, view: "profile", width: 320, height: 200 });
    expect(out.path).toMatch(/\.png$/);
    expect(await c.request("render", { projectId, view: "nope" as never })).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  }, 60_000);

  it("serves a drawing the render wrote, and nothing else from renders/", async () => {
    const out = await c.call("render", { projectId, view: "fin" });
    expect(out.path).toMatch(/^renders\/[^/]+\.png$/);
    const base = `${server.url}/api/projects/${encodeURIComponent(projectId)}/renders`;
    const ok = await fetch(`${base}/${out.path.slice("renders/".length)}?v=${out.png_sha256}`);
    expect(ok.status).toBe(200);
    expect(ok.headers.get("content-type")).toBe("image/png");
    expect(ok.headers.get("cache-control")).toBe("no-store");
    expect(createHash("sha256").update(Buffer.from(await ok.arrayBuffer())).digest("hex")).toBe(out.png_sha256);

    // The SVG sits beside the PNG but could run script as a page here.
    expect(out.svg_path).toBeDefined();
    expect((await fetch(`${base}/${out.svg_path!.slice("renders/".length)}`)).status).toBe(404);
    expect((await fetch(`${base}/missing.png`)).status).toBe(404);
    expect((await fetch(`${base}/..%2Frocketwright.png`)).status).toBe(404);
    expect((await fetch(`${base}/%E0%A4%A.png`)).status).toBe(404);
    expect((await fetch(`${server.url}/api/projects/nope/renders/x.png`)).status).toBe(404);

    // A link planted in renders/ does not reach a picture outside the project.
    writeFileSync(join(outside, "secret.png"), "not for the window");
    symlinkSync(join(outside, "secret.png"), join(dir, "renders", "link.png"));
    expect((await fetch(`${base}/link.png`)).status).toBe(404);
  }, 60_000);

  it("motor.show returns a motor and its curve", async () => {
    const { info, curve } = await c.call("motor.show", { projectId, id: "generic:RW_C6G" });
    expect(info.id).toBe("generic:RW_C6G");
    expect(curve.points.length).toBeGreaterThan(2);
    expect(await c.request("motor.show", { projectId, id: "generic:NOPE" })).toMatchObject({ ok: false, error: { code: "api_error" } });
  });

  it("run.delete reaches the sidecar and validates its params", async () => {
    expect(await c.request("run.delete", { projectId, run: "baseline/aaaaaaaaaaaa", dry_run: true })).toMatchObject({ ok: false, error: { code: "api_error", api: { code: "not_found" } } });
    expect(await c.request("run.delete", { projectId } as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  });

  it("project.restartSidecar leaves a healthy sidecar alone and validates its params", async () => {
    expect(await c.call("project.restartSidecar", { projectId })).toEqual({});
    expect((await c.call("project.list", {})).projects.map((p) => p.projectId)).toContain(projectId);
    expect(await c.request("project.restartSidecar", {} as never)).toMatchObject({ ok: false, error: { code: "invalid_params" } });
  });

  it("every frame matched the IF10 schemas", () => {
    expect(c.violations).toEqual([]);
  });
});
