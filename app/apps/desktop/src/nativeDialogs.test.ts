import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DESKTOP_INVOKE_CHANNELS, type DesktopBoot, type DisplayUnits, type HostRequest } from "@rw/contracts";
import { CONSENT_ACCEPT_BUTTON, CONSENT_CANCEL_BUTTON, CONSENT_DEADLINE_MS, createConsentDialogs, exportFileParams, exportRequest, registerDesktopServices, REPLACE_ACCEPT_BUTTON, REPLACE_CANCEL_BUTTON, WRITTEN_PATHS_MAX, type ConsentBoxOptions, type ConsentDialogLike, type DesktopServices, type DialogLike, type HandlerIpc } from "./nativeDialogs.ts";
import type { Preferences } from "./preferences.ts";
import type { Recents } from "./recents.ts";

type Handler = (event: { sender: unknown }, ...args: unknown[]) => unknown;

interface FakeWindow {
  webContents: object;
  isDestroyed(): boolean;
}

function setup(opts: { headless?: boolean; window?: FakeWindow | null; exportFile?: DesktopServices<FakeWindow>["exportFile"]; hiddenSaveDir?: string; writeText?: DesktopServices<FakeWindow>["writeText"]; existing?: string[] } = {}) {
  const writeText = opts.writeText ?? vi.fn<DesktopServices<FakeWindow>["writeText"]>(() => Promise.resolve());
  const handlers = new Map<string, Handler>();
  const ipc: HandlerIpc = {
    handle: (channel, listener) => void handlers.set(channel, listener),
    removeHandler: (channel) => void handlers.delete(channel),
  };
  const win: FakeWindow = { webContents: {}, isDestroyed: () => false };
  const dialog: DialogLike<FakeWindow> = {
    showOpenDialog: vi.fn<DialogLike<FakeWindow>["showOpenDialog"]>(() => Promise.resolve({ canceled: false, filePaths: ["/picked"] })),
    showSaveDialog: vi.fn<DialogLike<FakeWindow>["showSaveDialog"]>(() => Promise.resolve({ canceled: false, filePath: "/saved" })),
    showMessageBox: vi.fn<DialogLike<FakeWindow>["showMessageBox"]>(() => Promise.resolve({ response: REPLACE_CANCEL_BUTTON })),
  };
  const existing = new Set(opts.existing ?? []);
  const exists = vi.fn<DesktopServices<FakeWindow>["exists"]>((path) => Promise.resolve(existing.has(path)));
  const showItemInFolder = vi.fn<DesktopServices<FakeWindow>["showItemInFolder"]>();
  const relaunch = vi.fn<() => void>();
  const setDirty = vi.fn<(dirty: boolean) => void>();
  const flushDone = vi.fn<(result: { id: number; problems: string[] }) => void>();
  const dirtyAnswer = vi.fn<(result: { id: number; dirty: boolean }) => void>();
  const recents: Recents = {
    list: vi.fn<Recents["list"]>(() => Promise.resolve([{ dir: "/a", name: "A", lastOpened: "t", status: "ok" }])),
    see: vi.fn<Recents["see"]>(() => Promise.resolve()),
    remove: vi.fn<Recents["remove"]>(() => Promise.resolve()),
    pickLastActive: vi.fn<Recents["pickLastActive"]>(() => Promise.resolve(null)),
  };
  let documents = "/docs";
  const boot: { value: DesktopBoot } = { value: { activeProjectId: null, notice: null } };
  const documentsCalls = { count: 0 };
  const prefs = { get: vi.fn<Preferences["get"]>(() => ({ window: null, view: {}, lastTab: "results", defaultDisplayUnits: null })), update: vi.fn<Preferences["update"]>(() => Promise.resolve()) };
  const openProviders = vi.fn<() => void>();
  const dispose = registerDesktopServices({
    ipc,
    dialog,
    window: () => (opts.window === undefined ? win : opts.window),
    documents: () => {
      documentsCalls.count += 1;
      return documents;
    },
    recents,
    boot: () => boot.value,
    relaunch,
    prefs,
    openProviders,
    setDirty,
    flushDone,
    dirtyAnswer,
    writeText,
    exists,
    showItemInFolder,
    ...(opts.headless !== undefined ? { headless: opts.headless } : {}),
    ...(opts.exportFile !== undefined ? { exportFile: opts.exportFile } : {}),
    ...(opts.hiddenSaveDir !== undefined ? { hiddenSaveDir: opts.hiddenSaveDir } : {}),
  });
  const call = (channel: string, ...args: unknown[]): Promise<unknown> => {
    const handler = handlers.get(channel);
    if (handler === undefined) throw new Error(`no handler: ${channel}`);
    return Promise.resolve().then(() => handler({ sender: win.webContents }, ...args));
  };
  const callAs = (sender: unknown, channel: string, ...args: unknown[]): Promise<unknown> => Promise.resolve().then(() => handlers.get(channel)!({ sender }, ...args));
  return { handlers, win, dialog, recents, boot, relaunch, prefs, openProviders, setDirty, flushDone, dirtyAnswer, writeText, exists, showItemInFolder, documentsCalls, setDocuments: (d: string) => (documents = d), call, callAs, dispose };
}

const c = DESKTOP_INVOKE_CHANNELS;
const OWNED = [c.boot, c.pickFolder, c.pickFile, c.saveCsv, c.exportFile, c.showInFolder, c.recents, c.removeRecent, c.setActiveProject, c.setDirty, c.flushDone, c.dirtyAnswer, c.relaunch, c.prefs, c.setPrefs, c.openProviders];

describe("sender check", () => {
  it("registers the services it owns and removes them", () => {
    const t = setup();
    expect([...t.handlers.keys()].sort()).toEqual([...OWNED].sort());
    t.dispose();
    expect(t.handlers.size).toBe(0);
  });

  it.each(OWNED)("refuses the agent pane's guest on %s", async (channel) => {
    const t = setup();
    await expect(t.callAs({ guest: true }, channel, null)).rejects.toThrow("not the app window");
    expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(t.recents.list).not.toHaveBeenCalled();
    expect(t.recents.see).not.toHaveBeenCalled();
    expect(t.recents.remove).not.toHaveBeenCalled();
    expect(t.dialog.showMessageBox).not.toHaveBeenCalled();
    expect(t.showItemInFolder).not.toHaveBeenCalled();
  });

  it("refuses every call before the window exists, and after it is destroyed", async () => {
    await expect(setup({ window: null }).callAs({}, c.boot)).rejects.toThrow("not the app window");
    const gone = setup({ window: { webContents: {}, isDestroyed: () => true } });
    await expect(gone.callAs(gone.win.webContents, c.boot)).rejects.toThrow("not the app window");
  });
});

