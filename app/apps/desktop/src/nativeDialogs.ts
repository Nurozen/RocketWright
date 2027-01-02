/**
 * Main's side of `window.rwDesktop` (`@rw/contracts` `desktop.ts`), free of
 * Electron imports: native pickers, Recents and the page-pulled boot state.
 *
 * `ipcMain.handle` channels are process-global, so each handler first checks
 * the sender is the app window: the agent pane's guest and anything else are
 * refused (`createPaneController` in `lecturn.ts` checks the same way).
 * Arguments come from the page, so they are checked, not trusted.
 *
 * `dialog.showX` is looked up on every call, so a test can stub it after this
 * registers (Playwright's `app.evaluate`).
 *
 * Exports (D18, R7.2, R7.4): the page names what, never where. Main checks
 * every option against `EXPORT_PART_OPTIONS`, asks for a file, or for a folder
 * when the page's dry run named several files (and asks before replacing any
 * already there), and reveals in the file manager only paths it wrote.
 *
 * `createConsentDialogs` is the native dialog behind the agent's project tools
 * (R1.3, D10, D11). The host channel brings it the request; no page is involved.
 */
import { APPROVAL_HASH, copyApproval, DESKTOP_INVOKE_CHANNELS, DIALOG_UNSAFE_NAME, DIALOG_UNSAFE_TEXT, EXPORT_APPROVAL_FIELDS, EXPORT_FILE_NAMES_MAX, EXPORT_FILE_TYPES, EXPORT_PART_OPTIONS, exportConflictOf, PROJECT_EXPORT_FORMATS, PROJECT_TOOL_REQUEST_MAX, PROJECT_TOOL_REQUEST_MAX_LINES, type DesktopBoot, type DesktopDirtyAnswer, type DesktopFlushResult, type DisplayUnits, type ExportFileRequest, type ExportFileResult, type ExportPartOptions, type FileFilter, type HostDecline, type HostRequest, type RpcParams, type SaveCsvRequest, type schema } from "@rw/contracts";
import { basename, isAbsolute, join, sep } from "node:path";
import type { HostAnswer } from "./mainRpc.ts";
import { prefsPatch, type Preferences } from "./preferences.ts";
import type { Recents } from "./recents.ts";

interface OpenOptions {
  title?: string;
  defaultPath?: string;
  filters?: FileFilter[];
  properties: ("openFile" | "openDirectory" | "createDirectory")[];
}

interface SaveOptions {
  title?: string;
  defaultPath?: string;
  filters?: FileFilter[];
  /** Linux asks before replacing a file only with `showOverwriteConfirmation`; macOS and Windows always ask. */
  properties?: ("showOverwriteConfirmation" | "createDirectory")[];
}

export interface ReplaceBoxOptions {
  type: "warning";
  title: string;
  message: string;
  detail: string;
  buttons: string[];
  defaultId: number;
  cancelId: number;
  noLink: boolean;
}

export interface DialogLike<W> {
  showOpenDialog(window: W, options: OpenOptions): Promise<{ canceled: boolean; filePaths: string[] }>;
  showSaveDialog(window: W, options: SaveOptions): Promise<{ canceled: boolean; filePath?: string | undefined }>;
  showMessageBox(window: W, options: ReplaceBoxOptions): Promise<{ response?: number }>;
}

export interface WindowLike {
  readonly webContents: unknown;
  isDestroyed(): boolean;
}

export interface HandlerIpc {
  handle(channel: string, listener: (event: { sender: unknown }, ...args: unknown[]) => unknown): void;
  removeHandler(channel: string): void;
}

