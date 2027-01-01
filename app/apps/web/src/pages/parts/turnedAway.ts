/** Which of some faces have their back to the eye, or nearly, and the edges round them. Pure, in the part's millimetres. */
import type { PartMeshFile } from "@rw/contracts";
import type { Topo } from "../../viewport/topo.ts";
import type { PickCamera } from "../../viewport/topoPick.ts";

/** A face seen flatter than this, as the cosine of the angle to the eye, shows as a line. */
const FLAT = 0.3;
/** An edge is on a face when its points are corners of the face's triangles, to this much (mm). */
const ON = 1e-3;

export function edgesTurnedAway(bodies: readonly { body: string; mesh: PartMeshFile }[], faces: readonly Topo[], { eye, way }: Pick<PickCamera, "eye" | "way">): Topo[] {
  return bodies.flatMap(({ body, mesh }) => {
    const near = (x: number, y: number, z: number): string => [x, y, z].map((v) => Math.round(v / ON)).join();
    const on = faces.flatMap((t) => {
      const f = t.body === body && t.kind === "face" ? mesh.faces[t.index] : undefined;
      if (f === undefined) return [];
      const corners = new Set(mesh.triangles.subarray(3 * f.firstTriangle, 3 * (f.firstTriangle + f.triangleCount)));
      let [facing, n] = [0, 0];
      const at = new Set<string>();
      for (const i of corners) {
        const [x, y, z] = [mesh.positions[3 * i]!, mesh.positions[3 * i + 1]!, mesh.positions[3 * i + 2]!];
        const to = way === undefined ? [eye.x - x, eye.y - y, eye.z - z] : [-way.x, -way.y, -way.z];
        facing += (mesh.normals[3 * i]! * to[0]! + mesh.normals[3 * i + 1]! * to[1]! + mesh.normals[3 * i + 2]! * to[2]!) / (Math.hypot(...to) || 1);
        n++;
        at.add(near(x, y, z));
      }
      return n > 0 && facing / n < FLAT ? [at] : [];
    });
    if (on.length === 0) return [];
    return mesh.edges.flatMap((e, index): Topo[] => {
      const ends = [0, e.points.length - 3].map((i) => near(e.points[i]!, e.points[i + 1]!, e.points[i + 2]!));
      return on.some((at) => ends.every((p) => at.has(p))) ? [{ kind: "edge", body, index, name: e.name }] : [];
    });
  });
}
