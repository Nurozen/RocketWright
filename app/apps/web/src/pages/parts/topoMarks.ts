/**
 * The colour laid over what is hovered, picked, or made by the chosen
 * feature or by the agent since the person last changed the part. Faces are filled again from the body's own triangles, edges are
 * drawn as wide lines; corners are the page's dots (`PartOverlay`), because a
 * dot keeps its size at any zoom.
 */
import type { PartMeshFile } from "@rw/contracts";
import { LineSegments2 } from "three/addons/lines/webgpu/LineSegments2.js";
import { LineSegmentsGeometry } from "three/addons/lines/LineSegmentsGeometry.js";
import { attribute, color, float, mix, normalView, smoothstep, vec3 } from "three/tsl";
import * as THREE from "three/webgpu";
import type { Topo } from "../../viewport/topo.ts";

export type MarkRole = "agent" | "yours" | "made" | "would" | "away" | "pick" | "hover";

interface Look {
  color: number;
  opacity: number;
  ghost: number;
  width: number;
  order: number;
  /** Curved faces are shaded by how they turn from the light, so that a narrow round reads as one and not as a painted stripe. A flat one has the plain colour. */
  round?: boolean;
  /** The edges' own colour: between the shades of the faces they lie on. */
  edge?: number;
}

const LOOK: Record<MarkRole, Look> = {
  agent: { color: 0x5fb8ae, opacity: 0.38, ghost: 0, width: 2.5, order: 0 },
  // What the person changed under the agent's hands: its edges, and what is small is ringed by the page (`PartPicking`).
  yours: { color: 0xe0a23c, opacity: 0.5, ghost: 0, width: 3, order: 1 },
  made: { color: 0x3f9f96, opacity: 0.72, ghost: 0, width: 2.5, order: 1, round: true },
  // What would build in place of what was typed. The bright green of a thing being made: amber is the message's, and
  // that of what the person changed.
  would: { color: 0x4fd8cc, opacity: 0.96, ghost: 0, width: 2.5, order: 1, round: true, edge: 0x2fa89c },
  // The edges of a narrow thing that is turned from the eye, of which little else is to be seen.
  away: { color: 0x4fd8cc, opacity: 0.96, ghost: 0, width: 5.5, order: 2 },
  pick: { color: 0x2fa69b, opacity: 0.82, ghost: 0.16, width: 4, order: 2 },
  hover: { color: 0x7fe0d6, opacity: 0.62, ghost: 0.22, width: 4, order: 3 },
};
const ROLES = Object.keys(LOOK) as MarkRole[];

/** Where the light of a shaded face stands: over the eye's shoulder, so that it goes with the view. */
const LAMP = [0, 0.56, 0.83] as const;

/**
 * The colour of a shaded face: deep where it turns from the lamp, with a pale
 * line where it meets it. The scene's own light is soft, and on a round of a
 * few pixels it shows nothing.
 */
function turned(hex: number): THREE.MeshBasicNodeMaterial["colorNode"] {
  const base = color(hex);
  const facing = normalView.dot(vec3(...LAMP));
  const lit = mix(base.mul(0.42), base, smoothstep(float(0.25), float(0.85), facing));
  return mix(base, mix(lit, color(0xffffff), smoothstep(float(0.9), float(0.985), facing).mul(0.75)), attribute<"float">("bent", "float"));
}

/** Its corners do not all face one way. */
function isBent({ normals, triangles }: PartMeshFile, { firstTriangle, triangleCount }: { firstTriangle: number; triangleCount: number }): boolean {
  const n = (i: number, k: number): number => normals[3 * triangles[i]! + k]!;
  const first = 3 * firstTriangle;
  for (let i = first + 1; i < first + 3 * triangleCount; i++) if (n(i, 0) * n(first, 0) + n(i, 1) * n(first, 1) + n(i, 2) * n(first, 2) < 0.9999) return true;
  return false;
}

export interface TopoMarks {
  /** Clipped with the part. Lies beside the bodies, not among them, so it is never framed. */
  readonly group: THREE.ClippingGroup;
  set(role: MarkRole, what: readonly Topo[]): void;
  dispose(): void;
}

