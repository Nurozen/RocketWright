/**
 * What is drawn in the part's sketches, over the part, while a dialog's field
 * takes curves or points of a sketch: a click puts one in the field, or takes
 * it out. Each is where the worker last solved it.
 */
import type { schema } from "@rw/contracts";
import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import type * as THREE from "three/webgpu";
import type { AppStore } from "../../state/store.ts";
import type { FeatureDialog } from "../../state/types.ts";
import { project } from "../../viewport/topoPick.ts";
import type { PreviewView } from "../fabricate/previewView.ts";
import { refKey, refsOf, refTarget } from "./featureForm.ts";
import type { PartDoc, PartFeature } from "./model.ts";
import { drawnItems } from "./refWords.ts";
import { axesOf, toPart, type SketchFrame } from "./sketch/frame.ts";
import { geometryOf, runsOf, type Geometry } from "./sketch/geom.ts";
import { sketchFields, type P2 } from "./sketch/model.ts";

const KINDS = ["sketch_curve", "sketch_point"] as const;
/** Curves whose outline only the worker knows. */
const WORKED_OUT = new Set(["spline", "text", "projected"]);

export interface SketchPicksProps {
  store: AppStore;
  dialog: FeatureDialog;
  doc: PartDoc;
  /** The features a reference can be to. */
  above: readonly PartFeature[];
  view: RefObject<PreviewView | null>;
  /** Brings what is drawn into view, with the part: the points are in the part's axes. */
  onReveal: (points: readonly THREE.Vector3[]) => void;
  /** A new object with each frame drawn, so the lines follow the camera. */
  frame: unknown;
}

interface Drawn {
  id: string;
  name: string;
  at: SketchFrame;
  all: Geometry;
  items: readonly { kind: (typeof KINDS)[number]; id: string; label: string }[];
}

export function SketchPicks({ store, dialog, doc, above, view, onReveal, frame }: SketchPicksProps) {
  void frame;
  const field = dialog.form.fields.find((f) => f.key === dialog.active);
  const takes = field?.type === "refs" ? KINDS.filter((k) => field.takes.includes(k)).join() : "";
  const [solved, setSolved] = useState<Readonly<Record<string, schema.PartSketchOut>>>({});
  const [over, setOver] = useState<{ key: string; words: string; x: number; y: number } | null>(null);
  const ids = above.map((f) => f.id).join();

  // What a spline or a projected edge looks like is in no document, and where some planes lie only a build says.
  useEffect(() => {
    setSolved({});
    if (takes === "") return;
    let live = true;
    for (const f of above) {
      if (f.kind !== "sketch" || f.status === "suppressed" || (f.frame != null && !sketchFields(f.fields ?? {}).entities.some((e) => WORKED_OUT.has(e.type)))) continue;
      void store
        .getState()
        .parts.solvedSketch(f.id)
        .then((out) => live && out !== null && setSolved((was) => ({ ...was, [f.id]: out })));
    }
    return () => {
      live = false;
    };
  }, [store, doc, takes, ids]);
  useEffect(() => setOver(null), [takes, ids]);

  const sketches = useMemo((): readonly Drawn[] => {
    if (takes === "") return [];
    return above.flatMap((f) => {
      if (f.kind !== "sketch" || f.status === "suppressed") return [];
      const fields = sketchFields(f.fields ?? {});
      const frame = f.frame ?? solved[f.id]?.frame;
      if (frame == null) return [];
      const items = KINDS.filter((k) => takes.includes(k)).flatMap((kind) => drawnItems(kind, f).map((i) => ({ ...i, kind })));
      return [{ id: f.id, name: f.name, at: axesOf(frame), all: geometryOf(fields, solved[f.id]?.solved ?? null), items }];
    });
  }, [takes, ids, doc, solved]);

  // The view shows the part, and a drawing nothing is made from yet can lie beside it.
  const reveal = useRef(onReveal);
  reveal.current = onReveal;
  useEffect(() => {
    const c = view.current?.pickCamera();
    if (c === undefined) return;
    const points = sketches.flatMap((s) => s.items.flatMap((i) => [s.all.get(i.id)].flatMap((g) => (g === undefined ? [] : g.kind === "point" ? [g.at] : runsOf(g).flat())).map((p) => toPart(s.at, p))));
    const seen = (p: THREE.Vector3): boolean => {
      const q = project(c, p);
      return q !== null && q.x >= 0 && q.y >= 0 && q.x <= c.w && q.y <= c.h;
    };
    if (points.some((p) => !seen(p))) reveal.current(points);
  }, [sketches, view]);

  const camera = sketches.length === 0 ? null : (view.current?.pickCamera() ?? null);
  if (camera === null) return null;
  const held = refsOf(dialog.values[field!.key]);
  const keys = new Set(held.map(refKey));
  /** The sketches something is picked in: the others step back. */
  const own = new Set(held.map((r) => refTarget(r).name.split("/")[0]));
  const on = (at: SketchFrame, p: P2) => project(camera, toPart(at, p));
  const path = (at: SketchFrame, run: readonly P2[]): string =>
    run
      .flatMap((p, i) => {
        const c = on(at, p);
        return c === null ? [] : [`${i === 0 ? "M" : "L"}${c.x.toFixed(1)} ${c.y.toFixed(1)}`];
      })
      .join("");
  return (
    <>
      <svg className="rw-sketch-picks" width="100%" height="100%" data-testid="parts.sketch-picks" aria-hidden>
        {sketches.map((s) => (
          <g key={s.id} data-aside={own.size > 0 && !own.has(s.id) ? "true" : undefined}>
            {s.items.map((i) => {
              const g = s.all.get(i.id);
              const ref = { [i.kind]: `${s.id}/${i.id}` };
              const key = refKey(ref);
              if (g === undefined) return null;
              const words = `${s.name} · ${i.label}`;
              const point = g.kind === "point" ? on(s.at, g.at) : null;
              const d = g.kind === "point" ? "" : runsOf(g).map((r) => path(s.at, r)).join("");
              return (
                <g
                  key={key}
                  className="rw-sketch-picks__item"
                  data-own-pick
                  data-testid="parts.sketch-pick"
                  data-ref={`${s.id}/${i.id}`}
                  data-picked={keys.has(key) ? "true" : undefined}
                  data-over={over?.key === key ? "true" : undefined}
                  data-construction={g.construction ? "true" : undefined}
                  onPointerMove={(e) => {
                    const r = e.currentTarget.ownerSVGElement!.getBoundingClientRect();
                    setOver({ key, words, x: e.clientX - r.left, y: e.clientY - r.top });
                  }}
                  onPointerLeave={() => setOver(null)}
                  onClick={() => store.getState().parts.giveRefs([ref], true)}
                >
                  {point !== null && (
                    <>
                      <circle className="rw-sketch-picks__reach" cx={point.x} cy={point.y} r={9} />
                      <circle className="rw-sketch-picks__point" cx={point.x} cy={point.y} r={4} />
                    </>
                  )}
                  {d !== "" && (
                    <>
                      <path className="rw-sketch-picks__reach" d={d} />
                      <path className="rw-sketch-picks__curve" d={d} />
                    </>
                  )}
                </g>
              );
            })}
          </g>
        ))}
      </svg>
      {over !== null && (
        <div className="rw-part-picking__tip" data-testid="parts.sketch-picks.tip" data-flip-x={over.x > camera.w - 280 ? "true" : undefined} data-flip-y={over.y > camera.h - 80 ? "true" : undefined} style={{ left: over.x, top: over.y }} aria-hidden>
          <span className="rw-part-picking__words">{over.words}</span>
        </div>
      )}
    </>
  );
}
