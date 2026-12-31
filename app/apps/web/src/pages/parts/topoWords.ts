/**
 * Faces, edges and corners in a person's words: "Battery walls · outer face".
 *
 * The mesh file describes each face for whoever writes references ("flat face
 * of "Battery walls" from `l80`, facing -Y"): the feature that made it, the
 * item of its sketch, an axis. A person knows the feature by name and the
 * sides as the view cube has them, those of a wall as its outer and inner side
 * (`walls.ts`), and has never seen an item's id. An edge or a corner has no
 * description of its own; the faces that meet there give it one.
 *
 * A label in another form is shown as it is, so a newer worker's words are
 * never lost.
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import type { Topo, TopoKind } from "../../viewport/topo.ts";
import { edgeOf, flatNormal, neighbours, type Neighbours } from "../../viewport/topoPick.ts";
import { wallsOf, type Wall, type WallFace } from "./walls.ts";

export interface FaceWords {
  /** The name of the feature that made it, when the label tells. */
  feature: string | null;
  /** What it is among that feature's faces: "front face", "round face, diameter 11 mm". */
  noun: string;
}

/** The sides as the view cube names them. */
const SIDES: Record<string, string> = { "+Z": "top face", "-Z": "bottom face", "-Y": "front face", "+Y": "back face", "-X": "left face", "+X": "right face" };

const FLAT = /^flat face of ".+".*, facing [-+][XYZ](, a copy)?$/;
const LABEL = /^(.+?) of "(.+)"(?: from `[^`]*`)?(?:, (.*))?$/;

export function faceWords(label: string): FaceWords {
  const m = LABEL.exec(label);
  if (m === null) return { feature: null, noun: label.replace(/ from `[^`]*`/g, "") };
  const [, what, feature, rest = ""] = m;
  const copy = /(^|, )a copy$/.test(rest);
  const detail = rest.replace(/(^|, )a copy$/, "");
  const facing = /^facing (.*)$/.exec(detail);
  let noun: string;
  if (facing !== null) noun = SIDES[facing[1]!] ?? "sloped face";
  else noun = `${what!}${detail === "" ? "" : `, ${detail}`}`;
  if (facing !== null && what === "cut face") noun = `cut, ${noun}`;
  return { feature: feature!, noun: `${noun}${copy ? ", copied" : ""}` };
}

/** "round face, diameter 11 mm" without its size. */
const short = (noun: string): string => noun.split(",")[0]!;

/** "front", "back and top" of "front face", "back face", "top face". */
function sides(nouns: readonly string[]): string | null {
  const words = nouns.map((n) => /^(\w+) face$/.exec(short(n))?.[1]);
  if (words.some((w) => w === undefined || w === "round" || w === "curved")) return null;
  return join(words as string[]);
}

/** "top outer", of the edge a wall's top has with one of its sides. */
function rimOf(nouns: readonly string[]): string | null {
  const [end, side] = [/^(top|bottom) face$/, /^(outer|inner|end) face$/].map((re) => nouns.flatMap((n) => re.exec(short(n))?.[1] ?? [])[0]);
  return end === undefined || side === undefined ? null : `${end} ${side}`;
}

function join(words: readonly string[]): string {
  return words.length < 2 ? (words[0] ?? "") : `${words.slice(0, -1).join(", ")} and ${words.at(-1)!}`;
}

export interface TopoWords {
  /** The id of the feature that made it; for an edge or a corner, of the last of those that meet there. */
  maker: string | null;
  /** The whole of it: "Battery walls · edge between the front and top faces". */
  text: string;
}

export interface Words {
  of(t: Topo): TopoWords;
  /** The same, and which of a feature's alike walls it is on: for a list, where nothing points at it. */
  full(t: Topo): string;
  /** The narrowest flat face beside the edge at a point of the part (mm). */
  tightAt(at: readonly [number, number, number]): Tight | null;
}

/** A face as wide as an edge has to itself, and what is on its other side. */
export interface Tight {
  /** "top face" */
  noun: string;
  /** From the edge to the one across it (mm). */
  wide: number;
  /** The lasting name of that one. */
  across: string | null;
  /** The feature whose face begins there, where it is another than the face's own. */
  beside: string | null;
}

