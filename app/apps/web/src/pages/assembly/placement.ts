/**
 * Where a custom part sits, as the Placement panel shows it, and the edits that
 * put it somewhere else. The model has two ways to say it: `attach` alone (one
 * end or the middle against another, moved along the rocket and turned about
 * it) and a `mount` beside it (any frame of the part against any frame of
 * something else). The panel shows one form for both, and writes the shorter
 * one wherever it says the same.
 *
 * Read from the sources, not from the evaluated model: an offset can be an
 * expression, which has to survive being looked at.
 */
import { parse as parseToml } from "smol-toml";
import { containmentAllowed, type PatchOp, type schema } from "@rw/contracts";
import { uniqueId } from "../../state/ops/ids.ts";
import type { DeepReadonly } from "../../state/index.ts";
import { faceWords } from "../../viewport/componentFaces.ts";
import { framesOf, type MateTarget } from "../../viewport/mates.ts";
import type { EvalComponent } from "../../viewport/part-shapes.ts";
import { componentDoc, type SourceFilesLike } from "../components/source.ts";
import { parseLiteral } from "../../ui/fields/units.ts";
import { attachmentFor, defaultParent } from "./attach-targets.ts";
import { treeLabel } from "./ComponentTree.tsx";

export type Component = DeepReadonly<schema.EvalComponent>;

/** Each length and angle is a source value: `"6 mm"`, an expression, or "" for none. */
export interface Placement {
  /** The part's own side: an end, the middle, or a mate frame of its document. */
  frame: string;
  /** With `face` for a face, and its lasting name in `frame`. */
  on: MateTarget;
  /** Along the axes of what it is on: x is aft for everything but another part's mate frame. */
  x: string;
  y: string;
  z: string;
  /** About the rocket's axis. */
  spin: string;
  /** About the z axis of what it is on. */
  turn: string;
  flip: boolean;
}

const OUTSIDE: ReadonlySet<string> = new Set(["trapezoidal_fin_set", "elliptical_fin_set", "freeform_fin_set", "tube_fin_set", "launch_lug", "rail_button"]);
const ENDS: ReadonlySet<string> = new Set(["fore", "mid", "aft"]);
/** An end or the middle of the part itself, and not a mate frame of its document. */
export const isEnd = (frame: string): boolean => ENDS.has(frame);
/** Lies on the axis of what it belongs to, so turning about the rocket turns the part in place. */
export const onAxis = (frame: string): boolean => ENDS.has(frame) || frame === "axis";
export const onWall = (frame: string): boolean => frame === "bore" || frame === "outer";

const text = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" && v !== 0 ? String(v) : "");
/** Nothing, or a value that is plainly nothing. */
export const isZero = (v: string): boolean => v === "" || parseLiteral(v) === 0;
const record = (v: unknown): Readonly<Record<string, unknown>> => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const split = (ref: string): MateTarget => {
  const dot = ref.indexOf(".");
  return dot < 0 ? { component: ref, frame: "fore" } : { component: ref.slice(0, dot), frame: ref.slice(dot + 1) };
};
const same = (a: MateTarget, b: MateTarget): boolean => a.component === b.component && a.frame === b.frame && (a.face === undefined) === (b.face === undefined);

/** Two lengths of the sources added up, either of which may be an expression. */
function sum(a: string, b: string): string {
  if (isZero(a)) return b;
  if (isZero(b)) return a;
  const bare = (v: string) => v.replace(/^\s*=\s*/, "");
  return `= ${bare(a)} + (${bare(b)})`;
}

/** What the sources say about `c`, in their own words: an attachment can name an anchor that is no frame. Null when `c` is no custom part. */
export function writtenPlacement(files: SourceFilesLike, c: Component): Placement | null {
  if (c.shape.type !== "part") return null;
  const doc = componentDoc(files, c.id) ?? {};
  const attach = record(doc["attach"]);
  // The evaluated model knows the end that counts when none is written.
  const to = split(text(attach["to"]) || c.attach?.to || "");
  const at = text(attach["at"]);
  const spin = text(attach["spin"]);
  const none = { x: "", y: "", z: "", spin, turn: "", flip: false };
  if (doc["mount"] === undefined) return { ...none, frame: at || c.attach?.at || "fore", on: to, x: text(attach["offset"]) };
  const mount = record(doc["mount"]);
  const by = record(mount["offset"]);
  const target = mount["on"];
  const face = typeof target === "object" ? record(target) : null;
  return {
    frame: text(mount["frame"]) || at || (target === undefined ? (c.attach?.at ?? "fore") : "fore"),
    on: target === undefined ? to : face !== null ? { component: text(face["component"]), frame: text(face["face"]), face: text(face["label"]) } : split(text(target)),
    // Where the mount names nothing it starts from the attachment, offset and all.
    x: target === undefined ? sum(text(attach["offset"]), text(by["x"])) : text(by["x"]),
    y: text(by["y"]),
    z: text(by["z"]),
    spin,
    turn: text(mount["turn"]),
    flip: mount["flip"] === true,
  };
}