export interface DesktopServices<W extends WindowLike> {
  ipc: HandlerIpc;
  dialog: DialogLike<W>;
  /** The window allowed to call these, once it exists. */
  window: () => W | null;
  /** Read per dialog, so `app.getPath` and test overrides stay current. */
  documents: () => string;
  recents: Recents;
  boot: () => DesktopBoot;
  /**
   * Writes the export over main's role-bound socket (D11, D18), to the path the
   * person chose in the save dialog, or into the folder they chose (`path`
   * then ends in a separator). Absent without an app server.
   */
  exportFile?: (request: ExportFileRequest, path: string) => Promise<schema.ExportOut>;
  /** Whether anything (a link included) is at `path`, for the replace prompt of a folder export. */
  exists: (path: string) => Promise<boolean>;
  /** `shell.showItemInFolder`; called only with a path an export of this launch wrote. */
  showItemInFolder: (path: string) => void;
  /** Writes a Results CSV to the path the person chose. Outside the project, so never through the sidecar. */
  writeText: (path: string, text: string) => Promise<void>;
  /** A hidden run: no dialog can be answered, so every picker reads as cancelled. */
  headless?: boolean;
  /** `--hidden-save-dir`: a hidden run writes a Results CSV or an export here under its default name (a folder export into it), so an e2e can read the real files. */
  hiddenSaveDir?: string;
  /** Starts a new instance of the app and ends this one (R3.3, D19). */
  relaunch: () => void;
  prefs: Pick<Preferences, "get" | "update">;
  /** Opens Lecturn's providers panel in the agent pane; throws without a mounted pane. */
  openProviders: () => void;
  /** The page says whether it holds typed work the model does not have (R3.7). */
  setDirty?: (dirty: boolean) => void;
  /** The page's answer to main's request to save (Save and quit). */
  flushDone?: (result: DesktopFlushResult) => void;
  /** The page's answer to main's dirty check (before a quit or a close). */
  dirtyAnswer?: (result: DesktopDirtyAnswer) => void;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const text = (v: unknown): string | undefined => (typeof v === "string" && v !== "" ? v : undefined);

function fileFilters(v: unknown): FileFilter[] | undefined {
  if (!Array.isArray(v)) return undefined;
  const filters = v.flatMap((f: unknown): FileFilter[] => {
    if (!isRecord(f) || typeof f.name !== "string" || !Array.isArray(f.extensions)) return [];
    return [{ name: f.name, extensions: f.extensions.filter((e): e is string => typeof e === "string") }];
  });
  return filters.length === 0 ? undefined : filters;
}

/** The page's options, keeping only known fields; a relative default (a bare file name) lands in Documents. */
function dialogOptions(options: unknown, documents: () => string): { title?: string; defaultPath: string; filters?: FileFilter[] } {
  const o = isRecord(options) ? options : {};
  const title = text(o.title);
  const given = text(o.defaultPath);
  const filters = fileFilters(o.filters);
  return {
    ...(title !== undefined ? { title } : {}),
    defaultPath: given === undefined ? documents() : isAbsolute(given) ? given : join(documents(), given),
    ...(filters !== undefined ? { filters } : {}),
  };
}

const OPTION_TEXT_MAX = 128;

/** A short non-empty string with no control, bidi or invisible character, which a dialog could show as something else. */
const plain = (v: unknown, max = OPTION_TEXT_MAX): v is string => typeof v === "string" && v !== "" && v.length <= max && !DIALOG_UNSAFE_NAME.test(v);

/** A length option: a unit string such as `"0.2 mm"`, or a bare 0. The sidecar checks the value. */
const isLength = (v: unknown): v is string | 0 => v === 0 || plain(v, 32);

const PART_OPTION_CHECKS: { [K in keyof ExportPartOptions]-?: (v: unknown) => boolean } = {
  part: (v) => plain(v),
  components: (v) => Array.isArray(v) && v.length <= EXPORT_FILE_NAMES_MAX && v.every((id) => plain(id)),
  include_children: (v) => typeof v === "boolean",
  merge: (v) => typeof v === "boolean",
  instances: (v) => v === "one" || v === "all",
  placement: (v) => v === "print" || v === "design",
  tolerance: isLength,
  tab_slots: (v) => typeof v === "boolean",
  slot_clearance: isLength,
  min_wall: isLength,
  bed: (v) => Array.isArray(v) && v.length === 3 && v.every(isLength),
};

/** A name main will write in a folder: bare, with the format's extension, and nothing a dialog could misshow. */
function bareFileName(v: unknown, extension: string): v is string {
  return plain(v, 255) && v !== "." && v !== ".." && !/[/\\:]/.test(v) && v.toLowerCase().endsWith(`.${extension}`);
}

/**
 * The dry run's `approval`, sent back as `approved`: its
 * `model_hash`, `files` and, from a sidecar that binds the options,
 * `options_digest`; the hash and digest as the sidecar writes them and the
 * files as bare names with the format's extension. Anything else refuses the
 * request: an approval main cannot read would let a write go unbound.
 */
function approvedOf(v: unknown, extension: string): schema.ExportApproval {
  if (!isRecord(v)) throw new TypeError("exportFile: approved must be the dry run's approval");
  const extra = Object.keys(v).filter((k) => !(EXPORT_APPROVAL_FIELDS as readonly string[]).includes(k));
  if (extra.length > 0) throw new TypeError(`exportFile: approved has unknown field ${extra[0]!}`);
  const { model_hash: hash, files, options_digest: digest } = v;
  if (typeof hash !== "string" || !APPROVAL_HASH.test(hash)) throw new TypeError("exportFile: approved.model_hash must be the model's hash");
  if (!Array.isArray(files) || files.length === 0 || files.length > EXPORT_FILE_NAMES_MAX || !files.every((n) => bareFileName(n, extension))) throw new TypeError("exportFile: approved.files must be bare file names with the format's extension");
  if (typeof digest !== "string" || !APPROVAL_HASH.test(digest)) throw new TypeError("exportFile: approved.options_digest must be the dry run's digest");
  return copyApproval(v as unknown as schema.ExportApproval);
}

/** Same names in the same order. */
const sameNames = (a: readonly string[], b: readonly string[]): boolean => a.length === b.length && a.every((n, i) => n === b[i]);

/**
 * The page's export request. It names what to export, never where: only the
 * dialog answers that. Each known option is checked and copied; a malformed
 * one refuses the whole request rather than being dropped, because an export
 * that silently lost `components` would write the whole rocket instead.
 *
 * A part export (a part format, or any part option) must carry the approval
 * of its dry run: main asks before replacing the files that
 * approval names, and the sidecar writes only those, so the prompt cannot ask
 * about other files than the ones written. `fileNames`, when sent, must be
 * the approved files. A whole-rocket export (File > Export) writes one file
 * through the save dialog, which asks before replacing it, and takes no
 * `fileNames`.
 */
export function exportRequest(v: unknown): ExportFileRequest {
  if (!isRecord(v) || typeof v.projectId !== "string" || typeof v.format !== "string" || !Object.hasOwn(EXPORT_FILE_TYPES, v.format)) throw new TypeError("exportFile: expected a project and a format");
  const format = v.format as schema.ExportFormat;
  const config = text(v.config);
  const run = text(v.run);
  const defaultName = text(v.defaultName);
  const options: Record<string, unknown> = {};
  for (const key of EXPORT_PART_OPTIONS) {
    const value = v[key];
    if (value === undefined || value === null) continue;
    if (!PART_OPTION_CHECKS[key](value)) throw new TypeError(`exportFile: ${key} is malformed`);
    options[key] = Array.isArray(value) ? [...(value as unknown[])] : value;
  }
  let fileNames: string[] | undefined;
  if (v.fileNames !== undefined && v.fileNames !== null) {
    const extension = EXPORT_FILE_TYPES[format].extension;
    const names = v.fileNames;
    if (!Array.isArray(names) || names.length > EXPORT_FILE_NAMES_MAX || !names.every((n) => bareFileName(n, extension))) throw new TypeError("exportFile: fileNames must be bare file names with the format's extension");
    if (new Set(names.map((n: string) => n.toLowerCase())).size !== names.length) throw new TypeError("exportFile: fileNames repeat a name");
    fileNames = [...(names as string[])];
  }
  let approved: schema.ExportApproval | undefined;
  if (v.approved !== undefined && v.approved !== null) {
    approved = approvedOf(v.approved, EXPORT_FILE_TYPES[format].extension);
    // Main asks before replacing the approved files: names sent beside them must be the same, or the page and main would mean different files.
    if (fileNames !== undefined && !sameNames(fileNames, approved.files)) throw new TypeError("exportFile: fileNames must be the approved files");
    fileNames = [...approved.files];
  }
  const part = !(PROJECT_EXPORT_FORMATS as readonly string[]).includes(format) || Object.keys(options).length > 0;
  if (part && approved === undefined) throw new TypeError("exportFile: a part export needs the approval of its dry run");
  if (!part && fileNames !== undefined) throw new TypeError("exportFile: file names are for a part export; the rocket is one file");
  return {
    projectId: v.projectId,
    format,
    ...(config !== undefined ? { config } : {}),
    ...(run !== undefined ? { run } : {}),
    ...(defaultName !== undefined ? { defaultName } : {}),
    ...(options as ExportPartOptions),
    ...(fileNames !== undefined ? { fileNames } : {}),
    ...(approved !== undefined ? { approved } : {}),
  };
}

/**
 * The `export.file` params main sends for a checked request: its fields by
 * name, the path main chose, and `allow_outside`, which only main's socket may
 * set (D11). The page's `defaultName` and `fileNames` stay here; `approved`
 * goes on, so the sidecar writes only what the person approved (A3).
 */
export function exportFileParams(request: ExportFileRequest, path: string): RpcParams<"export.file"> {
  const { projectId, format, config, run, approved } = request;
  const params: RpcParams<"export.file"> = { projectId, format, path, allow_outside: true, ...(config === undefined ? {} : { config }), ...(run === undefined ? {} : { run }), ...(approved === undefined ? {} : { approved: copyApproval(approved) }) };
  for (const key of EXPORT_PART_OPTIONS) {
    const value = request[key];
    if (value !== undefined) Object.assign(params, { [key]: value });
  }
  return params;
}

/** The replace prompt's button order: Cancel first, so Return and Escape both refuse. */
export const REPLACE_CANCEL_BUTTON = 0;
export const REPLACE_ACCEPT_BUTTON = 1;
/** How many names the replace prompt lists before "and N more". */
const REPLACE_LISTED = 8;

function replaceBox(folder: string, names: readonly string[]): ReplaceBoxOptions {
  const listed = names.slice(0, REPLACE_LISTED).join("\n");
  const more = names.length > REPLACE_LISTED ? `\nand ${names.length - REPLACE_LISTED} more` : "";
  const one = names.length === 1;
  return {
    type: "warning",
    title: "RocketWright",
    message: one ? `Replace ${names[0]!}?` : `Replace ${names.length} files?`,
    detail: `${one ? "A file with this name is" : "Files with these names are"} already in ${folder}:\n\n${listed}${more}\n\nReplacing overwrites ${one ? "it" : "them"}.`,
    buttons: ["Cancel", "Replace"],
    defaultId: REPLACE_CANCEL_BUTTON,
    cancelId: REPLACE_CANCEL_BUTTON,
    noLink: true,
  };
}

/** How many written paths main remembers for Show in folder; the oldest go first. */
export const WRITTEN_PATHS_MAX = 1024;

/** The page's CSV: what to write and a default name, never where. */
function saveCsvRequest(v: unknown): SaveCsvRequest {
  if (!isRecord(v) || typeof v.text !== "string" || typeof v.defaultName !== "string") throw new TypeError("saveCsv: expected { defaultName, text }");
  return { defaultName: v.defaultName, text: v.text };
}

function activeProject(v: unknown): { dir: string; name: string } | null {
  if (v === null) return null;
  if (!isRecord(v) || typeof v.dir !== "string" || !isAbsolute(v.dir) || typeof v.name !== "string") throw new TypeError("setActiveProject: expected a project or null");
  return { dir: v.dir, name: v.name };
}

function dirtyAnswer(raw: unknown): DesktopDirtyAnswer {
  const v = raw as Partial<DesktopDirtyAnswer> | null;
  if (typeof v !== "object" || v === null || typeof v.id !== "number" || typeof v.dirty !== "boolean") throw new TypeError("dirtyAnswer: expected { id, dirty }");
  return { id: v.id, dirty: v.dirty };
}

function flushResult(raw: unknown): DesktopFlushResult {
  const v = raw as Partial<DesktopFlushResult> | null;
  if (typeof v !== "object" || v === null || typeof v.id !== "number" || !Array.isArray(v.problems) || !v.problems.every((p) => typeof p === "string")) throw new TypeError("flushDone: expected { id, problems }");
  return { id: v.id, problems: v.problems };
}

/** Registers the handlers on `ipc`; the returned function removes them. */
export function registerDesktopServices<W extends WindowLike>(deps: DesktopServices<W>): () => void {
  const { ipc, dialog, recents, documents, headless = false } = deps;
  const channels: string[] = [];
  const handle = (channel: string, fn: (win: W, ...args: unknown[]) => unknown): void => {
    channels.push(channel);
    ipc.handle(channel, (event, ...args) => {
      const win = deps.window();
      if (win === null || win.isDestroyed() || event.sender !== win.webContents) throw new Error(`${channel}: not the app window`);
      return fn(win, ...args);
    });
  };
  const pickOne = async (win: W, options: unknown, properties: OpenOptions["properties"]): Promise<string | null> => {
    if (headless) return null;
    const r = await dialog.showOpenDialog(win, { ...dialogOptions(options, documents), properties });
    return r.canceled ? null : (r.filePaths[0] ?? null);
  };

  // Paths an export of this launch wrote, oldest first: Show in folder reveals only these.
  const written = new Set<string>();
  const remember = (paths: readonly string[]): void => {
    for (const p of paths) {
      written.delete(p);
      written.add(p);
    }
    for (const p of written) {
      if (written.size <= WRITTEN_PATHS_MAX) break;
      written.delete(p);
    }
  };

  /** Where a folder export goes: the folder, then a confirm when any named file is already there. Null: not this time. */
  const exportFolder = async (win: W, request: ExportFileRequest, names: readonly string[]): Promise<string | null> => {
    const type = EXPORT_FILE_TYPES[request.format];
    const r = await dialog.showOpenDialog(win, { title: `Choose a folder for ${names.length} ${type.label} files`, defaultPath: documents(), properties: ["openDirectory", "createDirectory"] });
    const folder = r.canceled ? undefined : text(r.filePaths[0]);
    if (folder === undefined) return null;
    const present: string[] = [];
    for (const name of names) if (await deps.exists(join(folder, name))) present.push(name);
    if (present.length > 0) {
      const answer = await dialog.showMessageBox(win, replaceBox(folder, present));
      if (answer.response !== REPLACE_ACCEPT_BUTTON) return null;
    }
    return folder;
  };

  const c = DESKTOP_INVOKE_CHANNELS;
  handle(c.boot, () => deps.boot());
  handle(c.pickFolder, (win, options) => pickOne(win, options, ["openDirectory", "createDirectory"]));
  handle(c.pickFile, (win, options) => pickOne(win, options, ["openFile"]));
  handle(c.exportFile, async (win, raw): Promise<ExportFileResult> => {
    const request = exportRequest(raw);
    // A part export's names are its approval's: the files the sidecar will write, and the ones the replace prompt asks about.
    const names = request.approved?.files ?? request.fileNames ?? [];
    // The page's dry run said how many files: several need a folder (R7.2).
    const toFolder = names.length > 1;
    const type = EXPORT_FILE_TYPES[request.format];
    // A bare name, so the dialog opens in Documents whatever the page sent.
    const name = basename(request.defaultName ?? names[0] ?? `export.${type.extension}`) || `export.${type.extension}`;
    if (headless && deps.hiddenSaveDir === undefined) return { canceled: true };
    if (deps.exportFile === undefined) throw new Error("exportFile: the app server is not connected");
    let folder: string | null = null;
    let path: string | undefined;
    if (headless) {
      // Nobody can answer a dialog: the hidden save folder is the answer, and nothing is asked before replacing.
      if (toFolder) folder = deps.hiddenSaveDir!;
      else path = join(deps.hiddenSaveDir!, name);
    } else if (toFolder) {
      folder = await exportFolder(win, request, names);
      if (folder === null) return { canceled: true };
    } else {
      const options = { title: `Export ${type.label}`, defaultPath: name, filters: [{ name: type.label, extensions: [type.extension] }] };
      const r = await dialog.showSaveDialog(win, { ...dialogOptions(options, documents), properties: ["showOverwriteConfirmation", "createDirectory"] });
      path = r.canceled ? undefined : text(r.filePath);
      if (path === undefined) return { canceled: true };
    }
    // A trailing separator tells the sidecar this is a folder even before it exists.
    const target = folder === null ? path! : folder.endsWith(sep) ? folder : `${folder}${sep}`;
    let out: schema.ExportOut;
    try {
      out = await deps.exportFile(request, target);
    } catch (e) {
      // The design changed while the dialog was open (A3): nothing was written. The page asks again; main never retries.
      const conflict = exportConflictOf(e);
      if (conflict !== null) return { canceled: true, conflict };
      throw e;
    }
    // Main names what it wrote from what it chose, never from a path the page or sidecar could steer elsewhere.
    const paths = folder === null ? [target] : (out.files ?? [{ path: out.path }]).map((f) => join(folder, basename(f.path)));
    remember(paths);
    return { canceled: false, out, written: paths };
  });
  handle(c.showInFolder, (_win, path) => {
    if (typeof path !== "string" || !written.has(path)) throw new Error("showInFolder: not a file this app exported");
    if (!headless) deps.showItemInFolder(path);
  });
  handle(c.saveCsv, async (win, raw) => {
    const request = saveCsvRequest(raw);
    // A bare name, so the dialog opens in Documents whatever the page sent.
    const name = basename(request.defaultName) || "results.csv";
    if (headless) {
      if (deps.hiddenSaveDir === undefined) return { canceled: true };
      const path = join(deps.hiddenSaveDir, name);
      await deps.writeText(path, request.text);
      return { canceled: false, path };
    }
    const type = EXPORT_FILE_TYPES.csv;
    const r = await dialog.showSaveDialog(win, dialogOptions({ title: `Export ${type.label}`, defaultPath: name, filters: [{ name: type.label, extensions: [type.extension] }] }, documents));
    const path = r.canceled ? undefined : text(r.filePath);
    if (path === undefined) return { canceled: true };
    await deps.writeText(path, request.text);
    return { canceled: false, path };
  });
  handle(c.recents, () => recents.list());
  handle(c.removeRecent, (_win, dir) => {
    if (typeof dir !== "string") throw new TypeError("removeRecent: expected a path");
    return recents.remove(dir);
  });
  handle(c.setActiveProject, (_win, project) => recents.see(activeProject(project)));
  handle(c.setDirty, (_win, dirty) => {
    if (typeof dirty !== "boolean") throw new TypeError("setDirty: expected a boolean");
    deps.setDirty?.(dirty);
  });
  handle(c.flushDone, (_win, raw) => deps.flushDone?.(flushResult(raw)));
  handle(c.dirtyAnswer, (_win, raw) => deps.dirtyAnswer?.(dirtyAnswer(raw)));
  handle(c.relaunch, () => deps.relaunch());
  handle(c.prefs, () => deps.prefs.get());
  handle(c.setPrefs, (_win, patch) => deps.prefs.update(prefsPatch(patch)));
  handle(c.openProviders, () => deps.openProviders());
  return () => {
    for (const channel of channels) ipc.removeHandler(channel);
  };
}

/**
 * D10: Lecturn's live-tool call ends at 120 s and the server's guard at about
 * 115 s, so the dialog gives up first. A later accept would create a project
 * the agent was told failed.
 */
export const CONSENT_DEADLINE_MS = 100_000;

/** Button indexes: Cancel comes first, so it is the default on every platform. */
export const CONSENT_CANCEL_BUTTON = 0;
export const CONSENT_ACCEPT_BUTTON = 1;

export interface ConsentBoxOptions {
  type: "question";
  title: string;
  message: string;
  detail: string;
  buttons: string[];
  defaultId: number;
  cancelId: number;
  noLink: boolean;
  signal: AbortSignal;
}

export interface ConsentDialogLike<W> {
  /** `response` is optional because electron#55367 can resolve an aborted box without one. */
  showMessageBox(window: W, options: ConsentBoxOptions): Promise<{ response?: number }>;
}

export interface ConsentDeps<W extends WindowLike> {
  dialog: ConsentDialogLike<W>;
  /** Read per dialog: a box needs a parent, because `signal` does nothing on a parentless macOS box. */
  window: () => W | null;
  /** Raises the window, so the sheet is not hidden behind another app. */
  focus: () => void;
  /** A hidden run: nobody can answer, so every request is refused. */
  headless?: boolean;
  /** The default-units preference, read when a `project_new` is accepted (R3.4). */
  displayUnits?: () => DisplayUnits | null;
}

export interface ConsentDialogs {
  /** Shows the request once its turn comes. `signal` closes the box; the answer says why, when it is not an accept. */
  ask(request: HostRequest, signal: AbortSignal): Promise<HostAnswer>;
  /** Asks about a `rocketwright://open` link for a folder not already known here. */
  askOpenLink(path: string): Promise<HostAnswer>;
  /** Closes every box and refuses every later request. */
  close(): void;
}

const declining = (declined: HostDecline): HostAnswer => ({ accepted: false, declined });

/** Main checks again here: it is the one showing the box, whatever the server sent. */
function refusedText(r: HostRequest): boolean {
  if (DIALOG_UNSAFE_NAME.test(r.path) || DIALOG_UNSAFE_NAME.test(r.name ?? "")) return true;
  if (r.request === undefined) return false;
  return DIALOG_UNSAFE_TEXT.test(r.request) || Array.from(r.request).length > PROJECT_TOOL_REQUEST_MAX || r.request.split("\n").length > PROJECT_TOOL_REQUEST_MAX_LINES;
}

function linkText(path: string): Pick<ConsentBoxOptions, "message" | "detail" | "buttons"> {
  return {
    message: "A link wants to open a project",
    detail: `Folder: ${path}\n\nOpen it only if you started this and trust the folder.`,
    buttons: ["Cancel", "Open project"],
  };
}

function consentText(r: HostRequest): Pick<ConsentBoxOptions, "message" | "detail" | "buttons"> {
  const isNew = r.tool === "project_new";
  const facts = [...(r.name !== undefined ? [`Name: ${r.name}`] : []), `Folder: ${r.path}`, ...(r.template !== undefined ? [`Template: ${r.template}`] : [])];
  const work = r.request !== undefined && r.request !== "" ? `\n\nA new thread will then start on this request:\n\n${r.request}` : "";
  return {
    message: isNew ? "The agent wants to create a new project" : "The agent wants to open a project",
    detail: facts.join("\n") + work,
    buttons: ["Cancel", isNew ? "Create project" : "Open project"],
  };
}

/**
 * One box at a time, in arrival order. `HostChannel` refuses a second request
 * while one waits, but its caller's deadline can free that slot with a box
 * still up, so main keeps its own order.
 */
export function createConsentDialogs<W extends WindowLike>(deps: ConsentDeps<W>): ConsentDialogs {
  const { dialog, headless = false } = deps;
  const asking = new Set<AbortController>();
  let closed = false;
  let tail: Promise<unknown> = Promise.resolve();

  type Text = Pick<ConsentBoxOptions, "message" | "detail" | "buttons">;
  const show = (text: Text, signal: AbortSignal): Promise<{ response?: number }> | "no_window" => {
    const win = deps.window();
    if (win === null || win.isDestroyed()) return "no_window";
    deps.focus();
    return dialog.showMessageBox(win, {
      type: "question",
      title: "RocketWright",
      ...text,
      defaultId: CONSENT_CANCEL_BUTTON,
      cancelId: CONSENT_CANCEL_BUTTON,
      noLink: true,
      signal,
    });
  };

  const present = async (text: Text, signal: AbortSignal | null, onAccept: () => HostAnswer): Promise<HostAnswer> => {
    const cancel = new AbortController();
    asking.add(cancel);
    const abort = (): void => cancel.abort();
    signal?.addEventListener("abort", abort, { once: true });
    // From arrival, not from showing: the server's clock started when it sent this.
    const deadline = setTimeout(abort, CONSENT_DEADLINE_MS);
    const cancelled = new Promise<null>((resolve) => cancel.signal.addEventListener("abort", () => resolve(null), { once: true }));
    // A box already aborted is never opened (electron#55367), and the next waits until this one has really closed.
    const turn = tail.then(async (): Promise<{ response?: number } | "no_window" | null> => (cancel.signal.aborted ? null : await show(text, cancel.signal)));
    tail = turn.catch(() => undefined);
    try {
      // The race answers on time even if a box ignores its signal.
      const result = await Promise.race([turn, cancelled]);
      if (result === "no_window") return declining("unavailable");
      if (result?.response === CONSENT_ACCEPT_BUTTON) return onAccept();
      // Electron can answer an aborted box with no response or with Cancel; the abort is what happened.
      if (cancel.signal.aborted) return declining(closed ? "unavailable" : "timeout");
      return declining("cancelled");
    } finally {
      clearTimeout(deadline);
      signal?.removeEventListener("abort", abort);
      asking.delete(cancel);
    }
  };

  return {
    ask: async (request, signal) => {
      if (headless || closed) return declining("unavailable");
      if (signal.aborted) return declining("timeout");
      if (refusedText(request)) return declining("refused");
      return present(consentText(request), signal, () => {
        const displayUnits = request.tool === "project_new" ? deps.displayUnits?.() : null;
        return displayUnits === null || displayUnits === undefined ? { accepted: true } : { accepted: true, displayUnits };
      });
    },
    askOpenLink: async (path) => {
      if (headless || closed) return declining("unavailable");
      if (DIALOG_UNSAFE_NAME.test(path)) return declining("refused");
      return present(linkText(path), null, () => ({ accepted: true }));
    },
    close: () => {
      closed = true;
      for (const cancel of asking) cancel.abort();
    },
  };
}