describe("preferences and Agent providers (R3.4)", () => {
  it("answers prefs from what main holds", async () => {
    const t = setup();
    await expect(t.call(c.prefs)).resolves.toMatchObject({ lastTab: "results" });
  });

  it("passes a checked patch on, never the window bounds", async () => {
    const t = setup();
    await t.call(c.setPrefs, { lastTab: "results", window: { x: 0, y: 0, width: 1, height: 1 } });
    expect(t.prefs.update).toHaveBeenCalledWith({ lastTab: "results" });
  });

  it("refuses a patch that is not an object", async () => {
    const t = setup();
    await expect(t.call(c.setPrefs, "nope")).rejects.toThrow(TypeError);
  });

  it("opens the providers panel, and reports a failure to the page", async () => {
    const t = setup();
    await t.call(c.openProviders);
    expect(t.openProviders).toHaveBeenCalledOnce();
    t.openProviders.mockImplementationOnce(() => {
      throw new Error("the agent pane is not open");
    });
    await expect(t.call(c.openProviders)).rejects.toThrow("not open");
  });
});

describe("setDirty", () => {
  it("tells main what the page says, and refuses anything but a boolean", async () => {
    const t = setup();
    await t.call(c.setDirty, true);
    await t.call(c.setDirty, false);
    expect(t.setDirty.mock.calls).toEqual([[true], [false]]);
    await expect(t.call(c.setDirty, "yes")).rejects.toThrow(/boolean/);
  });
});

describe("dirtyAnswer", () => {
  it("passes on a well-formed answer and refuses anything else", async () => {
    const t = setup();
    await t.call(c.dirtyAnswer, { id: 4, dirty: true });
    expect(t.dirtyAnswer.mock.calls).toEqual([[{ id: 4, dirty: true }]]);
    for (const bad of [null, "x", { id: "4", dirty: true }, { id: 4 }, { id: 4, dirty: "yes" }]) await expect(t.call(c.dirtyAnswer, bad)).rejects.toThrow(/dirtyAnswer/);
  });
});

describe("flushDone", () => {
  it("hands main the page's answer, and refuses anything else", async () => {
    const t = setup();
    await t.call(c.flushDone, { id: 3, problems: ["Delay: needs a number"] });
    expect(t.flushDone.mock.calls).toEqual([[{ id: 3, problems: ["Delay: needs a number"] }]]);
    for (const bad of [null, "x", { id: "3", problems: [] }, { id: 3 }, { id: 3, problems: [1] }]) await expect(t.call(c.flushDone, bad)).rejects.toThrow(/flushDone/);
  });
});

describe("relaunch", () => {
  it("relaunches when the app window asks", async () => {
    const t = setup();
    await t.call(c.relaunch);
    expect(t.relaunch).toHaveBeenCalledOnce();
  });
});

describe("pickers", () => {
  it("opens the folder picker on Documents with folder creation, parented to the app window", async () => {
    const t = setup();
    await expect(t.call(c.pickFolder)).resolves.toBe("/picked");
    expect(t.dialog.showOpenDialog).toHaveBeenCalledWith(t.win, { defaultPath: "/docs", properties: ["openDirectory", "createDirectory"] });
  });

  it("reads Documents for each dialog, not at registration", async () => {
    const t = setup();
    expect(t.documentsCalls.count).toBe(0);
    await t.call(c.pickFolder);
    t.setDocuments("/elsewhere");
    await t.call(c.pickFolder);
    expect(vi.mocked(t.dialog.showOpenDialog).mock.calls.map((x) => x[1].defaultPath)).toEqual(["/docs", "/elsewhere"]);
  });

  it("uses a stub installed after registration", async () => {
    const t = setup();
    const stub = vi.fn<DialogLike<FakeWindow>["showOpenDialog"]>(() => Promise.resolve({ canceled: false, filePaths: ["/stubbed"] }));
    t.dialog.showOpenDialog = stub;
    await expect(t.call(c.pickFile)).resolves.toBe("/stubbed");
    expect(stub).toHaveBeenCalledOnce();
  });

  it("keeps the file picker to files and passes known options only", async () => {
    const t = setup();
    await t.call(c.pickFile, { title: "Import", defaultPath: "/work", filters: [{ name: "OpenRocket", extensions: ["ork", 3] }, "bad"], properties: ["multiSelections"], extra: 1 });
    expect(t.dialog.showOpenDialog).toHaveBeenCalledWith(t.win, { title: "Import", defaultPath: "/work", filters: [{ name: "OpenRocket", extensions: ["ork"] }], properties: ["openFile"] });
  });

  it("treats non-object options as none", async () => {
    const t = setup();
    await t.call(c.pickFile, "nonsense");
    expect(t.dialog.showOpenDialog).toHaveBeenCalledWith(t.win, { defaultPath: "/docs", properties: ["openFile"] });
  });

  it("returns null when cancelled or empty", async () => {
    const t = setup();
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: true, filePaths: ["/ignored"] });
    await expect(t.call(c.pickFolder)).resolves.toBeNull();
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: false, filePaths: [] });
    await expect(t.call(c.pickFile)).resolves.toBeNull();
  });

  it("never shows a dialog on a hidden run", async () => {
    const t = setup({ headless: true });
    await expect(t.call(c.pickFolder)).resolves.toBeNull();
    await expect(t.call(c.pickFile)).resolves.toBeNull();
    expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
  });
});

describe("Results CSV save", () => {
  const CSV = { defaultName: "results-baseline.csv", text: "run,sim\nBaseline,baseline\n" };

  it("asks where with the CSV filter, in Documents, and writes only to the path the person chose", async () => {
    const t = setup();
    await expect(t.call(c.saveCsv, { ...CSV, path: "/etc/page-supplied" })).resolves.toEqual({ canceled: false, path: "/saved" });
    expect(t.dialog.showSaveDialog).toHaveBeenCalledWith(t.win, { title: "Export Flight data", defaultPath: "/docs/results-baseline.csv", filters: [{ name: "Flight data", extensions: ["csv"] }] });
    expect(vi.mocked(t.writeText).mock.calls).toEqual([["/saved", CSV.text]]);
  });

  it("keeps the dialog's default to a bare name, whatever the page sent", async () => {
    const t = setup();
    await t.call(c.saveCsv, { defaultName: "../../secret.csv", text: "x" });
    expect(vi.mocked(t.dialog.showSaveDialog).mock.calls[0]![1].defaultPath).toBe("/docs/secret.csv");
  });

  it("writes nothing when the save is cancelled or has no path", async () => {
    const t = setup();
    vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: true, filePath: "/ignored" });
    await expect(t.call(c.saveCsv, CSV)).resolves.toEqual({ canceled: true });
    vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: false, filePath: "" });
    await expect(t.call(c.saveCsv, CSV)).resolves.toEqual({ canceled: true });
    expect(t.writeText).not.toHaveBeenCalled();
  });

  it("rejects with why a write failed", async () => {
    const t = setup({ writeText: () => Promise.reject(new Error("EACCES: permission denied")) });
    await expect(t.call(c.saveCsv, CSV)).rejects.toThrow("EACCES");
  });

  it("never shows a dialog on a hidden run, and writes nothing without a hidden save folder", async () => {
    const t = setup({ headless: true });
    await expect(t.call(c.saveCsv, CSV)).resolves.toEqual({ canceled: true });
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(t.writeText).not.toHaveBeenCalled();
  });

  it("a hidden run with a save folder writes there, under the default name, without asking", async () => {
    const t = setup({ headless: true, hiddenSaveDir: "/out" });
    await expect(t.call(c.saveCsv, CSV)).resolves.toEqual({ canceled: false, path: "/out/results-baseline.csv" });
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(vi.mocked(t.writeText).mock.calls).toEqual([["/out/results-baseline.csv", CSV.text]]);
  });

  it("refuses a request without text or a name", async () => {
    const t = setup();
    await expect(t.call(c.saveCsv, { defaultName: "a.csv" })).rejects.toThrow(TypeError);
    await expect(t.call(c.saveCsv, null)).rejects.toThrow(TypeError);
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
  });
});

