/**
 * RocketWright's Lecturn app registration (spec W2.1, plan B8; Lecturn
 * `AppRegistration`). Lecturn pins a grant to `headlessTools` and
 * `embedOrigins`: changing either (the binary path, `listArgs`, an origin)
 * asks the user to approve RocketWright again. The instructions are not
 * pinned, but a paired user server keeps the text of its first grant until the
 * next granted re-pair, so the project rules are repeated where each lease or
 * turn refreshes them: the `project_new`/`project_open` descriptions and the
 * window's host context (D8).
 *
 * - `headlessTools` runs the same `rocketwright` binary as the app's own rw
 *   sidecar (`RW_SIDECAR_BIN`, Makefile `RW_PLAIN_BIN`), so both share one
 *   lock protocol: Lecturn's call path is `rocketwright mcp --project <root>`
 *   (an owner or a relay, D4), and it refreshes definitions only through the
 *   lock-free `listArgs` (`mcp --list-tools`, decision 11). `listArgs` hides
 *   `project_create`: the app's agent creates projects with `rw_project_new`.
 *   Only `listArgs` carries the flag; the sidecar refuses a Lecturn call to
 *   that tool on its own, for a paired server still holding an older listing.
 * - `embedOrigins`: any loopback port (D9). Plain-web dev and `vite preview`
 *   bind port 0, and a changed origin would need re-approval.
 * - `gatedTools: []`: every gate is app-decided (`_meta["lecturn/approval-required"]`, W1.3).
 * - `instructions`: the old runtime block (`agent/runtimePrompt.ts`) rewritten
 *   for any provider, with the agent-visible `rw_<tool>` names (W2.2). rw:
 *   refs are plain text there (CPW2A): agents copy the style, and Lecturn
 *   renders inline code literally, so a backticked ref shows no chip.
 */
import { existsSync, readFileSync, statSync } from "node:fs";
import { delimiter, isAbsolute, join, resolve } from "node:path";
import type { ConnectOptions } from "@lecturn/embed/node";
import { sidecarBinary } from "../sidecar/SidecarClient.ts";

export type AppRegistration = ConnectOptions["registration"];

export const RW_APP_ID = "dev.rocketwright.app";
export const RW_APP_NAME = "RocketWright";
/** Agent-visible names are `rw_<tool>` (Claude: `mcp__lecturn__rw_<tool>`). */
export const RW_LECTURN_TOOL_PREFIX = "rw";
export const RW_OPEN_URL_TEMPLATE = "rocketwright://open?workspace={workspaceRoot}&thread={threadId}";
export const RW_REF_PREFIXES = ["rw:"] as const;
export const RW_EMBED_ORIGINS = ["http://127.0.0.1:*"] as const;
/** Lecturn's caps: a PNG of at most 64 KB, instructions of at most 8 KB (UTF-8). */
export const ICON_MAX_BYTES = 64 * 1024;
export const INSTRUCTIONS_MAX_BYTES = 8 * 1024;

/** `app/apps/desktop/assets/app-icon-128.png` (this file is `app/apps/server/src/lecturn/`). */
export const APP_ICON_PATH = resolve(import.meta.dirname, "../../../desktop/assets/app-icon-128.png");