/** A length of the model as the sources write one, to the nanometre. */
const mm = (m: number): string => `${Number((m * 1000).toFixed(6))} mm`;

/** How far off the axis an attachment alone puts `c`, and where it can be, in words that follow the tube. */
function offAxis(files: SourceFilesLike, c: Component, target: Component, anchor: string): string {
  if (Math.abs(c.radial) < 1e-9) return "";
  const radial = record(componentDoc(files, c.id)?.["attach"])["radial"];
  if (typeof radial === "string" && radial !== "outer" && radial !== "inner") return radial;
  const wall = target.anchors.find((a) => a.name === anchor)?.r;
  return anchor === "outer" && wall === c.radial && componentDoc(files, target.id)?.["od"] !== undefined ? `= c.${target.id}.od / 2` : mm(c.radial);
}

/** How far an anchor lies behind the frame that stands for it, and which one that is. */
function frameFor(target: Component, anchor: string): { frame: string; behind: number } {
  const x = target.anchors.find((a) => a.name === anchor)?.x;
  if (ENDS.has(anchor) || x === undefined) return { frame: anchor, behind: 0 };
  const [fore, aft] = [x - target.x_fore, x - target.x_aft];
  const end = Math.abs(aft) < Math.abs(fore) ? { frame: "aft", behind: aft } : { frame: "fore", behind: fore };
  return Math.abs(end.behind) < 1e-9 ? { ...end, behind: 0 } : end;
}

/**
 * The placement the sources give `c`, by frames a mount has too; null when `c`
 * is no custom part. An attachment names anchors, and some of those are no
 * frames (a nose cone's base, a tube's bore as `inner`), or turn a part
 * differently: one attached to the outside of a tube keeps its own axes, one
 * mounted there has its z axis outward. Those are told as an end and the
 * distance from the axis, which is the same pose, so that the next edit starts
 * from where the part is.
 */
export function readPlacement(files: SourceFilesLike, c: Component, components: readonly Component[]): Placement | null {
  const p = writtenPlacement(files, c);
  const target = components.find((o) => o.id === p?.on.component);
  if (p === null || target === undefined || componentDoc(files, c.id)?.["mount"] !== undefined) return p;
  const { frame, behind } = frameFor(target, p.on.frame);
  return { ...p, on: { ...p.on, frame }, x: behind === 0 ? p.x : sum(p.x, mm(behind)), y: offAxis(files, c, target, p.on.frame) };
}

// ---- what there is to choose --------------------------------------------------------

/** `carrier` in the project's files: its name, and the names of its mate frames by id. */
export function documentWords(files: SourceFilesLike, document: string): { name: string; frames: ReadonlyMap<string, string> } {
  const frames = new Map<string, string>();
  let name = document;
  try {
    const doc = parseToml(files[`parts/${document}.part.toml`] ?? "");
    if (typeof doc["name"] === "string" && doc["name"] !== "") name = doc["name"];
    for (const f of Array.isArray(doc["features"]) ? doc["features"] : []) {
      const { id, name: called, kind } = record(f);
      if (kind === "mate_frame" && typeof id === "string") frames.set(id, typeof called === "string" && called !== "" ? called : id);
    }
  } catch {
    // The session says what is wrong with a file that does not parse.
  }
  return { name, frames };
}

const WORDS: Record<string, string> = { fore: "fore end", mid: "middle", aft: "aft end", axis: "axis", bore: "inner bore", outer: "outer surface", inner: "inner bore", base: "base", tip: "tip" };

/** "Clear payload tube", "aft end". */
export function mateWords(files: SourceFilesLike, components: readonly Component[], on: MateTarget): { part: string; frame: string } {
  const c = components.find((o) => o.id === on.component);
  // A custom part's lasting names say nothing to a person, and what was written beside one does.
  const face = on.face === undefined ? undefined : c?.shape.type === "part" ? on.face || "a face" : faceWords(on.frame);
  if (c === undefined) return { part: on.component, frame: face ?? WORDS[on.frame] ?? on.frame };
  const own = c.shape.type === "part" ? documentWords(files, c.shape.document).frames.get(on.frame) : undefined;
  const nose = c.shape.type === "nose_cone" ? { fore: "tip", aft: "base" }[on.frame] : undefined;
  return { part: treeLabel(c), frame: face ?? own ?? nose ?? WORDS[on.frame] ?? on.frame };
}