describe("export (D18)", () => {
  const OUT = { path: "/saved", bytes: 1, sha256: "x" };
  const writer = () => vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.resolve(OUT));

  it("asks where with the format's filter, then writes only to the path the person chose", async () => {
    const exportFile = writer();
    const t = setup({ exportFile });
    const request = { projectId: "p", format: "glb", defaultName: "Rocket.glb", path: "/etc/page-supplied", allow_outside: true };
    await expect(t.call(c.exportFile, request)).resolves.toEqual({ canceled: false, out: OUT, written: ["/saved"] });
    expect(t.dialog.showSaveDialog).toHaveBeenCalledWith(t.win, { title: "Export 3D model", defaultPath: "/docs/Rocket.glb", filters: [{ name: "3D model", extensions: ["glb"] }], properties: ["showOverwriteConfirmation", "createDirectory"] });
    expect(exportFile.mock.calls).toEqual([[{ projectId: "p", format: "glb", defaultName: "Rocket.glb" }, "/saved"]]);
  });

  it("keeps the dialog in Documents whatever folder the page names", async () => {
    const t = setup({ exportFile: writer() });
    await t.call(c.exportFile, { projectId: "p", format: "ork", defaultName: "../../etc/a.ork" });
    expect(vi.mocked(t.dialog.showSaveDialog).mock.calls[0]![1].defaultPath).toBe("/docs/a.ork");
  });

  it("passes the run a CSV needs", async () => {
    const exportFile = writer();
    const t = setup({ exportFile });
    await t.call(c.exportFile, { projectId: "p", format: "csv", run: "baseline/r1" });
    expect(exportFile.mock.calls[0]![0]).toEqual({ projectId: "p", format: "csv", run: "baseline/r1" });
  });

  it("writes nothing when the person cancels, or on a hidden run", async () => {
    const exportFile = writer();
    const t = setup({ exportFile });
    vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: true });
    await expect(t.call(c.exportFile, { projectId: "p", format: "stl" })).resolves.toEqual({ canceled: true });
    const hidden = setup({ exportFile, headless: true });
    await expect(hidden.call(c.exportFile, { projectId: "p", format: "stl" })).resolves.toEqual({ canceled: true });
    expect(hidden.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(exportFile).not.toHaveBeenCalled();
  });

  it("refuses a malformed request and a window that is not the app's, before any dialog", async () => {
    const t = setup({ exportFile: writer() });
    await expect(t.call(c.exportFile, { projectId: "p", format: "constructor" })).rejects.toThrow("exportFile");
    await expect(t.callAs({}, c.exportFile, { projectId: "p", format: "ork" })).rejects.toThrow("not the app window");
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
  });

  it("says so when there is no server to write through", async () => {
    await expect(setup().call(c.exportFile, { projectId: "p", format: "ork" })).rejects.toThrow("not connected");
  });
});

