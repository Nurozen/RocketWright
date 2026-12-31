/** The selection outline of a custom part in the profile: the box its solid fills, turned as the part is, one for each copy. */
import { Vector3 } from "three/webgpu";
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../state/types.ts";
import { copyMatrices } from "../../viewport/placed-parts.ts";
import { placedPart, type EvalComponent } from "../../viewport/part-shapes.ts";
import { hull, projectBody, toScreen, type Frame, type ProfileView } from "./profile-geometry.ts";

/** Screen polygons (px); none for a part that is not built, whose size the model does not know. */
export function partOutlines(component: DeepReadonly<schema.EvalComponent>, frame: Frame, view: ProfileView): [number, number][][] {
  const c = component as EvalComponent;
  const placed = placedPart(c);
  const solid = placed?.solid ?? null;
  if (placed === null || solid === null) return [];
  const { min, max } = solid;
  const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => new Vector3(i & 1 ? max[0] : min[0], i & 2 ? max[1] : min[1], i & 4 ? max[2] : min[2]));
  return copyMatrices(c, placed, solid).map((m) =>
    hull(
      corners.map((p) => {
        const { x, y, z } = p.clone().applyMatrix4(m);
        const [h, v] = projectBody([x, y, z], view);
        return toScreen(frame, h, v);
      }),
    ),
  );
}
