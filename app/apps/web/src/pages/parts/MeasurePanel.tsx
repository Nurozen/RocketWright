/**
 * Measure: what the session says about the picks. One pick gives its own
 * sizes, two the distance and the angle between them, none the whole part.
 * Every number is the session's (`part_measure`); this only shows it in the
 * project's units.
 */
import { useEffect, useMemo, useState } from "react";
import type { schema } from "@rw/contracts";
import { Icon } from "../../shell/Icon.tsx";
import { manifestDisplayUnits, MANIFEST } from "../../state/displayUnits.ts";
import type { Units } from "../../state/types.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { DiagnosticText } from "../../ui/DiagnosticText.tsx";
import { Phrases } from "../../ui/Phrases.tsx";
import type { Topo } from "../../viewport/topo.ts";
import { anchorOf } from "../../viewport/topoPick.ts";
import type { PartEntry } from "./model.ts";
import type { PickModel } from "./PartPicking.tsx";
import { upgradeLine } from "./PartUpgradeNote.tsx";
import { angleText, areaText, inUnits, lengthText, massText, pointText, volumeText } from "./partUnits.ts";
import { usePartsUi, type PartsUi } from "./partsUi.ts";

export interface Reading {
  id: string;
  label: string;
  text: string;
}

const AXES = ["X", "Y", "Z"] as const;

/** Where the axis of a round thing is and which way it runs: "12, 8, 0 mm · along Z". Of two, each has its diameter with it. */
function axisText({ at_mm, along, diameter_mm }: schema.PartRound, units: Units, sized: boolean): string {
  const main = along.findIndex((v) => Math.abs(v) > 1 - 1e-6);
  const way = main === -1 ? `(${along.map((v) => Number(v.toFixed(3))).join(", ")})` : AXES[main]!;
  return `${pointText(at_mm, units)} · along ${way}${sized && diameter_mm != null ? ` · ⌀ ${lengthText(diameter_mm, units)}` : ""}`;
}

/** The numbers a measurement has, each with its name. */
export function readings(m: schema.PartMeasureOut, units: Units, mass?: string): Reading[] {
  const out: Reading[] = [];
  const add = (id: string, label: string, text: string | null) => text !== null && out.push({ id, label, text });
  const n = m.numbers ?? null;
  // Two holes are spaced from axis to axis; the other distance is from wall to wall.
  const axes = m.axes ?? null;
  add("axes", axes?.parallel === false ? "Between axes, nearest" : "Between axes", axes === null ? null : axes.parallel && axes.distance_mm < 1e-6 ? `0 ${units} · one axis` : lengthText(axes.distance_mm, units));
  add("distance", axes === null ? "Distance" : "Wall to wall", m.distance_mm == null ? null : lengthText(m.distance_mm, units));
  add("angle", "Angle", m.angle_deg == null ? null : angleText(m.angle_deg));
  // Between two things these would be the first one's alone.
  if (m.b == null) {
    add("length", "Length", m.length_mm == null ? null : lengthText(m.length_mm, units));
    add("diameter", "Diameter", m.radius_mm == null ? null : lengthText(2 * m.radius_mm, units));
    add("radius", "Radius", m.radius_mm == null ? null : lengthText(m.radius_mm, units));
    add("area", "Area", m.area_mm2 == null ? null : areaText(m.area_mm2, units));
    add("axis", "Axis at", m.round == null ? null : axisText(m.round, units, false));
  } else {
    add("axis", "First axis at", m.round == null ? null : axisText(m.round, units, true));
    add("other-axis", "Second axis at", m.other_round == null ? null : axisText(m.other_round, units, true));
  }
  if (n !== null) {
    add("mass", "Mass", m.mass_kg == null ? null : massText(m.mass_kg, units, mass));
    add("center", m.mass_kg == null ? "Centre of volume" : "Centre of mass", pointText(n.center_mm, units));
    add("volume", "Volume", volumeText(n.volume_mm3, units));
    add("area", "Surface area", areaText(n.area_mm2, units));
  }
  return out;
}

/** What the session is asked about: by name, or, for what has none, by a point on it. */
export function measureRef(t: Topo, model: PickModel): Record<string, unknown> {
  if (t.name !== "") return { [t.kind]: t.name };
  const mesh = model.bodies.find((b) => b.body === t.body)?.mesh;
  const p = mesh === undefined ? null : anchorOf(mesh, t)?.point;
  return { [t.kind]: p === null || p === undefined ? "" : [p.x, p.y, p.z] };
}