describe("part export (R7.2, R7.4)", () => {
  const file = (path: string) => ({ path, bytes: 10, sha256: "s" });
  const PARTS = { path: "fins-1.stl", bytes: 10, sha256: "s", files: [file("fins-1.stl"), file("fins-2.stl"), file("fins-3.stl")] };
  const NAMES = ["fins-1.stl", "fins-2.stl", "fins-3.stl"];
  const HASH = "a".repeat(64);
  const DIGEST = "b".repeat(64);
  /** The dry run's approval of `files`, which a part export carries. */
  const approval = (files: readonly string[]) => ({ model_hash: HASH, files: [...files], options_digest: DIGEST });
  const PART = { projectId: "p", format: "stl", components: ["fins"], instances: "all", fileNames: NAMES, approved: approval(NAMES) } as const;
  const writer = (out: object = PARTS) => vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.resolve(out as never));

  it("copies each part option by name and drops everything else, path and allow_outside included", () => {
    const request = exportRequest({
      projectId: "p",
      format: "3mf",
      components: ["nose", "fins"],
      include_children: true,
      merge: false,
      instances: "one",
      placement: "design",
      tolerance: "0.05 mm",
      tab_slots: false,
      slot_clearance: 0,
      min_wall: "1 mm",
      bed: ["220 mm", "220 mm", "250 mm"],
      fileNames: ["nose.3mf"],
      approved: approval(["nose.3mf"]),
      path: "/etc/passwd",
      allow_outside: false,
      dry_run: true,
      extra: 1,
    });
    expect(request).toEqual({ projectId: "p", format: "3mf", components: ["nose", "fins"], include_children: true, merge: false, instances: "one", placement: "design", tolerance: "0.05 mm", tab_slots: false, slot_clearance: 0, min_wall: "1 mm", bed: ["220 mm", "220 mm", "250 mm"], fileNames: ["nose.3mf"], approved: approval(["nose.3mf"]) });
    expect(exportFileParams(request, "/out/nose.3mf")).toEqual({ projectId: "p", format: "3mf", path: "/out/nose.3mf", allow_outside: true, components: ["nose", "fins"], include_children: true, merge: false, instances: "one", placement: "design", tolerance: "0.05 mm", tab_slots: false, slot_clearance: 0, min_wall: "1 mm", bed: ["220 mm", "220 mm", "250 mm"], approved: approval(["nose.3mf"]) });
  });

  it("does not let the page change a checked array after the check", () => {
    const components = ["fins"];
    const request = exportRequest({ projectId: "p", format: "stl", components, approved: approval(["fins.stl"]) });
    components.push("nose");
    expect(request.components).toEqual(["fins"]);
  });

  it.each([
    ["components not a list", { components: "fins" }],
    ["a component that is not a name", { components: ["fins", 3] }],
    ["an empty component", { components: [""] }],
    ["a component with a newline", { components: ["fins\nnose"] }],
    ["instances", { instances: "many" }],
    ["placement", { placement: "flat" }],
    ["a flag that is not a boolean", { merge: "yes" }],
    ["a length that is a number", { tolerance: 0.01 }],
    ["a length with a bidi override", { min_wall: "1‮ mm" }],
    ["a bed of two lengths", { bed: ["1 mm", "1 mm"] }],
    ["a file name with a folder", { fileNames: ["../fins.stl", "nose.stl"] }],
    ["a file name with a backslash", { fileNames: ["a\\fins.stl"] }],
    ["a file name of another format", { fileNames: ["fins.step"] }],
    ["a file name repeated", { fileNames: ["fins.stl", "FINS.stl"] }],
    ["file names not a list", { fileNames: "fins.stl" }],
  ])("refuses %s before any dialog", async (_what, bad) => {
    const exportFile = writer();
    const t = setup({ exportFile });
    await expect(t.call(c.exportFile, { projectId: "p", format: "stl", components: ["fins"], ...bad })).rejects.toThrow(TypeError);
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(exportFile).not.toHaveBeenCalled();
  });

  it("asks for a file when the dry run names one, opening on that name", async () => {
    const exportFile = writer({ path: "/saved", bytes: 1, sha256: "x", files: [file("/saved")] });
    const t = setup({ exportFile });
    await expect(t.call(c.exportFile, { projectId: "p", format: "stl", components: ["fins"], fileNames: ["fins.stl"], approved: approval(["fins.stl"]) })).resolves.toMatchObject({ canceled: false, written: ["/saved"] });
    expect(vi.mocked(t.dialog.showSaveDialog).mock.calls[0]![1]).toMatchObject({ defaultPath: "/docs/fins.stl", properties: ["showOverwriteConfirmation", "createDirectory"] });
    expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(exportFile.mock.calls[0]![1]).toBe("/saved");
  });

  it("asks for a folder when the dry run names several, and writes into it", async () => {
    const exportFile = writer();
    const t = setup({ exportFile });
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: false, filePaths: ["/out"] });
    await expect(t.call(c.exportFile, PART)).resolves.toEqual({ canceled: false, out: PARTS, written: ["/out/fins-1.stl", "/out/fins-2.stl", "/out/fins-3.stl"] });
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(t.dialog.showOpenDialog).toHaveBeenCalledWith(t.win, { title: "Choose a folder for 3 3D print mesh files", defaultPath: "/docs", properties: ["openDirectory", "createDirectory"] });
    expect(vi.mocked(t.exists).mock.calls.map(([p]) => p)).toEqual(["/out/fins-1.stl", "/out/fins-2.stl", "/out/fins-3.stl"]);
    expect(t.dialog.showMessageBox).not.toHaveBeenCalled();
    // The trailing separator makes it a folder to the sidecar even before it exists.
    expect(exportFile.mock.calls).toEqual([[{ projectId: "p", format: "stl", components: ["fins"], instances: "all", fileNames: NAMES, approved: approval(NAMES) }, "/out/"]]);
  });

  it("asks before replacing files already in the folder, and writes nothing on Cancel", async () => {
    const exportFile = writer();
    const t = setup({ exportFile, existing: ["/out/fins-2.stl"] });
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValue({ canceled: false, filePaths: ["/out"] });
    await expect(t.call(c.exportFile, PART)).resolves.toEqual({ canceled: true });
    expect(exportFile).not.toHaveBeenCalled();
    const box = vi.mocked(t.dialog.showMessageBox).mock.calls[0]![1];
    expect(box).toMatchObject({ type: "warning", message: "Replace fins-2.stl?", buttons: ["Cancel", "Replace"], defaultId: REPLACE_CANCEL_BUTTON, cancelId: REPLACE_CANCEL_BUTTON });
    expect(box.detail).toContain("/out");
    expect(box.detail).not.toContain("fins-1.stl");

    vi.mocked(t.dialog.showMessageBox).mockResolvedValueOnce({});
    await expect(t.call(c.exportFile, PART)).resolves.toEqual({ canceled: true });
    expect(exportFile, "a box closed without an answer is not a yes").not.toHaveBeenCalled();

    vi.mocked(t.dialog.showMessageBox).mockResolvedValueOnce({ response: REPLACE_ACCEPT_BUTTON });
    await expect(t.call(c.exportFile, PART)).resolves.toMatchObject({ canceled: false });
    expect(exportFile).toHaveBeenCalledOnce();
  });

  it("lists many replaced files briefly", async () => {
    const names = Array.from({ length: 12 }, (_, i) => `fins-${i + 1}.stl`);
    const t = setup({ exportFile: writer(), existing: names.map((n) => `/out/${n}`) });
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: false, filePaths: ["/out"] });
    await t.call(c.exportFile, { ...PART, fileNames: names, approved: approval(names) });
    const box = vi.mocked(t.dialog.showMessageBox).mock.calls[0]![1];
    expect(box.message).toBe("Replace 12 files?");
    expect(box.detail).toContain("and 4 more");
  });

  it("writes nothing when the folder dialog is cancelled", async () => {
    const exportFile = writer();
    const t = setup({ exportFile });
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: true, filePaths: [] });
    await expect(t.call(c.exportFile, PART)).resolves.toEqual({ canceled: true });
    expect(exportFile).not.toHaveBeenCalled();
  });

  it("a hidden run with a save folder writes there without any dialog or prompt", async () => {
    const exportFile = writer();
    const t = setup({ exportFile, headless: true, hiddenSaveDir: "/hid", existing: ["/hid/fins-1.stl"] });
    await expect(t.call(c.exportFile, PART)).resolves.toMatchObject({ canceled: false, written: ["/hid/fins-1.stl", "/hid/fins-2.stl", "/hid/fins-3.stl"] });
    await expect(t.call(c.exportFile, { projectId: "p", format: "3mf", components: ["fins"], fileNames: ["fins.3mf"], approved: approval(["fins.3mf"]) })).resolves.toMatchObject({ canceled: false });
    expect(exportFile.mock.calls.map(([, path]) => path)).toEqual(["/hid/", "/hid/fins.3mf"]);
    expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
    expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
    expect(t.dialog.showMessageBox).not.toHaveBeenCalled();
  });

  describe("bound to the dry run the person approved (A3)", () => {
    const APPROVED = { model_hash: HASH, files: NAMES, options_digest: DIGEST };
    const conflictError = () => Object.assign(new Error("export.file: api_error: the model changed after this export was approved; nothing written"), { code: "api_error", api: { code: "conflict", message: "the model changed after this export was approved; nothing written" } });

    it("passes the approval on to the sidecar, a copy the page cannot change", async () => {
      const files = [...NAMES];
      const request = exportRequest({ ...PART, approved: { model_hash: HASH, files, options_digest: DIGEST } });
      files.push("fins-4.stl");
      expect(request.approved).toEqual(APPROVED);
      expect(exportFileParams(request, "/out/")).toEqual({ projectId: "p", format: "stl", path: "/out/", allow_outside: true, components: ["fins"], instances: "all", approved: APPROVED });
      const exportFile = writer();
      const t = setup({ exportFile });
      vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: false, filePaths: ["/out"] });
      await expect(t.call(c.exportFile, { ...PART, approved: APPROVED })).resolves.toMatchObject({ canceled: false });
      expect(exportFile.mock.calls[0]![0].approved).toEqual(APPROVED);
    });

    it.each([
      ["an approval that is not an object", { approved: "yes" }],
      ["an approval with another field", { approved: { ...APPROVED, path: "/etc" } }],
      ["an approval with no hash", { approved: { files: NAMES, options_digest: DIGEST } }],
      ["an approval with no options digest", { approved: { model_hash: HASH, files: NAMES } }],
      ["a hash that is not the model's form", { approved: { ...APPROVED, model_hash: "ABC" } }],
      ["files that are not bare names", { approved: { ...APPROVED, files: ["../fins-1.stl", "fins-2.stl", "fins-3.stl"] } }],
      ["no files", { approved: { ...APPROVED, files: [] } }],
      ["files of another format", { approved: { ...APPROVED, files: ["fins-1.step"] }, fileNames: ["fins-1.step"] }],
      ["approved files other than the ones main asks about replacing", { approved: { ...APPROVED, files: ["fins-1.stl", "fins-2.stl"] } }],
      ["the approved files in another order", { approved: { ...APPROVED, files: ["fins-2.stl", "fins-1.stl", "fins-3.stl"] } }],
      ["a part export with no approval", { approved: undefined }],
    ])("refuses %s before any dialog", async (_what, bad) => {
      const exportFile = writer();
      const t = setup({ exportFile });
      await expect(t.call(c.exportFile, { ...PART, ...bad })).rejects.toThrow(TypeError);
      expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
      expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
      expect(exportFile).not.toHaveBeenCalled();
    });

    it("keeps an approval's options digest on the way to the sidecar, and refuses a malformed one", () => {
      const digest = "c".repeat(64);
      const request = exportRequest({ ...PART, approved: { ...APPROVED, options_digest: digest } });
      expect(exportFileParams(request, "/out/").approved).toEqual({ ...APPROVED, options_digest: digest });
      expect(() => exportRequest({ ...PART, approved: { ...APPROVED, options_digest: "nope" } })).toThrow(TypeError);
    });

    it("asks about replacing the approved files, whatever file names the page sends or leaves out", async () => {
      // The page names three unrelated files and leaves the approval out: refused before any dialog.
      const exportFile = writer();
      const t = setup({ exportFile, existing: ["/out/fins-1.stl"] });
      vi.mocked(t.dialog.showOpenDialog).mockResolvedValue({ canceled: false, filePaths: ["/out"] });
      const unrelated = ["a.stl", "b.stl", "c.stl"];
      await expect(t.call(c.exportFile, { projectId: "p", format: "stl", components: ["fins"], instances: "all", fileNames: unrelated })).rejects.toThrow(/approval/);
      await expect(t.call(c.exportFile, { projectId: "p", format: "stl", components: ["fins"], instances: "all", fileNames: unrelated, approved: APPROVED })).rejects.toThrow(/approved files/);
      expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
      // No names sent: they are the approval's, and the prompt asks about the one already there.
      await expect(t.call(c.exportFile, { projectId: "p", format: "stl", components: ["fins"], instances: "all", approved: APPROVED })).resolves.toEqual({ canceled: true });
      expect(vi.mocked(t.dialog.showMessageBox).mock.calls[0]![1].message).toBe("Replace fins-1.stl?");
      expect(exportFile).not.toHaveBeenCalled();
    });

    it.each([
      ["a part format with no part option", { projectId: "p", format: "step" }],
      ["a 3MF", { projectId: "p", format: "3mf", fileNames: ["rocket.3mf"] }],
      ["a whole-rocket format with a part option", { projectId: "p", format: "stl", merge: true }],
      ["an outline", { projectId: "p", format: "dxf", components: ["ring"], fileNames: ["ring.dxf"] }],
    ])("refuses %s without an approval, before any dialog", async (_what, request) => {
      const exportFile = writer();
      const t = setup({ exportFile });
      await expect(t.call(c.exportFile, request)).rejects.toThrow(/approval/);
      expect(t.dialog.showSaveDialog).not.toHaveBeenCalled();
      expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
      expect(exportFile).not.toHaveBeenCalled();
    });

    it("refuses file names on a whole-rocket export, which is one file the save dialog asks about", async () => {
      const exportFile = writer();
      const t = setup({ exportFile });
      await expect(t.call(c.exportFile, { projectId: "p", format: "stl", fileNames: ["a.stl", "b.stl"] })).rejects.toThrow(/part export/);
      expect(t.dialog.showOpenDialog).not.toHaveBeenCalled();
      expect(exportFile).not.toHaveBeenCalled();
    });

    it("answers a refused write as nothing written, with the sidecar's words, and never writes again by itself", async () => {
      const exportFile = vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.reject(conflictError()));
      const t = setup({ exportFile });
      vi.mocked(t.dialog.showOpenDialog).mockResolvedValue({ canceled: false, filePaths: ["/out"] });
      await expect(t.call(c.exportFile, { ...PART, approved: APPROVED })).resolves.toEqual({ canceled: true, conflict: "the model changed after this export was approved; nothing written" });
      expect(exportFile).toHaveBeenCalledOnce();
      // Nothing written, so nothing to show in a folder.
      await expect(t.call(c.showInFolder, "/out/fins-1.stl")).rejects.toThrow(/not a file this app exported/);
    });

    it("still rejects any other failure", async () => {
      const t = setup({ exportFile: vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.reject(Object.assign(new Error("export.file: api_error: no"), { code: "api_error", api: { code: "invalid_input", message: "no" } }))) });
      vi.mocked(t.dialog.showOpenDialog).mockResolvedValue({ canceled: false, filePaths: ["/out"] });
      await expect(t.call(c.exportFile, { ...PART, approved: APPROVED })).rejects.toThrow(/no/);
    });
  });

  it("names what it wrote from the folder it chose, whatever path the sidecar reports", async () => {
    const t = setup({ exportFile: writer({ ...PARTS, files: [file("../../etc/fins-1.stl"), file("/elsewhere/fins-2.stl")] }) });
    vi.mocked(t.dialog.showOpenDialog).mockResolvedValueOnce({ canceled: false, filePaths: ["/out"] });
    await expect(t.call(c.exportFile, PART)).resolves.toMatchObject({ written: ["/out/fins-1.stl", "/out/fins-2.stl"] });
  });
});

