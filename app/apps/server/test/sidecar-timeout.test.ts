/**
 * R3.5, R7.4: the sidecar call's timeout is chosen by tool name. A part
 * export or its preview, or a call that has custom parts built, may run past
 * the SDK's 60 s default, so those get 300 s; everything else keeps the default.
 */
import { describe, expect, it } from "vitest";
import { LONG_TOOL_TIMEOUT_MS, SidecarClient, toolRequestOptions } from "../src/sidecar/SidecarClient.ts";

describe("sidecar tool timeout", () => {
  it("gives exports and calls that build custom parts 300 s and leaves other tools at the SDK default", () => {
    expect(LONG_TOOL_TIMEOUT_MS).toBe(300_000);
    expect(toolRequestOptions("export_file")).toEqual({ timeout: 300_000 });
    expect(toolRequestOptions("export_preview")).toEqual({ timeout: 300_000 });
    for (const name of ["part_edit", "part_get", "part_names", "component_faces", "part_measure", "part_sketch", "part_render", "part_place", "part_import_body", "render", "model_patch", "history_restore", "snapshot_restore"]) expect(toolRequestOptions(name), name).toEqual({ timeout: 300_000 });
    for (const name of ["model_get", "part_list", "render_store", "import_file", "simulate", "export"]) expect(toolRequestOptions(name), name).toBeUndefined();
  });

  it("passes the options to the SDK's callTool with the same three-argument call", async () => {
    const seen: unknown[][] = [];
    const sc = new SidecarClient();
    // Stands in for the connected SDK client; only `callTool` is reached.
    (sc as unknown as { client: unknown }).client = {
      callTool: (...a: unknown[]) => {
        seen.push(a);
        return Promise.resolve({ content: [] });
      },
    };
    await sc.callTool("export_preview", { format: "stl", components: ["fins"] }, { "rw/origin": "ui" });
    await sc.callTool("model_get", {}, {});
    expect(seen).toEqual([
      [{ name: "export_preview", arguments: { format: "stl", components: ["fins"] }, _meta: { "rw/origin": "ui" } }, { timeout: 300_000 }],
      [{ name: "model_get", arguments: {}, _meta: {} }, undefined],
    ]);
  });
});