/** Provider-neutral: no `mcp__*` names, nothing that assumes a Claude host. */
export const RW_LECTURN_INSTRUCTIONS = [
  "# RocketWright",
  "This thread belongs to a RocketWright project: its workspace root is the project directory, and the RocketWright tools are named rw_<tool>.",
  "- Write rw: references as plain text (rw:c/fins), never inside backticks or code blocks, so they render as links. Tool names, file names and field names need no code formatting either.",
  "- Example reply: The fins rw:c/fins now span 50 mm, and rw_design_check passes with no errors.",
  "- rocketwright.toml (project settings), rocket.rw.toml (the rocket: params and components, with included files under parts/), and the configs, sims and engines folders (*.rw.toml) are the canonical model. Everything else (renders, runs, the 3D view) is derived from them.",
  "- Change the model only through the RocketWright tools (rw_model_patch, rw_component_add, rw_component_remove, ...), never by editing the files directly. Use dry_run: true to preview a change.",
  "- Run the design check after every edit: call rw_design_check and read the diagnostics and the check delta. Fix errors before moving on.",
  "- Never claim an edit, a design, or a simulation succeeded without a passing rw_design_check (and, for simulations, a complete run) to back it.",
  "- A custom part is a solid no component type describes (a bracket, a sled, a shroud): a list of features in parts/<id>.part.toml. rw_part_list names them. Read one with rw_part_get and change it only with rw_part_edit; rw_part_help has the fields of every op and kind of feature: name all you will need in topics of one call. rw_part_names has the faces, edges and frames to refer to. In a sketch the op sketch_tool draws whole shapes and trims, rounds, offsets, mirrors and repeats curves, constraints included; its import brings in the curves of a DXF or SVG file of the project. rw_part_render draws it for you, whole or cut open. A through hole starts at the surface of the wall its sketch lies in; from a sketch in a gap between two walls it goes one way unless both_sides is set. A shape made elsewhere (a battery, a motor retainer) comes in from a STEP file with rw_part_import_body; a boolean feature then cuts or joins with it as {part: its id}.",
  "- Work on a custom part in this order. Read what is there. Work out the bodies, volume and size the result must have. Send the whole change as one rw_part_edit with those numbers in expect. Look at what the reply says changed, and at its picture of the part cut open there. Check the sizes that matter with rw_part_measure, then the part with rw_design_check (part: its id), and the whole rocket when the part is in it. A name the person writes for something that has a size is the name of the parameter that sets that size, even if a feature carries the name too. Only then report the part done, naming what you verified. draft_open in a reply means that the person has unsaved changes to that part: tell them what you changed. If it does not build, or a number is not as asked, say that it is not done and why.",
  "- Leave a new part out of the rocket unless the person wants it in. rw_part_place puts it in: attach says in which tube and where, params gives this one its own sizes, and mount lays a frame of the part on a tube's wall or on another part. Give it a material or a mass. Colors and light of single faces and bodies are set_appearance in rw_part_edit. After placing or moving parts, check for interference, for fit, and that wire holes, vent holes and the way to fasteners stay clear; fix what you find or report it. rw_design_check with part and openings (the ids of the features that make the holes) answers all three.",
  "- To look for yourself use rw_render (drawings and 3D views; camera, section, isolate, hide and clear show what is inside) and rw_part_render: neither touches the person's window. Both take look: \"night\", in the dark and lit by the parts that have an emission; use it to judge lights. To show the person something use rw_viewport_show. rw_viewport_render captures the window as they see it, and rw_plot_render a Results plot.",
  "- rw: refs (rw:c/fins, rw:run/<id>) name components, configs, sims, runs, and steps. Mentioned refs arrive as chips in the user's message; read their current values with rw_model_get before relying on them.",
  "- rw_simulate returns a job_id; poll rw_job_status until it is complete or failed. rw_engine_simulate returns the finished run.",
  "- A thread cannot change projects. In this app, start a new project with rw_project_new and open an existing one with rw_project_open, instead of rw init. Each asks the person in a dialog, switches the window and starts a new thread in that project; this thread stays where it is.",
  "- Put in request only the work the person asked for that is left after that step, in their terms, adding no checks, fixes or steps of your own: it becomes the new thread's first message. Leave it out when nothing is left. If the person cancels or the call is refused, tell them and stop; do not retry.",
  "- A thread that starts from such a request does what it asks and no more. If a check then reports problems, tell the person; do not add parts or change the model to clear them unless asked.",
  "- You may write planning and scratch files (plans, notes, drafts) in the project. Keep all of them inside its artifacts/ folder, in subfolders if you like, and create the folder if it is missing. RocketWright ignores artifacts/, so nothing there changes the model or its history.",
  "- Imports, exports, network fetches, large jobs, and calls that delete a custom part or most of its features (a history restore too) may need the user's approval. If a call is refused or not approved, do not retry it unless the user asks.",
  "- To export parts for printing, cutting, or CAD, call rw_export_file with components and a format (stl, 3mf, step, dxf, or svg). Name only parts with a solid: a parachute, streamer, shock cord, mass, or cut fails the whole call (children of a named part are skipped with a reason). A custom part is exported in a call of its own: pass part (its id) in place of components. A fin set exports one fin unless you pass instances: all. With step, assembly: true writes the components, or without any the whole rocket, as one file with each part in its place. Quote the sizes, volumes, and warnings it returns. A model error in what a part is built from (its parents, what it is attached to, its cuts and slotted fins) refuses the export with those diagnostics: fix them first. The files stay inside the project; for anywhere else, point the person at Export parts… in the File menu.",
  "- The motor library is built in and works offline. Only when the user asks for ThrustCurve, or for a real motor the library lacks, search thrustcurve.org with rw_thrustcurve_search, then download one motor file into lib/motors with rw_thrustcurve_fetch (it needs the user's approval). Assign its lib: ref and check. Never reach the network otherwise.",
].join("\n");

