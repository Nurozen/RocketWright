/**
 * A part on a face that nobody has measured yet. Where a named face of a
 * component is stands in the part lock, and the preview core only reads that:
 * it leaves the part where its attachment alone would put it. The session's
 * list of faces has the frame, so the picture is made right here, by the rule
 * of `mount` in `rw-model` (`parts/mount.rs`): change the two together. The
 * numbers are the session's own, from the dry run, which does measure.
 */
import type { EvaluatedModel, schema } from "@rw/contracts";
import * as THREE from "three/webgpu";
import type { DeepReadonly } from "../../state/index.ts";
import { parseLiteral } from "../../ui/fields/units.ts";
import { framesOf } from "../../viewport/mates.ts";
import { placedPart, type EvalComponent } from "../../viewport/part-shapes.ts";
import { copyMatrices } from "../../viewport/placed-parts.ts";
import type { Placement } from "./placement.ts";

/** Parts whose mount waits for something, by id. */
export const waitingMounts = (m: DeepReadonly<EvaluatedModel> | null): string[] => (m?.components ?? []).filter((c) => c.shape.type === "part" && c.shape.mount?.status === "pending").map((c) => c.id);

const first = (c: EvalComponent): THREE.Matrix4 | null => {
  const part = placedPart(c);
  return part?.solid == null ? null : copyMatrices(c, part, part.solid)[0]!;
};

/** `c` with its first copy at `at`; the others follow as they are. */
function movedTo(c: EvalComponent, at: THREE.Matrix4, spun: boolean): EvalComponent {
  const part = placedPart(c)!;
  const i = c.instances[0] ?? { roll: 0, offset: [0, 0, 0] as const };
  const held = new THREE.Matrix4().makeTranslation(i.offset[0], i.offset[1], i.offset[2]).multiply(new THREE.Matrix4().makeRotationX(i.roll + (spun ? c.roll : 0)));
  const pose = held.invert().multiply(at);
  const box = new THREE.Box3(new THREE.Vector3(...part.solid!.min), new THREE.Vector3(...part.solid!.max)).applyMatrix4(pose);
  const e = pose.elements;
  const row = (k: number): [number, number, number] => [e[k]!, e[4 + k]!, e[8 + k]!];
  const mount = { on: "", at: "", ...part.mount, status: "current", pose: { turn: [row(0), row(1), row(2)], at: [e[12]!, e[13]!, e[14]!] } } as schema.EvalMount;
  return { ...c, radial: 0, x_fore: box.min.x, x_aft: box.max.x, shape: { ...part, type: "part", mount } as EvalComponent["shape"] };
}

/**
 * `drawn` with `id` placed as `p` says on the face whose frame is `face`, what
 * is mounted on it taken along from where it is in `saved`, and the stations of
 * the rest as the session has them (`changed`, from the dry run). Unchanged
 * where the part has no shape or a size of `p` is an expression.
 */
export function placedOnFace(drawn: EvaluatedModel, saved: EvaluatedModel | null, id: string, p: Placement, face: THREE.Matrix4, changed: DeepReadonly<schema.CheckDelta["changed"]> = {}): EvaluatedModel {
  const c = drawn.components.find((o) => o.id === id);
  const now = c === undefined ? null : first(c);
  const own = c === undefined ? undefined : framesOf(c).find((f) => f.frame === p.frame);
  const sizes = [p.x, p.y, p.z, p.turn].map((v) => (v === "" ? 0 : parseLiteral(v)));
  if (now === null || own === undefined || sizes.some((v) => v === null)) return drawn;
  const [x, y, z, turn] = sizes as [number, number, number, number];
  const at = face.clone().multiply(new THREE.Matrix4().makeTranslation(x, y, z)).multiply(new THREE.Matrix4().makeRotationZ(turn));
  if (p.flip) at.multiply(new THREE.Matrix4().makeRotationX(Math.PI));
  at.multiply(now.invert().multiply(own.at).invert());

  const moved = new Map<string, EvalComponent>([[id, movedTo(c!, at, false)]]);
  const was = (of: string) => saved?.components.find((o) => o.id === of);
  for (let grew = true; grew; ) {
    grew = false;
    for (const o of drawn.components) {
      const on = placedPart(o)?.mount;
      const to = on == null || on.status !== "pending" || moved.has(o.id) ? undefined : moved.get(on.on);
      const [mine, its] = [was(o.id), to === undefined ? undefined : was(to.id)].map((s) => (s === undefined ? null : first(s)));
      if (to === undefined || mine == null || its == null) continue;
      moved.set(o.id, movedTo(o, first(to)!.multiply(its.invert()).multiply(mine), true));
      grew = true;
    }
  }
  const station = (o: EvalComponent, end: "x_fore" | "x_aft"): number => {
    const told = changed[`dims.components.${o.id}.${end}`]?.[1];
    return typeof told === "number" ? told : o[end];
  };
  return { ...drawn, components: drawn.components.map((o) => moved.get(o.id) ?? { ...o, x_fore: station(o, "x_fore"), x_aft: station(o, "x_aft") }) };
}
