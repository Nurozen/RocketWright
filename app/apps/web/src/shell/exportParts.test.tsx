// @vitest-environment jsdom
/**
 * The window's side of Fabricate (R7.4, step 7.6): File > Export parts…
 * opens the tab, and the panel's export runs under the one action lock with
 * typed work saved first, failures on the banner stack.
 */
import type { ExportFileRequest, ExportFileResult, ProjectInfo } from "@rw/contracts";
import { act, useRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { HostApi } from "../host/HostApi.ts";
import type { RpcLike } from "../state/rpc.ts";
import { dispatchCommand } from "./commands.ts";
import type { LifecycleState } from "./lifecycle.ts";
import { partsExportedNotice, useProjectActions, type ProjectActions, type SurfaceHandle } from "./useProjectActions.tsx";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const REQUEST: ExportFileRequest = { projectId: "a", format: "stl", components: ["body"], include_children: true, fileNames: ["body.stl", "fins.stl"], defaultName: "body.stl" };

function harness(exportFile: HostApi["exportFile"], flush: () => Promise<string[]> = async () => []) {
  const calls: { method: string; params: unknown }[] = [];
  const client = { call: async (method: string, params: unknown) => (calls.push({ method, params }), { path: "x", bytes: 1, sha256: "0".repeat(64) }) } as unknown as RpcLike;
  const openFabricate = vi.fn<() => void>();
  const surface: SurfaceHandle = { flush, hasUnsavedWork: () => false, exportChoices: () => ({}) as never, disconnect: () => undefined, reconnect: () => undefined, openProviders: () => undefined, openFabricate };
  const host = { exportFile } as unknown as HostApi;
  const box: { actions: ProjectActions | null } = { actions: null };
  function Probe() {
    const lifecycle = useRef<LifecycleState>({ phase: "project", projectId: "a" });
    const surfaceRef = useRef<SurfaceHandle | null>(surface);
    const info = useRef<ProjectInfo | null>(null);
    const actions = useProjectActions({ client, host, lifecycle, surface: surfaceRef, info, show: () => undefined, closed: () => undefined });
    box.actions = actions;
    return (
      <>
        <div data-testid="banners">{actions.banners}</div>
        {actions.overlays}
      </>
    );
  }
  return { calls, openFabricate, Probe, actions: () => box.actions! };
}

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

async function mount(Probe: () => React.JSX.Element) {
  const el = document.createElement("div");
  document.body.append(el);
  await act(async () => {
    root = createRoot(el);
    root.render(<Probe />);
  });
}

const banner = (id: string) => document.querySelector(`[data-testid="${id}"]`)?.textContent ?? null;

describe("File > Export parts…", () => {
  it("opens the Fabricate tab", async () => {
    const h = harness(async () => ({ canceled: true }));
    await mount(h.Probe);
    await act(async () => void dispatchCommand({ id: "file.exportParts" }, h.actions().commands));
    expect(h.openFabricate).toHaveBeenCalledTimes(1);
  });
});

describe("the panel's export", () => {
  it("asks the host with the request, and writes through the sidecar with only the part options", async () => {
    const written: ExportFileResult = { canceled: false, out: { path: "/o/body.stl", bytes: 1, sha256: "0".repeat(64) }, written: ["/o/body.stl"] };
    const exportFile = vi.fn<HostApi["exportFile"]>(async (_r, write) => (await write("exports/"), written));
    const h = harness(exportFile);
    await mount(h.Probe);
    let result: ExportFileResult | null = null;
    await act(async () => {
      result = await h.actions().exportParts(REQUEST);
    });
    expect(result).toEqual(written);
    expect(exportFile.mock.calls[0]![0]).toEqual(REQUEST);
    expect(h.calls).toEqual([{ method: "export.file", params: { projectId: "a", format: "stl", path: "exports/", components: ["body"], include_children: true } }]);
    expect(h.actions().running.current).toBe(false);
  });

  it("announces a Quick export's files on the banner stack, and nothing for the panel's own export", async () => {
    const out = { path: "/o/fins-1.stl", bytes: 1, sha256: "0".repeat(64), files: ["fins-1", "fins-2", "fins-3"].map((n) => ({ path: `/o/${n}.stl`, bytes: 1, sha256: "0".repeat(64) })) };
    const written: ExportFileResult = { canceled: false, out, written: out.files.map((f) => f.path) };
    const h = harness(async (_r, write) => (await write("/o/"), written));
    await mount(h.Probe);
    await act(async () => void (await h.actions().exportParts(REQUEST)));
    expect(banner("project-actions.notice")).toBeNull();
    await act(async () => void (await h.actions().exportParts(REQUEST, { notice: true })));
    expect(banner("project-actions.notice")).toContain("Exported 3 files to /o.");
  });

  it("writes through the sidecar with the approval the request is bound to (A3)", async () => {
    const approved = { model_hash: "e".repeat(64), files: ["body.stl", "fins.stl"], options_digest: "d".repeat(64) };
    const exportFile = vi.fn<HostApi["exportFile"]>(async (_r, write) => (await write("exports/"), { canceled: false, out: { path: "exports/body.stl", bytes: 1, sha256: "0".repeat(64) } }));
    const h = harness(exportFile);
    await mount(h.Probe);
    await act(async () => void (await h.actions().exportParts({ ...REQUEST, approved })));
    expect(h.calls).toEqual([{ method: "export.file", params: { projectId: "a", format: "stl", path: "exports/", components: ["body"], include_children: true, approved } }]);
  });

  it("a write the design outran answers with the conflict, and a Quick export says in words that nothing was written", async () => {
    const refused: ExportFileResult = { canceled: true, conflict: "the model changed after this export was approved; nothing written" };
    const h = harness(async () => refused);
    await mount(h.Probe);
    let result: ExportFileResult | null = null;
    await act(async () => {
      result = await h.actions().exportParts(REQUEST);
    });
    expect(result).toEqual(refused);
    // The panel says it itself; no failure banner either way.
    expect(banner("project-actions.notice")).toBeNull();
    expect(banner("project-actions.error")).toBeNull();
    await act(async () => void (await h.actions().exportParts(REQUEST, { notice: true })));
    expect(banner("project-actions.notice")).toContain("The design changed after you pressed Export, so nothing was written.");
    expect(h.actions().running.current).toBe(false);
  });

  it("names the one file a Quick export wrote", () => {
    const out = { path: "/o/fins.stl", bytes: 1, sha256: "0".repeat(64), files: [{ path: "/o/fins.stl", bytes: 1, sha256: "0".repeat(64) }] };
    expect(partsExportedNotice(out, ["/o/fins.stl"])).toEqual({ tone: "success", text: "Exported to /o/fins.stl." });
    expect(partsExportedNotice({ ...out, skipped: ["chute"] }, undefined).tone).toBe("warning");
  });

  it("refuses while another project action runs, and says so", async () => {
    let release: () => void = () => undefined;
    const exportFile = vi.fn<HostApi["exportFile"]>(() => new Promise((r) => (release = () => r({ canceled: true }))));
    const h = harness(exportFile);
    await mount(h.Probe);
    let first: Promise<ExportFileResult | null> = Promise.resolve(null);
    await act(async () => {
      first = h.actions().exportParts(REQUEST);
    });
    let second: ExportFileResult | null | undefined;
    await act(async () => {
      second = await h.actions().exportParts(REQUEST);
    });
    expect(second).toBeNull();
    expect(banner("project-actions.error")).toContain("Another project action is still running");
    await act(async () => {
      release();
      expect(await first).toEqual({ canceled: true });
    });
  });

  it("shows a failure on the banner stack and answers null", async () => {
    const h = harness(() => Promise.reject(new Error("disk full")));
    await mount(h.Probe);
    let result: ExportFileResult | null | undefined;
    await act(async () => {
      result = await h.actions().exportParts(REQUEST);
    });
    expect(result).toBeNull();
    expect(banner("project-actions.error")).toContain("disk full");
  });

  it("saves typed work first; when that fails and the person keeps editing, nothing is written", async () => {
    const exportFile = vi.fn<HostApi["exportFile"]>(async () => ({ canceled: true }));
    const h = harness(exportFile, async () => ["Length: not a number"]);
    await mount(h.Probe);
    let pending: Promise<ExportFileResult | null> = Promise.resolve(null);
    await act(async () => {
      pending = h.actions().exportParts(REQUEST);
    });
    const keep = [...document.querySelectorAll("button")].find((b) => b.textContent === "Keep editing");
    await act(async () => keep!.click());
    let result: ExportFileResult | null | undefined;
    await act(async () => {
      result = await pending;
    });
    expect(result).toBeNull();
    expect(exportFile).not.toHaveBeenCalled();
    expect(h.actions().running.current).toBe(false);
  });
});
