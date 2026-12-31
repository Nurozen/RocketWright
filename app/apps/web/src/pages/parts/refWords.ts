/** References in words, and the ones that are chosen by name because nothing on the canvas stands for them. */
import type { Ref } from "./featureForm.ts";
import { refTarget, words } from "./featureForm.ts";
import type { PartDoc, PartFeature } from "./model.ts";
import type { Naming } from "./partsUi.ts";

export interface RefContext {
  doc: PartDoc;
  /** The features a reference can be to: those above the feature that makes it. */
  above: readonly PartFeature[];
  /** The bodies there are at that point. */
  bodies: readonly string[];
  components: readonly { id: string; name: string }[];
  parts: readonly { id: string; name: string }[];
  /** The words of what is on the canvas. */
  naming: Pick<Naming, "of"> | null;
}

export interface RefOption {
  label: string;
  refs: readonly Ref[];
}

const PLANES: Record<string, string> = { xy: "Top plane, XY", yz: "Right plane, YZ", xz: "Front plane, XZ" };
const THING: Record<string, string> = { face: "A face", edge: "An edge", vertex: "A corner", body: "A body" };
/** Features that stand for nothing solid. */
const NOT_SOLID = new Set(["sketch", "plane", "axis", "point", "mate_frame"]);

interface Entity {
  id: string;
  type: string;
  construction?: boolean;
  start?: string;
  end?: string;
  center?: string;
}

const entitiesOf = (f: PartFeature): Entity[] => (Array.isArray(f.fields?.["entities"]) ? (f.fields["entities"] as Entity[]) : []);

/** The points a person would call points: the ends of lines are corners of the drawing. */
function pointsOf(f: PartFeature): { id: string; label: string }[] {
  const all = entitiesOf(f);
  const ends = new Set(all.flatMap((e) => [e.start, e.end]));
  const centres = new Map(all.flatMap((e) => (e.center === undefined ? [] : [[e.center, e.type] as const])));
  let n = 0;
  return all.flatMap((e) => (e.type !== "point" || ends.has(e.id) ? [] : [{ id: e.id, label: centres.has(e.id) ? `centre of ${centres.get(e.id)} ${++n}` : `point ${++n}` }]));
}

function curvesOf(f: PartFeature): { id: string; label: string }[] {
  const count = new Map<string, number>();
  return entitiesOf(f).flatMap((e) => {
    if (e.type === "point" || e.type === "text") return [];
    const n = (count.get(e.type) ?? 0) + 1;
    count.set(e.type, n);
    return [{ id: e.id, label: `${e.type} ${n}` }];
  });
}

/** The curves or points of a sketch that a reference can be to, each with its words. */
export const drawnItems = (kind: "sketch_curve" | "sketch_point", f: PartFeature): { id: string; label: string }[] => (kind === "sketch_curve" ? curvesOf(f) : pointsOf(f));

/** A label somebody wrote; the session's own describe a thing for a program, with quotes and drawing ids. */
const written = (label: string | undefined): string | null => (label === undefined || label === "" || /["`]|\bfacing [-+(]/.test(label) ? null : label);

export function refWords(ref: Ref, ctx: RefContext): string {
  const { kind, name } = refTarget(ref);
  const feature = (id: string): string | undefined => ctx.doc.features.find((f) => f.id === id)?.name;
  switch (kind) {
    case "plane":
      return PLANES[name] ?? feature(name) ?? "A plane that was deleted";
    case "axis":
      return /^[xyz]$/.test(name) ? `${name.toUpperCase()} axis` : (feature(name) ?? "An axis that was deleted");
    case "point":
    case "frame":
      return name === "origin" ? "Origin" : (feature(name) ?? `A ${kind} that was deleted`);
    case "feature":
      return feature(name) ?? "A feature that was deleted";
    case "component":
      return ctx.components.find((c) => c.id === name)?.name ?? words(name);
    case "part":
      return ctx.parts.find((p) => p.id === name)?.name ?? words(name);
    case "sketch_point":
    case "sketch_curve": {
      const [sketch, item] = name.split("/");
      const f = ctx.doc.features.find((x) => x.id === sketch);
      const of = f === undefined ? undefined : drawnItems(kind, f).find((e) => e.id === item);
      return f === undefined ? "A sketch that was deleted" : `${f.name} · ${of?.label ?? (kind === "sketch_point" ? "point" : "curve")}`;
    }
    default:
      return written(ref["label"]) ?? ctx.naming?.of(kind, name) ?? THING[kind] ?? words(kind);
  }
}

/** What can be chosen by name for a field that takes these kinds. */
export function refOptions(takes: readonly string[], many: boolean, ctx: RefContext): RefOption[] {
  const one = (kind: string, name: string): RefOption => {
    const ref = { [kind]: name };
    return { label: refWords(ref, ctx), refs: [ref] };
  };
  const made = (kind: string): string[] => ctx.above.filter((f) => f.kind === kind).map((f) => f.id);
  return takes.flatMap((kind): RefOption[] => {
    switch (kind) {
      case "plane":
        return ["xy", "xz", "yz", ...made("plane")].map((n) => one(kind, n));
      case "axis":
        return ["x", "y", "z", ...made("axis")].map((n) => one(kind, n));
      case "point":
        return ["origin", ...made("point")].map((n) => one(kind, n));
      case "frame":
        // The part's own frame is its origin planes and axes, listed as such.
        return [...(takes.some((t) => t === "plane" || t === "axis" || t === "point") ? [] : ["origin"]), ...made("mate_frame")].map((n) => one(kind, n));
      case "feature":
        return ctx.above.filter((f) => !NOT_SOLID.has(f.kind)).map((f) => one(kind, f.id));
      case "body":
        return ctx.bodies.map((b) => one(kind, b));
      case "component":
        return ctx.components.map((c) => one(kind, c.id));
      case "part":
        return ctx.parts.filter((p) => p.id !== ctx.doc.part).map((p) => one(kind, p.id));
      case "sketch_point":
      case "sketch_curve":
        return ctx.above.flatMap((f) => {
          if (f.kind !== "sketch") return [];
          const each = drawnItems(kind, f).map((i) => one(kind, `${f.id}/${i.id}`));
          return many && kind === "sketch_point" && each.length > 1 ? [{ label: `${f.name} · all ${each.length} points`, refs: each.flatMap((o) => o.refs) }, ...each] : each;
        });
      default:
        return [];
    }
  });
}