export interface WordsContext {
  /** In the order they are built. */
  features: readonly { id: string; name: string }[];
  /** The feature that made a face, by the face's name, where the session has said: a pattern's copy is labelled for the feature it copies. */
  makers?: Readonly<Record<string, string>> | undefined;
  /** The name of a body for a person. */
  bodyName: (body: string) => string;
}

/** How far a flat face goes from one of its straight edges, and whether a line lies there. Null for any other. */
function widthFrom(mesh: PartMeshFile, edge: number, face: number): { mm: number; reaches: (points: ArrayLike<number>) => boolean } | null {
  const points = mesh.edges[edge]?.points ?? [];
  const f = mesh.faces[face];
  const normal = flatNormal(mesh, face);
  if (normal === null || f === undefined || points.length < 6) return null;
  const from = new THREE.Vector3(points[0], points[1], points[2]);
  const along = new THREE.Vector3().fromArray(points as unknown as number[], points.length - 3).sub(from);
  const inward = normal.clone().cross(along).normalize();
  if (inward.lengthSq() < 0.5) return null;
  const v = new THREE.Vector3();
  const off = (list: ArrayLike<number>, i: number): number => v.fromArray(list as number[], 3 * i).sub(from).dot(inward);
  for (let i = 0; i < points.length / 3; i++) if (Math.abs(off(points, i)) > 1e-3) return null;
  let far = 0;
  for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++) {
    const d = off(mesh.positions, mesh.triangles[i]!);
    if (Math.abs(d) > Math.abs(far)) far = d;
  }
  if (Math.abs(far) < 1e-6) return null;
  return {
    mm: Number(Math.abs(far).toFixed(4)),
    reaches: (list) => {
      for (let i = 0; i < list.length / 3; i++) if (Math.abs(off(list, i) - far) > 1e-3) return false;
      return list.length > 0;
    },
  };
}

