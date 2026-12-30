/**
 * Faces, edges and corners in a person's words: "Battery walls · front face".
 *
 * The mesh file describes each face for whoever writes references ("flat face
 * of "Battery walls" from `l80`, facing -Y"): the feature that made it, the
 * item of its sketch, an axis. A person knows the feature by name and the
 * sides as the view cube has them, and has never seen an item's id. An edge or
 * a corner has no description of its own; the faces that meet there give it one.
 *
 * A label in another form is shown as it is, so a newer worker's words are
 * never lost.
 */
import type { PartMeshFile } from "@rw/contracts";
import type { Topo } from "../../viewport/topo.ts";
import { neighbours, type Neighbours } from "../../viewport/topoPick.ts";

export interface FaceWords {
  /** The name of the feature that made it, when the label tells. */
  feature: string | null;
  /** What it is among that feature's faces: "front face", "round face, diameter 11 mm". */
  noun: string;
}

/** The sides as the view cube names them. */
const SIDES: Record<string, string> = { "+Z": "top face", "-Z": "bottom face", "-Y": "front face", "+Y": "back face", "-X": "left face", "+X": "right face" };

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
}

export interface WordsContext {
  /** In the order they are built. */
  features: readonly { id: string; name: string }[];
  /** The feature that made a face, by the face's name, where the session has said: a pattern's copy is labelled for the feature it copies. */
  makers?: Readonly<Record<string, string>> | undefined;
  /** The name of a body for a person. */
  bodyName: (body: string) => string;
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
    if (flat !== null) return say(last.feature, `${kind} between the ${flat} faces`);
    return say(last.feature, `${kind} between the ${join(own.map((f) => short(f.noun)))}`);
  };

  return {
    of(t) {
      const key = `${t.kind} ${t.body} ${t.index}`;
      const known = cache.get(key);
      if (known !== undefined) return known;
      const mesh = meshes.get(t.body);
      let out: TopoWords;
      if (t.kind === "body" || mesh === undefined) {
        const name = ctx.bodyName(t.body);
        out = { maker: place.has(t.body) ? t.body : byName(name), text: `${name} · whole body` };
      } else if (t.kind === "face") {
        const face = mesh.faces[t.index] ?? { firstTriangle: 0, triangleCount: 0, name: "", label: "face" };
        const w = faceWords(face.label);
        out = { ...say(w.feature, w.noun), maker: makerOf(face) };
      } else {
        let n = near.get(t.body);
        if (n === undefined) near.set(t.body, (n = neighbours(mesh)));
        const faces = (t.kind === "edge" ? n.edge(t.index) : n.vertex(t.index)).map((f) => mesh.faces[f]!);
        const makers = faces.map(makerOf).filter((m) => m !== null);
        const maker = makers.reduce<string | null>((a, b) => (a === null || (place.get(b) ?? -1) > (place.get(a) ?? -1) ? b : a), null);
        out = { ...where(t.kind === "edge" ? "edge" : "corner", faces.map((f) => faceWords(f.label))), maker };
      }
      cache.set(key, out);
      return out;
    },
  };
}