/** `id` and everything placed on it, directly or not: a part cannot be put on what follows it. */
export function followers(components: readonly Component[], id: string): ReadonlySet<string> {
  const out = new Set([id]);
  for (let grew = true; grew; ) {
    grew = false;
    for (const c of components) {
      if (out.has(c.id)) continue;
      const on = c.shape.type === "part" ? c.shape.mount?.on : undefined;
      if (out.has(c.attach?.to.split(".")[0] ?? "") || (on !== undefined && out.has(on))) {
        out.add(c.id);
        grew = true;
      }
    }
  }
  return out;
}

/** What the part can go on, component by component in the order of the tree. */
export function mateChoices(components: readonly Component[], skip: ReadonlySet<string>): { component: Component; frames: string[] }[] {
  return components.flatMap((c) => {
    if (skip.has(c.id) || c.cut || hostAnchor(components, { component: c.id, frame: "mid" }) === null) return [];
    const frames = framesOf(c as EvalComponent).map((f) => f.frame);
    return frames.length === 0 ? [] : [{ component: c, frames }];
  });
}

/** The part's own side: its ends, its middle and its mate frames. */
export function ownFrames(files: SourceFilesLike, document: string): { id: string; words: string }[] {
  return [...["fore", "mid", "aft"].map((id) => ({ id, words: WORDS[id]! })), ...[...documentWords(files, document).frames].map(([id, words]) => ({ id, words }))];
}

// ---- writing it ---------------------------------------------------------------------

/**
 * What a part mounted on `on` is attached to, which decides what it is inside
 * of in the tree, the checks and the mass: the surface for the outside of a
 * body, for another custom part whatever that is attached to, else the bore of
 * the nearest thing that holds parts.
 */
function hostAnchor(components: readonly Component[], on: MateTarget): string | null {
  const of = (id: string | null | undefined) => components.find((c) => c.id === id);
  const target = of(on.component);
  if (target === undefined) return null;
  if (target.shape.type === "part") return target.attach?.to ?? null;
  const surface = (c: Component) => (containmentAllowed(c.shape.type, "part", "surface") && c.anchors.some((a) => a.name === "outer") ? `${c.id}.outer` : null);
  if (on.frame === "outer" && surface(target) !== null) return surface(target);
  // What is on a fin or a rail button is outside what those are on.
  const outside = on.face !== undefined && OUTSIDE.has(target.shape.type);
  const seen = new Set<string>();
  for (let c: Component | undefined = target; c !== undefined && !seen.has(c.id); c = of(c.parent)) {
    seen.add(c.id);
    if (outside && c !== target && surface(c) !== null) return surface(c);
    const held = attachmentFor("part", c);
    if (held !== null) return held.to;
  }
  return null;
}

/** The `on` of a mount. */
const written = (on: MateTarget): unknown => (on.face === undefined ? `${on.component}.${on.frame}` : { component: on.component, face: on.frame, ...(on.face === "" ? {} : { label: on.face }) });

const put = (out: Record<string, unknown>, key: string, value: string): void => {
  if (!isZero(value)) out[key] = value;
};

/** The anchor `attach` has for a frame of `c`: a nose cone's ends have names of their own. */
function anchorOf(c: Component, frame: string): string | null {
  const name = c.shape.type === "nose_cone" ? ({ fore: "tip", aft: "base" }[frame] ?? frame) : frame;
  return ENDS.has(frame) && c.anchors.some((a) => a.name === name) ? `${c.id}.${name}` : null;
}

/**
 * The two tables that say `p`. `was` is the component's own `attach`, whose
 * other keys stay, and `now` what the sources say so far (null for a part that
 * is not in the rocket): on what it is on already, the part keeps the words it
 * was attached in. `mounted` is whether it has a mount.
 */
