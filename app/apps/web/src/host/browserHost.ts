/**
 * `HostApi` for a plain browser tab (R0.12): the person types paths, there is
 * no Recents, no reopen-last and no native menu, and no server-side store
 * stands in for them.
 *
 * The prompt is injected because a `Modal` belongs in React. `createPathPrompts`
 * is the seam between the two: whoever renders the prompt subscribes with
 * `useSyncExternalStore` and answers through `submit` and `cancel`.
 */
import type { DesktopPrefs, PickFileOptions, PickFolderOptions, SaveCsvRequest, SaveCsvResult } from "@rw/contracts";
import { exportConflictOf } from "@rw/contracts";
import type { HostApi, PathPrompt, PathPromptKind, PathPromptRequest } from "./HostApi.ts";

function request(kind: PathPromptKind, fallbackTitle: string, options: PickFolderOptions & PickFileOptions = {}): PathPromptRequest {
  const { title, defaultPath, filters } = options;
  return { kind, title: title ?? fallbackTitle, ...(defaultPath !== undefined ? { defaultPath } : {}), ...(filters !== undefined ? { filters } : {}) };
}

/** A browser may not write outside the project (D18). */
const IN_PROJECT_HINT = "A path inside the project. The desktop app can save anywhere.";

/**
 * Why a browser will not take this export, or null when it will (component
 * export R7.4): one typed path names one file, so several parts need the
 * desktop's folder picker, and STEP is a desktop export.
 */
export function browserExportRefusal(format: string, fileNames: readonly string[] | undefined): string | null {
  if (format === "step") return "STEP export needs the desktop app. In a browser, export STL, 3MF, DXF or SVG.";
  if (fileNames !== undefined && fileNames.length > 1) return `This export writes ${String(fileNames.length)} files, and a browser exports one file at a time. Choose one part, merge them, or use the desktop app.`;
  return null;
}

/** A browser's save: an ordinary download, and it cannot tell where the file went. */
export function downloadCsv({ defaultName, text }: SaveCsvRequest): Promise<SaveCsvResult> {
  const url = URL.createObjectURL(new Blob([text], { type: "text/csv;charset=utf-8" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = defaultName;
  a.style.display = "none";
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
  return Promise.resolve({ canceled: false, path: null });
}

export function createBrowserHost(prompt: PathPrompt): HostApi {
  let prefs: DesktopPrefs = { window: null, view: {}, lastTab: null, defaultDisplayUnits: null, partsWorkspace: false };
  return {
    kind: "browser",
    boot: () => Promise.resolve({ activeProjectId: null, notice: null }),
    relaunch: () => {
      window.location.reload();
      return Promise.resolve();
    },
    pickFolder: (options) => prompt(request("folder", "Choose a folder", options)),
    pickFile: (options) => prompt(request("file", "Choose a file", options)),
    exportFile: async ({ defaultName, format, fileNames }, writeInProject) => {
      const refused = browserExportRefusal(format, fileNames);
      if (refused !== null) throw new Error(refused);
      const path = await prompt({ ...request("save", "Export", { defaultPath: `exports/${defaultName ?? "export"}` }), hint: IN_PROJECT_HINT });
      if (path === null) return { canceled: true };
      try {
        return { canceled: false, out: await writeInProject(path) };
      } catch (e) {
        // The design changed after the dry run the write is bound to (A3): nothing was written, and the page asks again.
        const conflict = exportConflictOf(e);
        if (conflict !== null) return { canceled: true, conflict };
        throw e;
      }
    },
    saveCsv: downloadCsv,
    recents: () => Promise.resolve([]),
    removeRecent: () => Promise.resolve(),
    setActiveProject: () => Promise.resolve(),
    setDirty: () => Promise.resolve(),
    onFlush: () => () => undefined,
    onDirtyCheck: () => () => undefined,
    onCommand: () => () => undefined,
    pathForFile: () => null,
    prefs: () => Promise.resolve(prefs),
    setPrefs: (patch) => {
      prefs = { ...prefs, ...patch };
      return Promise.resolve();
    },
    openProviders: (inPane) => {
      inPane();
      return Promise.resolve();
    },
  };
}

export interface PathPrompts {
  prompt: PathPrompt;
  /** The question showing now. A stable object until it is answered. */
  current(): PathPromptRequest | null;
  subscribe(listener: () => void): () => void;
  /** Answers with the typed path; a blank one is a cancel. */
  submit(path: string): void;
  cancel(): void;
}

/** One question at a time: a newer one cancels the one showing, so no caller is left waiting on a prompt nobody can see. */
export function createPathPrompts(): PathPrompts {
  let showing: { request: PathPromptRequest; resolve: (path: string | null) => void } | null = null;
  const listeners = new Set<() => void>();
  const settle = (path: string | null): void => {
    const was = showing;
    showing = null;
    was?.resolve(path);
  };
  const changed = (): void => {
    for (const listener of [...listeners]) listener();
  };
  const finish = (path: string | null): void => {
    if (showing === null) return;
    settle(path);
    changed();
  };
  return {
    prompt: (req) =>
      new Promise((resolve) => {
        settle(null);
        showing = { request: req, resolve };
        changed();
      }),
    current: () => showing?.request ?? null,
    subscribe: (listener) => {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },
    submit: (path) => finish(path.trim() === "" ? null : path.trim()),
    cancel: () => finish(null),
  };
}