describe("show in folder", () => {
  const ONE = { projectId: "p", format: "stl", components: ["fins"], approved: { model_hash: "a".repeat(64), files: ["fins.stl"], options_digest: "b".repeat(64) } } as const;
  const OUT = { path: "/saved/fins.stl", bytes: 1, sha256: "x" };
  const exportFile = () => vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.resolve(OUT));

  it("reveals a file this launch exported", async () => {
    const t = setup({ exportFile: exportFile() });
    vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: false, filePath: "/saved/fins.stl" });
    await t.call(c.exportFile, ONE);
    await t.call(c.showInFolder, "/saved/fins.stl");
    expect(t.showItemInFolder.mock.calls).toEqual([["/saved/fins.stl"]]);
  });

  it("refuses any other path, before and after an export", async () => {
    const t = setup({ exportFile: exportFile() });
    for (const path of ["/saved/fins.stl", "/etc/passwd", "", 7, null]) await expect(t.call(c.showInFolder, path)).rejects.toThrow("not a file this app exported");
    vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: false, filePath: "/saved/fins.stl" });
    await t.call(c.exportFile, ONE);
    for (const path of ["/saved", "/saved/fins.stl/..", "/saved/../saved/fins.stl", "/saved/other.stl"]) await expect(t.call(c.showInFolder, path)).rejects.toThrow("not a file this app exported");
    expect(t.showItemInFolder).not.toHaveBeenCalled();
  });

  it("remembers nothing from a failed export", async () => {
    const failing = vi.fn<NonNullable<DesktopServices<FakeWindow>["exportFile"]>>(() => Promise.reject(new Error("invalid_input")));
    const t = setup({ exportFile: failing });
    await expect(t.call(c.exportFile, ONE)).rejects.toThrow("invalid_input");
    await expect(t.call(c.showInFolder, "/saved")).rejects.toThrow("not a file this app exported");
  });

  it("remembers only the latest exports", async () => {
    const t = setup({ exportFile: exportFile() });
    for (let i = 0; i <= WRITTEN_PATHS_MAX; i++) {
      vi.mocked(t.dialog.showSaveDialog).mockResolvedValueOnce({ canceled: false, filePath: `/saved/${i}.stl` });
      await t.call(c.exportFile, ONE);
    }
    await expect(t.call(c.showInFolder, "/saved/0.stl")).rejects.toThrow("not a file this app exported");
    await t.call(c.showInFolder, "/saved/1.stl");
    await t.call(c.showInFolder, `/saved/${WRITTEN_PATHS_MAX}.stl`);
    expect(t.showItemInFolder).toHaveBeenCalledTimes(2);
  });

  it("opens nothing on a hidden run", async () => {
    const t = setup({ exportFile: exportFile(), headless: true, hiddenSaveDir: "/hid" });
    await t.call(c.exportFile, { ...ONE, fileNames: ["fins.stl"] });
    await t.call(c.showInFolder, "/hid/fins.stl");
    expect(t.showItemInFolder).not.toHaveBeenCalled();
  });
});