/** The words of one part's meshes. Edges and corners are worked out when they are asked for. */
export function topoWords(bodies: readonly { body: string; mesh: PartMeshFile }[], ctx: WordsContext): Words {
  const near = new Map<string, Neighbours>();
  const meshes = new Map(bodies.map((b) => [b.body, b.mesh]));
  const order = new Map(ctx.features.map((f, i) => [f.name, i]));
  const place = new Map(ctx.features.map((f, i) => [f.id, i]));
  const byName = (name: string | null): string | null => (name === null ? null : (ctx.features[order.get(name) ?? -1]?.id ?? null));
  const makerOf = (face: PartMeshFile["faces"][number]): string | null => ctx.makers?.[face.name] ?? byName(faceWords(face.label).feature);
  const cache = new Map<string, TopoWords>();
  const walls = new Map<string, ReadonlyMap<number, WallFace>>();
  const wallFaces = (body: string, mesh: PartMeshFile): ReadonlyMap<number, WallFace> => {
    let w = walls.get(body);
    if (w === undefined) walls.set(body, (w = wallsOf(mesh, (label) => (FLAT.test(label) ? faceWords(label).feature : null))));
    return w;
  };
  const around = (body: string, mesh: PartMeshFile, kind: TopoKind, index: number): readonly number[] => {
    if (kind === "face") return [index];
    let n = near.get(body);
    if (n === undefined) near.set(body, (n = neighbours(mesh)));
    return kind === "edge" ? n.edge(index) : n.vertex(index);
  };
  /** The one wall all that is wall of these faces is of. */
  const wallOf = (body: string, mesh: PartMeshFile, faces: readonly number[]): Wall | null => {
    const found = new Set(faces.flatMap((f) => wallFaces(body, mesh).get(f)?.wall ?? []));
    return found.size === 1 ? [...found][0]! : null;
  };

  const say = (feature: string | null, what: string): TopoWords => ({ maker: byName(feature), text: feature === null ? what.charAt(0).toUpperCase() + what.slice(1) : `${feature} · ${what}` });

  const where = (kind: "edge" | "corner", faces: readonly FaceWords[]): TopoWords => {
    if (faces.length === 0) return say(null, kind);
    const last = faces.reduce((a, b) => ((order.get(b.feature ?? "") ?? -1) > (order.get(a.feature ?? "") ?? -1) ? b : a));
    const own = faces.filter((f) => f.feature === last.feature);
    const others = [...new Set(faces.filter((f) => f.feature !== last.feature).map((f) => f.feature ?? short(f.noun)))];
    const flat = sides(own.map((f) => f.noun));
    if (others.length > 0) {
      const mine = own.length === 1 ? `the ${short(own[0]!.noun)}` : flat === null ? "its faces" : `the ${flat} faces`;
      return say(last.feature, `${kind} of ${mine}, at ${join(others)}`);
    }
    if (own.length === 1) return say(last.feature, `${kind} of the ${short(own[0]!.noun)}`);
    const rim = own.length === 2 && kind === "edge" ? rimOf(own.map((f) => f.noun)) : null;
    if (rim !== null) return say(last.feature, `${rim} edge`);
    if (flat !== null) return say(last.feature, `${kind} between the ${flat} faces`);
    return say(last.feature, `${kind} between the ${join(own.map((f) => short(f.noun)))}`);
  };

  const of = (t: Topo): TopoWords => {
    const key = `${t.kind} ${t.body} ${t.index}`;
    const known = cache.get(key);
    if (known !== undefined) return known;
    const mesh = meshes.get(t.body);
    let out: TopoWords;
    if (t.kind === "body" || mesh === undefined) {
      const name = ctx.bodyName(t.body);
      out = { maker: place.has(t.body) ? t.body : byName(name), text: `${name} · whole body` };
    } else {
      const inWall = wallFaces(t.body, mesh);
      const wordsOf = (index: number): FaceWords => {
        const w = faceWords(mesh.faces[index]?.label ?? "face");
        const side = inWall.get(index)?.noun ?? null;
        // A copy stays one.
        return side === null ? w : { ...w, noun: w.noun.replace(/^\w+ face/, side) };
      };
      if (t.kind === "face") {
        const w = wordsOf(t.index);
        const face = mesh.faces[t.index];
        out = { ...say(w.feature, w.noun), maker: face === undefined ? null : makerOf(face) };
      } else {
        const faces = around(t.body, mesh, t.kind, t.index);
        const makers = faces.map((f) => makerOf(mesh.faces[f]!)).filter((m) => m !== null);
        const maker = makers.reduce<string | null>((a, b) => (a === null || (place.get(b) ?? -1) > (place.get(a) ?? -1) ? b : a), null);
        out = { ...where(t.kind === "edge" ? "edge" : "corner", faces.map(wordsOf)), maker };
      }
    }
    cache.set(key, out);
    return out;
  };

  return {
    of,
    full(t) {
      const { text } = of(t);
      const mesh = meshes.get(t.body);
      const which = mesh === undefined || t.kind === "body" ? null : (wallOf(t.body, mesh, around(t.body, mesh, t.kind, t.index))?.which ?? null);
      return which === null ? text : `${text}, ${which}`;
    },
    tightAt(at) {
      const edge = edgeOf(bodies, at);
      const mesh = edge === null ? undefined : meshes.get(edge.body);
      if (edge === null || mesh === undefined) return null;
      let out: Tight | null = null;
      for (const face of around(edge.body, mesh, "edge", edge.index)) {
        const wide = widthFrom(mesh, edge.index, face);
        if (wide === null || (out !== null && out.wide <= wide.mm)) continue;
        const own = faceWords(mesh.faces[face]!.label);
        const across = mesh.edges.findIndex((e, i) => i !== edge.index && wide.reaches(e.points) && around(edge.body, mesh, "edge", i).includes(face));
        const other = across === -1 ? undefined : around(edge.body, mesh, "edge", across).find((f) => f !== face);
        const beside = other === undefined ? null : faceWords(mesh.faces[other]!.label).feature;
        out = { noun: short(own.noun), wide: wide.mm, across: mesh.edges[across]?.name ?? null, beside: beside === own.feature ? null : beside };
      }
      return out;
    },
  };
}