export function buildTopoMarks(bodies: readonly { body: string; mesh: PartMeshFile }[]): TopoMarks {
  const group = new THREE.ClippingGroup();
  group.enabled = false;
  const materials = ROLES.map((role) => {
    const { color: hue, opacity, ghost, width, round, edge = hue } = LOOK[role];
    const base = { color: hue, transparent: true, depthWrite: false };
    const face = new THREE.MeshBasicNodeMaterial({ ...base, opacity, polygonOffset: true, polygonOffsetFactor: -1, polygonOffsetUnits: -1 });
    if (round === true) face.colorNode = turned(hue);
    return {
      role,
      face,
      // What is behind the part shows through it, faintly: a hidden thing can be picked too.
      faceBehind: ghost === 0 ? null : new THREE.MeshBasicMaterial({ ...base, opacity: ghost, depthTest: false, side: THREE.DoubleSide }),
      // Nearer than the faces, or a shaded one shows through half of its width.
      line: new THREE.Line2NodeMaterial({ ...base, color: edge, opacity: 1, linewidth: width, polygonOffset: true, polygonOffsetFactor: -2, polygonOffsetUnits: -8 }),
      lineBehind: ghost === 0 ? null : new THREE.Line2NodeMaterial({ ...base, opacity: ghost * 2, linewidth: width, depthTest: false }),
    };
  });
  const drawn = new Map<MarkRole, { objects: THREE.Object3D[]; geometries: THREE.BufferGeometry[] }>();

  const clear = (role: MarkRole): void => {
    const d = drawn.get(role);
    if (d === undefined) return;
    group.remove(...d.objects);
    for (const g of d.geometries) g.dispose();
    drawn.delete(role);
  };

  return {
    group,
    set(role, what) {
      clear(role);
      if (what.length === 0) return;
      const m = materials.find((x) => x.role === role)!;
      const objects: THREE.Object3D[] = [];
      const geometries: THREE.BufferGeometry[] = [];
      const add = (o: THREE.Object3D, order: number): void => {
        o.renderOrder = order;
        o.frustumCulled = false;
        objects.push(o);
      };
      for (const { body: name, mesh } of bodies) {
        const corners: number[] = [];
        const turns: number[] = [];
        const bent: number[] = [];
        const lines: number[] = [];
        for (const t of what) {
          if (t.body !== name) continue;
          if (t.kind === "edge") {
            const p = mesh.edges[t.index]?.points ?? [];
            for (let i = 3; i < p.length; i += 3) for (let k = i - 3; k < i + 3; k++) lines.push(p[k]!);
          } else if (t.kind !== "vertex") {
            const f = t.kind === "body" ? { firstTriangle: 0, triangleCount: mesh.triangles.length / 3 } : mesh.faces[t.index];
            if (f === undefined) continue;
            const curved = isBent(mesh, f) ? 1 : 0;
            for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++) {
              bent.push(curved);
              for (let k = 0; k < 3; k++) {
                corners.push(mesh.positions[3 * mesh.triangles[i]! + k]!);
                turns.push(mesh.normals[3 * mesh.triangles[i]! + k]!);
              }
            }
          }
        }
        if (corners.length > 0) {
          // Its own copy: disposing a geometry takes its buffers from any other that shares them.
          const g = new THREE.BufferGeometry();
          g.setAttribute("position", new THREE.Float32BufferAttribute(corners, 3));
          g.setAttribute("normal", new THREE.Float32BufferAttribute(turns, 3));
          g.setAttribute("bent", new THREE.Float32BufferAttribute(bent, 1));
          geometries.push(g);
          add(new THREE.Mesh(g, m.face), LOOK[role].order);
          if (m.faceBehind !== null) add(new THREE.Mesh(g, m.faceBehind), 10 + LOOK[role].order);
        }
        if (lines.length > 0) {
          const g = new LineSegmentsGeometry();
          g.setPositions(lines);
          geometries.push(g);
          add(new LineSegments2(g, m.line), 20 + LOOK[role].order);
          if (m.lineBehind !== null) add(new LineSegments2(g, m.lineBehind), 10 + LOOK[role].order);
        }
      }
      if (objects.length === 0) return;
      group.add(...objects);
      drawn.set(role, { objects, geometries });
    },
    dispose() {
      for (const role of ROLES) clear(role);
      for (const m of materials) for (const x of [m.face, m.faceBehind, m.line, m.lineBehind]) x?.dispose();
    },
  };
}