describe("recents and boot", () => {
  it("answers boot with the current state when the page asks", async () => {
    const t = setup();
    await expect(t.call(c.boot)).resolves.toEqual({ activeProjectId: null, notice: null });
    t.boot.value = { activeProjectId: "p1", notice: "Could not reopen" };
    await expect(t.call(c.boot)).resolves.toEqual({ activeProjectId: "p1", notice: "Could not reopen" });
  });

  it("lists and removes recents", async () => {
    const t = setup();
    await expect(t.call(c.recents)).resolves.toEqual([{ dir: "/a", name: "A", lastOpened: "t", status: "ok" }]);
    await t.call(c.removeRecent, "/a");
    expect(t.recents.remove).toHaveBeenCalledWith("/a");
    await expect(t.call(c.removeRecent, 7)).rejects.toThrow(TypeError);
  });

  it("records the active project and Welcome, refusing anything else", async () => {
    const t = setup();
    await t.call(c.setActiveProject, { projectId: "p1", dir: "/work/a", name: "A", extra: true });
    await t.call(c.setActiveProject, null);
    expect(vi.mocked(t.recents.see).mock.calls).toEqual([[{ dir: "/work/a", name: "A" }], [null]]);
    for (const bad of [undefined, "x", { dir: "relative", name: "A" }, { dir: "/a" }]) await expect(t.call(c.setActiveProject, bad)).rejects.toThrow(TypeError);
    expect(t.recents.see).toHaveBeenCalledTimes(2);
  });
});

