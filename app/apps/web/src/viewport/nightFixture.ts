/** A rocket with lit strips in it, for the tests of the Night look. */
import * as THREE from "three/webgpu";
import { PRESET_LOOKS, type PbrLook } from "./materials.ts";
import { RW_LOOKS } from "./placed-parts.ts";
import { AssemblyModel } from "./scene.ts";

export const plain = PRESET_LOOKS.composite_white;
export const glow: PbrLook = { ...plain, emission: "#ffcc88", emissionStrength: 3 };
export const PANES = 16;
const MM = 0.001;

/** A strip 265 mm long along x, 10 mm wide, facing +z at 0.3: a back, and `PANES` lit panes 4 mm square. */
export function stripGeometry(): THREE.BufferGeometry {
  const p: number[] = [];
  const quad = (x0: number, x1: number, y0: number, y1: number, z: number, up: boolean) => {
    const c = [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]];
    for (const i of up ? [0, 1, 2, 0, 2, 3] : [0, 2, 1, 0, 3, 2]) p.push(...c[i]!);
  };
  quad(0, 265, -5, 5, 0, false);
  for (let i = 0; i < PANES; i++) quad(6 + 16.6 * i, 10 + 16.6 * i, -2, 2, 0.3, true);
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.BufferAttribute(new Float32Array(p), 3));
  g.computeVertexNormals();
  g.addGroup(0, 6, 0);
  g.addGroup(6, 6 * PANES, 1);
  return g;
}

/** A rocket with `copies` of the strip round its axis, 16 mm out, and the tube they are in. */
export function rocket(copies = 4, looks: PbrLook[] = [plain, glow], tubePreset: keyof typeof PRESET_LOOKS = "composite_white"): AssemblyModel {
  const scene = new THREE.Group();
  const strip = new THREE.Group();
  strip.name = "strip";
  strip.userData["rw_type"] = "part";
  const mesh = new THREE.Mesh(stripGeometry());
  mesh.userData[RW_LOOKS] = looks;
  for (let i = 0; i < copies; i++) {
    const copy = new THREE.Group();
    copy.matrixAutoUpdate = false;
    copy.matrix.makeRotationX((2 * Math.PI * i) / copies).multiply(new THREE.Matrix4().makeTranslation(0.2, 0, 0.016)).scale(new THREE.Vector3(MM, MM, MM));
    copy.add(i === 0 ? mesh : mesh.clone());
    strip.add(copy);
  }
  const tube = new THREE.Group();
  tube.name = "tube";
  tube.userData["rw_type"] = "body_tube";
  tube.add(new THREE.Mesh(new THREE.CylinderGeometry(0.033, 0.033, 0.3).rotateZ(Math.PI / 2).translate(0.35, 0, 0)));
  scene.add(tube, strip);
  const bay = new THREE.Group();
  bay.name = "bay";
  bay.userData["rw_type"] = "body_tube";
  bay.add(new THREE.Mesh(new THREE.CylinderGeometry(0.033, 0.033, 0.9).rotateZ(Math.PI / 2).translate(0.95, 0, 0)));
  scene.add(bay);
  return new AssemblyModel(scene, { tube: { appearance: { preset: tubePreset } } } as never);
}