export function MeasurePanel({ store, ui, entry, model }: { store: AppStore; ui: PartsUi; entry: PartEntry; model: PickModel | null }) {
  const picks = useAppState(store, (s) => s.parts.picks);
  const units = useAppState(store, (s) => s.ui.units);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated ?? null);
  const manifest = useAppState(store, (s) => s.project.snapshot?.files?.files[MANIFEST]);
  const revision = useAppState(store, (s) => (s.parts.doc?.part === entry.id ? s.parts.doc.revision : null));
  const chosen = usePartsUi(ui).materials[entry.id];
  const [answer, setAnswer] = useState<{ key: string; out: schema.PartMeasureOut | { error: string } } | null>(null);

  const materials = useMemo(
    () =>
      Object.entries(evaluated?.materials ?? {})
        .flatMap(([name, m]) => (m?.density == null || m.density <= 0 ? [] : [{ name, density: m.density }]))
        .toSorted((a, b) => a.name.localeCompare(b.name)),
    [evaluated],
  );
  // The part's place in the rocket says what it is made of; one that is placed nowhere is asked about.
  const placed = evaluated?.components?.find((c) => (entry.placed_by ?? []).includes(c.id) && c.material != null)?.material ?? null;
  const material = materials.find((m) => m.name === (chosen ?? placed)) ?? null;
  const weighed = picks.length === 0 || (picks.length === 1 && picks[0]!.kind === "body");

  const [a, b] = picks;
  // The session measures the saved part, which is not what is on the canvas while it is rolled back or being changed.
  const other = model !== null && !model.whole;
  const asks = picks.length <= 2 && model !== null && !other && model.part === entry.id;
  const what = asks ? { ...(a === undefined ? {} : { a: measureRef(a, model) }), ...(b === undefined ? {} : { b: measureRef(b, model) }), ...(weighed && material !== null ? { density_kg_m3: material.density } : {}) } : null;
  const key = what === null || revision === null ? null : `${entry.id} ${revision} ${JSON.stringify(what)}`;
  useEffect(() => {
    if (key === null || what === null) return;
    let live = true;
    void store
      .getState()
      .parts.measure(entry.id, what)
      .then((out) => live && setAnswer({ key, out }));
    return () => {
      live = false;
    };
    // `key` is `what`, the part and its revision in one string.
  }, [store, key]);

  const out = answer !== null && answer.key === key ? answer.out : null;
  const words = (t: Topo): string => (model === null ? "" : inUnits(model.words.full(t), units));
  const upgraded = entry.upgrade == null ? null : upgradeLine(entry.upgrade);
  const mass = manifestDisplayUnits(manifest)["mass"];
  const at = a?.kind === "vertex" && b === undefined ? model?.bodies.find((x) => x.body === a.body)?.mesh.vertices[a.index]?.position : undefined;

  return (
    <section className="rw-measure" role="region" aria-label="Measure" data-testid="parts.measure" data-state={key === null ? "idle" : out === null ? "busy" : "error" in out ? "error" : "ready"}>
      <header className="rw-measure__head">
        <h2 className="rw-measure__title">Measure</h2>
        <button type="button" className="rw-icon-button" data-testid="parts.measure.close" aria-label="Close Measure" title="Close Measure" onClick={() => ui.setMeasure(false)}>
          <Icon name="close" size={16} />
        </button>
      </header>
      {other && <p className="rw-measure__hint">{store.getState().parts.dialog !== null ? "Accept or cancel the feature to measure the part." : "Roll to the end to measure the part."}</p>}
      {!other && picks.length <= 2 && (
        <ul className="rw-measure__of" data-testid="parts.measure.of">
          {picks.length === 0 ? <li>Whole part</li> : picks.map((t, i) => <li key={i}>{words(t)}</li>)}
        </ul>
      )}
      {other ? null : picks.length > 2 ? (
        <p className="rw-measure__hint">{picks.length} things are picked. Pick one thing for its sizes, or two for the distance between them.</p>
      ) : (
        <div role="status" className="rw-measure__result">
          {out === null ? (
            <p className="rw-measure__hint">
              <Icon name="spinner" size={14} className="rw-spin" /> Measuring…
            </p>
          ) : "error" in out ? (
            <p className="rw-measure__error" data-testid="parts.measure.error">
              <DiagnosticText text={out.error} />
            </p>
          ) : (
            <dl className="rw-measure__list">
              {readings(out, units, mass).map((r) => (
                <div key={r.id + r.label} className="rw-measure__row" data-testid="parts.measure.row" data-reading={r.id}>
                  <dt>{r.label}</dt>
                  <dd><Phrases text={r.text} /></dd>
                </div>
              ))}
              {at !== undefined && (
                <div className="rw-measure__row" data-testid="parts.measure.row" data-reading="position">
                  <dt>Position</dt>
                  <dd>{pointText(at, units)}</dd>
                </div>
              )}
            </dl>
          )}
        </div>
      )}
      {!other && weighed && materials.length > 0 && (
        <label className="rw-measure__material">
          <span>Material</span>
          <span className="rw-select rw-select--native">
            <select data-testid="parts.measure.material" value={material?.name ?? ""} onChange={(e) => ui.weighAs(entry.id, e.currentTarget.value)}>
              {material === null && <option value="">Choose for the mass</option>}
              {materials.map((m) => (
                <option key={m.name} value={m.name}>
                  {m.name.replaceAll("_", " ")}
                </option>
              ))}
            </select>
            <Icon name="chevron-down" size={14} />
          </span>
        </label>
      )}
      {!other && picks.length === 0 && upgraded !== null && (
        <p className="rw-measure__hint" data-testid="parts.measure.upgrade">
          {upgraded}
        </p>
      )}
      {!other && picks.length === 0 && <p className="rw-measure__hint">Pick a face, an edge, a corner or a body for its own numbers; pick two for the distance and the angle between them.</p>}
    </section>
  );
}