describe("consent dialog", () => {
  const NEW: HostRequest = { requestId: "r1", tool: "project_new", path: "/docs/RocketWright/solstice", name: "solstice", template: "empty", request: "Add a nose cone" };
  const OPEN: HostRequest = { requestId: "r2", tool: "project_open", path: "/work/rocket" };

  interface Box {
    options: ConsentBoxOptions;
    answer(response: number): void;
  }

  /** Like Electron: an aborted box closes as if its Cancel was pressed, unless told to ignore the signal. */
  function consent(opts: { headless?: boolean; window?: FakeWindow | null; ignoreAbort?: boolean; displayUnits?: () => DisplayUnits | null } = {}) {
    const win: FakeWindow = { webContents: {}, isDestroyed: () => false };
    const boxes: Box[] = [];
    const order: string[] = [];
    const showMessageBox = vi.fn<ConsentDialogLike<FakeWindow>["showMessageBox"]>(
      (_win, options) =>
        new Promise((resolve) => {
          order.push("box");
          boxes.push({ options, answer: (response) => resolve({ response }) });
          if (opts.ignoreAbort !== true) options.signal.addEventListener("abort", () => resolve({ response: options.cancelId }), { once: true });
        }),
    );
    const dialogs = createConsentDialogs<FakeWindow>({
      dialog: { showMessageBox },
      window: () => (opts.window === undefined ? win : opts.window),
      focus: () => void order.push("focus"),
      ...(opts.headless !== undefined ? { headless: opts.headless } : {}),
      ...(opts.displayUnits !== undefined ? { displayUnits: opts.displayUnits } : {}),
    });
    const socket = new AbortController();
    const ask = (request: HostRequest, signal: AbortSignal = socket.signal) => dialogs.ask(request, signal);
    return { win, boxes, order, showMessageBox, dialogs, socket, ask };
  }

  /** Lets the promise chain reach the dialog (or the answer) under fake timers. */
  const settle = () => vi.advanceTimersByTimeAsync(0);

  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  describe("what it shows", () => {
    it("names the action, name, folder, template and request, parented to the window", async () => {
      const t = consent();
      void t.ask(NEW);
      await settle();
      expect(t.showMessageBox).toHaveBeenCalledOnce();
      expect(t.showMessageBox.mock.calls[0]?.[0]).toBe(t.win);
      const o = t.boxes[0]!.options;
      expect(o.message).toBe("The agent wants to create a new project");
      expect(o.detail).toBe("Name: solstice\nFolder: /docs/RocketWright/solstice\nTemplate: empty\n\nA new thread will then start on this request:\n\nAdd a nose cone");
      expect(o.buttons[CONSENT_ACCEPT_BUTTON]).toBe("Create project");
    });

    it("words an open as an open, and leaves out what was not sent", async () => {
      const t = consent();
      void t.ask(OPEN);
      await settle();
      const o = t.boxes[0]!.options;
      expect(o.message).toBe("The agent wants to open a project");
      expect(o.detail).toBe("Folder: /work/rocket");
      expect(o.buttons[CONSENT_ACCEPT_BUTTON]).toBe("Open project");
    });

    it("shows the whole request, newlines and backticks included", async () => {
      const t = consent();
      const request = `${"x".repeat(1990)}\n\`\`\`\nend`;
      void t.ask({ ...NEW, request });
      await settle();
      expect(t.boxes[0]!.options.detail.endsWith(request)).toBe(true);
    });

    it("makes Cancel both the default and the escape answer", async () => {
      const t = consent();
      void t.ask(NEW);
      await settle();
      const o = t.boxes[0]!.options;
      expect(o.buttons[CONSENT_CANCEL_BUTTON]).toBe("Cancel");
      expect([o.defaultId, o.cancelId]).toEqual([CONSENT_CANCEL_BUTTON, CONSENT_CANCEL_BUTTON]);
    });

    it("raises the window before the box", async () => {
      const t = consent();
      void t.ask(NEW);
      await settle();
      expect(t.order).toEqual(["focus", "box"]);
    });

    it.each(["/work/a\u202eb", "/work/a\nb", "/work/a\u2066b", "/work/a\u200bb", "/work/a\u{e0041}b"])("refuses a path that would not read as what it is: %j", async (path) => {
      const t = consent();
      await expect(t.ask({ ...OPEN, path })).resolves.toEqual({ accepted: false, declined: "refused" });
      expect(t.showMessageBox).not.toHaveBeenCalled();
    });

    it("refuses a name that would not read as what it is", async () => {
      const t = consent();
      await expect(t.ask({ ...NEW, name: "a\u202eb" })).resolves.toEqual({ accepted: false, declined: "refused" });
      expect(t.showMessageBox).not.toHaveBeenCalled();
    });
  });

  describe("the answer", () => {
    it("accepts on the accept button", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(answer).resolves.toEqual({ accepted: true });
    });

    it.each([
      ["Cancel", { response: CONSENT_CANCEL_BUTTON }],
      ["a button that does not exist", { response: 7 }],
      ["no response at all (electron#55367)", {}],
    ])("refuses on %s", async (_name, result) => {
      const t = consent();
      t.showMessageBox.mockResolvedValueOnce(result);
      await expect(t.ask(NEW)).resolves.toEqual({ accepted: false, declined: "cancelled" });
    });

    it("lets a failing dialog reject, for the channel to answer as a refusal, and still shows the next", async () => {
      const t = consent();
      t.showMessageBox.mockRejectedValueOnce(new Error("no dialog"));
      await expect(t.ask(NEW)).rejects.toThrow("no dialog");
      const next = t.ask(OPEN);
      await settle();
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(next).resolves.toEqual({ accepted: true });
    });

    it("leaves no timer behind once answered", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      expect(vi.getTimerCount()).toBe(1);
      t.boxes[0]!.answer(CONSENT_CANCEL_BUTTON);
      await answer;
      expect(vi.getTimerCount()).toBe(0);
    });
  });

  describe("default units on the reply (R3.4)", () => {
    it("adds the preference to an accepted project_new", async () => {
      const t = consent({ displayUnits: () => ({ length: "in" }) });
      const answer = t.ask(NEW);
      await settle();
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(answer).resolves.toEqual({ accepted: true, displayUnits: { length: "in" } });
    });

    it("leaves it off when there is no preference", async () => {
      const t = consent({ displayUnits: () => null });
      const answer = t.ask(NEW);
      await settle();
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(answer).resolves.toEqual({ accepted: true });
    });

    it("never adds it to a cancel or to project_open", async () => {
      const t = consent({ displayUnits: () => ({ length: "in" }) });
      const refused = t.ask(NEW);
      await settle();
      t.boxes[0]!.answer(CONSENT_CANCEL_BUTTON);
      await expect(refused).resolves.toEqual({ accepted: false, declined: "cancelled" });
      const opened = t.ask(OPEN);
      await settle();
      t.boxes[1]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(opened).resolves.toEqual({ accepted: true });
    });
  });

  describe("what it refuses to show", () => {
    it.each([
      ["a zero-width character", "add\u200b a nose"],
      ["a Unicode tag character", "add\u{e0041} a nose"],
      ["a text-direction mark", "add\u202e a nose"],
      ["too many lines", "x\n".repeat(50)],
    ])("refuses a request holding %s", async (_label, request) => {
      const t = consent();
      await expect(t.ask({ ...NEW, request })).resolves.toEqual({ accepted: false, declined: "refused" });
      expect(t.showMessageBox).not.toHaveBeenCalled();
    });

    it("keeps a request's newlines and backticks", async () => {
      const t = consent();
      void t.ask({ ...NEW, request: "first\n```\nsecond\n```" });
      await settle();
      expect(t.boxes[0]!.options.detail).toContain("first\n```\nsecond\n```");
    });
  });

  describe("why it did not go ahead", () => {
    it("says the deadline passed, and the socket going away reads as a timeout too", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS);
      await expect(answer).resolves.toEqual({ accepted: false, declined: "timeout" });
      const u = consent();
      const leaving = new AbortController();
      const second = u.ask(NEW, leaving.signal);
      await settle();
      leaving.abort();
      await expect(second).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("says the app is closing when the box is closed by shutdown", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      t.dialogs.close();
      await expect(answer).resolves.toEqual({ accepted: false, declined: "unavailable" });
      await expect(t.ask(OPEN)).resolves.toEqual({ accepted: false, declined: "unavailable" });
    });
  });

  describe("a link's folder", () => {
    it("names the real folder, cancels by default, and answers yes or no", async () => {
      const t = consent();
      const yes = t.dialogs.askOpenLink("/real/rv");
      await settle();
      expect(t.boxes[0]!.options).toMatchObject({ message: "A link wants to open a project", buttons: ["Cancel", "Open project"], defaultId: CONSENT_CANCEL_BUTTON, cancelId: CONSENT_CANCEL_BUTTON });
      expect(t.boxes[0]!.options.detail).toContain("/real/rv");
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(yes).resolves.toEqual({ accepted: true });
      const no = t.dialogs.askOpenLink("/real/rv");
      await settle();
      t.boxes[1]!.answer(CONSENT_CANCEL_BUTTON);
      await expect(no).resolves.toEqual({ accepted: false, declined: "cancelled" });
    });

    it("refuses a folder name it could not show truthfully, and answers on a hidden run", async () => {
      const t = consent();
      await expect(t.dialogs.askOpenLink("/real/a\u200bb")).resolves.toEqual({ accepted: false, declined: "refused" });
      expect(t.showMessageBox).not.toHaveBeenCalled();
      await expect(consent({ headless: true }).dialogs.askOpenLink("/real/rv")).resolves.toEqual({ accepted: false, declined: "unavailable" });
    });
  });

  describe("no one to ask", () => {
    it("refuses on a hidden run without a dialog", async () => {
      const t = consent({ headless: true });
      await expect(t.ask(NEW)).resolves.toEqual({ accepted: false, declined: "unavailable" });
      expect(t.showMessageBox).not.toHaveBeenCalled();
    });

    it("refuses before the window exists and after it is destroyed", async () => {
      for (const window of [null, { webContents: {}, isDestroyed: () => true }]) {
        const t = consent({ window });
        await expect(t.ask(NEW)).resolves.toEqual({ accepted: false, declined: "unavailable" });
        expect(t.showMessageBox).not.toHaveBeenCalled();
        expect(t.order).toEqual([]);
      }
    });
  });

  describe("one at a time", () => {
    it("holds the second box until the first closes, in arrival order", async () => {
      const t = consent();
      const first = t.ask(NEW);
      const second = t.ask(OPEN);
      await settle();
      expect(t.boxes).toHaveLength(1);
      expect(t.boxes[0]!.options.detail).toContain("solstice");
      t.boxes[0]!.answer(CONSENT_CANCEL_BUTTON);
      await expect(first).resolves.toEqual({ accepted: false, declined: "cancelled" });
      await settle();
      expect(t.boxes).toHaveLength(2);
      expect(t.boxes[1]!.options.detail).toBe("Folder: /work/rocket");
      t.boxes[1]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(second).resolves.toEqual({ accepted: true });
    });

    it("keeps the order when a waiting request drops out", async () => {
      const t = consent();
      const leaving = new AbortController();
      void t.ask(NEW);
      const dropped = t.ask({ ...OPEN, path: "/dropped" }, leaving.signal);
      const third = t.ask(OPEN);
      await settle();
      leaving.abort();
      await expect(dropped).resolves.toEqual({ accepted: false, declined: "timeout" });
      await settle();
      expect(t.boxes).toHaveLength(1);
      t.boxes[0]!.answer(CONSENT_CANCEL_BUTTON);
      await settle();
      expect(t.boxes.map((b) => b.options.detail)).toEqual([expect.stringContaining("solstice"), "Folder: /work/rocket"]);
      t.boxes[1]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(third).resolves.toEqual({ accepted: true });
    });
  });

  describe("the deadline (D10)", () => {
    it("closes a link's sheet at the deadline as well", async () => {
      const t = consent();
      const answer = t.dialogs.askOpenLink("/real/rv");
      await settle();
      const { signal } = t.boxes[0]!.options;
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS - 1);
      expect(signal.aborted).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(signal.aborted).toBe(true);
      await expect(answer).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("is under the server's guard and Lecturn's limit", () => {
      expect(CONSENT_DEADLINE_MS).toBeLessThan(115_000);
    });

    it("stays open until the deadline, then closes the box as a Cancel", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      const { signal } = t.boxes[0]!.options;
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS - 1);
      expect(signal.aborted).toBe(false);
      await vi.advanceTimersByTimeAsync(1);
      expect(signal.aborted).toBe(true);
      await expect(answer).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("answers on time even if the box ignores its signal, and holds the next box", async () => {
      const t = consent({ ignoreAbort: true });
      const stuck = t.ask(NEW);
      const next = t.ask(OPEN);
      await settle();
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS);
      await expect(stuck).resolves.toEqual({ accepted: false, declined: "timeout" });
      await expect(next).resolves.toEqual({ accepted: false, declined: "timeout" });
      expect(t.boxes).toHaveLength(1);
    });

    it("refuses an accept that comes after the deadline", async () => {
      const t = consent({ ignoreAbort: true });
      const answer = t.ask(NEW);
      await settle();
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS);
      t.boxes[0]!.answer(CONSENT_ACCEPT_BUTTON);
      await expect(answer).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("counts from arrival, not from when the box opens", async () => {
      const t = consent();
      const first = t.ask(NEW);
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS / 2);
      const second = t.ask(OPEN);
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS / 2);
      await expect(first).resolves.toEqual({ accepted: false, declined: "timeout" });
      await settle();
      expect(t.boxes).toHaveLength(2);
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS / 2);
      await expect(second).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("skips a queued request whose deadline passed while it waited", async () => {
      const t = consent({ ignoreAbort: true });
      const first = t.ask(NEW);
      const second = t.ask(OPEN);
      await settle();
      await vi.advanceTimersByTimeAsync(CONSENT_DEADLINE_MS);
      await Promise.all([first, second]);
      t.boxes[0]!.answer(CONSENT_CANCEL_BUTTON);
      await settle();
      expect(t.showMessageBox).toHaveBeenCalledOnce();
    });
  });

  describe("abort", () => {
    it("closes the box when the socket's signal fires", async () => {
      const t = consent();
      const answer = t.ask(NEW);
      await settle();
      t.socket.abort();
      expect(t.boxes[0]!.options.signal.aborted).toBe(true);
      await expect(answer).resolves.toEqual({ accepted: false, declined: "timeout" });
    });

    it("never opens a box for a signal already aborted", async () => {
      const t = consent();
      t.socket.abort();
      await expect(t.ask(NEW)).resolves.toEqual({ accepted: false, declined: "timeout" });
      await settle();
      expect(t.showMessageBox).not.toHaveBeenCalled();
    });

    it("on shutdown closes the box and every waiting one, and refuses later requests", async () => {
      const t = consent();
      const open = t.ask(NEW);
      const waiting = t.ask(OPEN);
      await settle();
      t.dialogs.close();
      expect(t.boxes[0]!.options.signal.aborted).toBe(true);
      await expect(open).resolves.toEqual({ accepted: false, declined: "unavailable" });
      await expect(waiting).resolves.toEqual({ accepted: false, declined: "unavailable" });
      await expect(t.ask(OPEN)).resolves.toEqual({ accepted: false, declined: "unavailable" });
      await settle();
      expect(t.showMessageBox).toHaveBeenCalledOnce();
      expect(vi.getTimerCount()).toBe(0);
    });
  });
});