/** `data:image/png;base64,…` of `path`; throws unless it is a PNG of at most 64 KB. */
export function iconDataUrl(path: string = APP_ICON_PATH): string {
  const png = readFileSync(path);
  if (png.subarray(0, 8).toString("hex") !== "89504e470d0a1a0a") throw new Error(`${path}: not a PNG`);
  if (png.length > ICON_MAX_BYTES) throw new Error(`${path}: ${png.length} bytes, over Lecturn's ${ICON_MAX_BYTES}-byte icon cap`);
  return `data:image/png;base64,${png.toString("base64")}`;
}

/**
 * The absolute `rocketwright` the app's own sidecar runs (`sidecarBinary`:
 * `RW_SIDECAR_BIN`, else `rocketwright` on PATH), as Lecturn requires an
 * absolute `headlessTools.command`.
 */
export function absoluteSidecarBinary(bin: string = sidecarBinary(), env: NodeJS.ProcessEnv = process.env): string {
  if (isAbsolute(bin)) return bin;
  if (bin.includes("/")) return resolve(bin);
  for (const dir of (env.PATH ?? "").split(delimiter)) {
    if (dir === "") continue;
    const candidate = join(dir, bin);
    try {
      if (existsSync(candidate) && statSync(candidate).isFile()) return resolve(candidate);
    } catch {
      // unreadable PATH entry: keep looking
    }
  }
  throw new Error(`${bin}: not found on PATH (set RW_SIDECAR_BIN to the rocketwright binary)`);
}

export interface RegistrationOptions {
  /** Absolute `rocketwright` path (default: `absoluteSidecarBinary()`). */
  bin?: string;
  /** Icon PNG (default: `APP_ICON_PATH`). */
  iconPath?: string;
}

export function rocketwrightRegistration(opts: RegistrationOptions = {}): AppRegistration {
  const command = opts.bin ?? absoluteSidecarBinary();
  if (!isAbsolute(command)) throw new Error(`headlessTools.command must be absolute: ${command}`);
  if (Buffer.byteLength(RW_LECTURN_INSTRUCTIONS) > INSTRUCTIONS_MAX_BYTES) throw new Error("instructions exceed Lecturn's 8 KB cap");
  return {
    appId: RW_APP_ID,
    name: RW_APP_NAME,
    iconDataUrl: iconDataUrl(opts.iconPath),
    toolPrefix: RW_LECTURN_TOOL_PREFIX,
    openUrlTemplate: RW_OPEN_URL_TEMPLATE,
    refPrefixes: [...RW_REF_PREFIXES],
    headlessTools: {
      command,
      args: ["mcp", "--project", "{workspaceRoot}"],
      listArgs: ["mcp", "--list-tools", "--hide-project-create", "--project", "{workspaceRoot}"],
      cwd: "{workspaceRoot}",
    },
    liveTools: true,
    gatedTools: [],
    embedOrigins: [...RW_EMBED_ORIGINS],
    instructions: RW_LECTURN_INSTRUCTIONS,
  };
}