function tables(components: readonly Component[], p: Placement, was: Readonly<Record<string, unknown>>, now: Placement | null, mounted: boolean): { attach: Record<string, unknown>; mount: Record<string, unknown> | null } {
  const target = components.find((c) => c.id === p.on.component);
  const { to: had, at: _at, offset: along, spin: _spin, radial, ...rest } = was;
  const stays = now !== null && same(now.on, p.on);
  // Attached as it is, and as far from the axis: only what `attach` has words for is different.
  const attached = stays && !mounted && typeof had === "string" && (now.y === p.y || (isZero(now.y) && isZero(p.y)));
  if (p.on.face === undefined && ENDS.has(p.frame) && (attached || isZero(p.y)) && isZero(p.z) && isZero(p.turn) && !p.flip) {
    const [, anchor = ""] = typeof had === "string" ? had.split(".") : [];
    const behind = target === undefined ? 0 : frameFor(target, anchor).behind;
    // An anchor that is not where its frame is can only be kept with the offset it was written with.
    const keeps = attached && (behind === 0 || now.x === p.x);
    const to = keeps ? had : target !== undefined && attachmentFor("part", target) !== null ? anchorOf(target, p.on.frame) : null;
    if (to !== null) {
      const attach: Record<string, unknown> = { ...rest, to, at: p.frame, ...(attached && radial !== undefined ? { radial } : {}) };
      put(attach, "offset", keeps && behind !== 0 ? text(along) : p.x);
      put(attach, "spin", p.spin);
      return { attach, mount: null };
    }
  }
  // On what it is on already, what it is attached to was somebody's choice: a part on the outside of a tube stays outside.
  const chosen = stays && typeof had === "string" && (p.on.face !== undefined || had.split(".")[0] === p.on.component);
  const host = chosen ? had : hostAnchor(components, p.on);
  if (host === null) throw new Error("Nothing there can hold a part.");
  const outside = (ref: string) => ref.endsWith(".outer");
  // Attached to the same thing already: the anchor it names stays as it was written.
  const kept = typeof had === "string" && had.split(".")[0] === host.split(".")[0] && outside(had) === outside(host);
  const attach: Record<string, unknown> = { ...rest, to: kept ? had : host };
  put(attach, "spin", p.spin);
  const mount: Record<string, unknown> = { frame: p.frame, on: written(p.on) };
  const offset: Record<string, unknown> = {};
  put(offset, "x", p.x);
  put(offset, "y", p.y);
  put(offset, "z", p.z);
  if (Object.keys(offset).length > 0) mount["offset"] = offset;
  put(mount, "turn", p.turn);
  if (p.flip) mount["flip"] = true;
  return { attach, mount };
}

const equal = (a: Placement, b: Placement): boolean =>
  a.frame === b.frame && same(a.on, b.on) && a.flip === b.flip && (["x", "y", "z", "spin", "turn"] as const).every((k) => a[k] === b[k] || (isZero(a[k]) && isZero(b[k])));

/** The edits that place `c` as `p`; none when it is there already. */
export function placementOps(files: SourceFilesLike, components: readonly Component[], c: Component, p: Placement): PatchOp[] {
  const now = readPlacement(files, c, components);
  if (now !== null && equal(now, p)) return [];
  const doc = componentDoc(files, c.id) ?? {};
  const { attach, mount } = tables(components, p, record(doc["attach"]), now, doc["mount"] !== undefined);
  return [
    { op: "add", path: `/c/${c.id}/attach`, value: attach as never },
    ...(mount !== null ? [{ op: "add" as const, path: `/c/${c.id}/mount`, value: mount as never }] : doc["mount"] !== undefined ? [{ op: "remove" as const, path: `/c/${c.id}/mount` }] : []),
  ];
}

/** Where a part that is not in the rocket yet starts: the middle of what is selected, or of the last body part. Null when nothing can hold it. */
export function firstPlacement(components: readonly Component[], selected: readonly string[]): Placement | null {
  const parent = defaultParent(components.filter((c) => attachmentFor("part", c) !== null), selected);
  if (parent === null) return null;
  return { frame: "mid", on: { component: parent.id, frame: "mid" }, x: "", y: "", z: "", spin: "", turn: "", flip: false };
}

/** The id the document gets as a component. */
export function componentIdFor(components: readonly Component[], document: string): string {
  return uniqueId(document, components.map((c) => c.id), "part");
}

/** The edit that puts `document` into the rocket as `id`. */
export function newPartOps(components: readonly Component[], id: string, document: string, material: string | null, p: Placement): PatchOp[] {
  const { attach, mount } = tables(components, p, {}, null, false);
  return [{ op: "add", path: `/c/${id}`, value: { type: "part", document, attach, ...(material !== null ? { material } : {}), ...(mount !== null ? { mount } : {}) } as never }];
}

/** What is typed into a field, as the sources write it: a plain number is in `unit`, and anything that is no size is an expression. */
export function sourceOf(typed: string, unit: string): string {
  const t = typed.trim().replace(/°$/, " deg");
  if (t === "") return "";
  if (/^[-+]?(\d+\.?\d*|\.\d+)$/.test(t)) return `${Number(t)} ${unit}`;
  if (t.startsWith("=") || parseLiteral(t) !== null) return t;
  return `= ${t}`;
}
