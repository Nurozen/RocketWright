/**
 * M3.1: appearance looks (`materials.ts`) -> `MeshPhysicalNodeMaterial`.
 * One factory for the rw-geom base meshes (`scene.ts`) and the detail
 * meshes (`detail/looks.ts`), so a preset reads the same on both.
 *
 * - Clear parts use raster transmission, never blending (RL1 verdict). They
 *   are thin shells, so the material IOR is 1 (`THIN_WALL_IOR`): three scales
 *   the transmission blur and the refraction offset with the IOR, which
 *   smeared the chute and hid the bay rods at 1.585. The clear coat keeps
 *   the glass reflections (its Fresnel is fixed). In a
 *   nested clear stack every layer transmits and the outer layers do not
 *   write depth (`clearLayer: "outer"`), so the inner layer still draws.
 * - Brushed metal uses anisotropy across the circumferential lathe marks
 *   (highlights stretch along the part: `ANISOTROPY_ROTATION`).
 *   Base meshes have no UVs, so `ensureTangents` writes a tangent attribute
 *   around body +X (the mesh-local axis of every rw-geom and detail mesh).
 *
 * Visual tier only (I13): nothing here feeds mass or aero.
 */
import { float, materialEmissive, mix, normalLocal, normalView, output, positionViewDirection, uniform, vec4 } from "three/tsl";
import * as THREE from "three/webgpu";
import { ownGlassTargets } from "../render/glassTargets.ts";
import type { PbrLook } from "./materials.ts";

export interface PhysicalOptions {
  side?: THREE.Side;
  /** Nested clear layers: `outer` skips the depth write (RL1 glass-in-glass rule). Default `outer`. */
  clearLayer?: "outer" | "inner";
  /** Wall thickness for transmission attenuation (m). */
  thickness?: number;
}

/** Anisotropy direction relative to the circumferential tangent: across the lathe marks (BC5). */
export const ANISOTROPY_ROTATION = Math.PI / 2;

/** Material IOR of transmissive (thin-shell) parts. */
export const THIN_WALL_IOR = 1.0;

/**
 * What a clear part gives off of its own while the rocket is cut: with half of
 * its wall gone and the dark view behind it there is nothing left to reflect,
 * and the tube reads as a black hole. More where the wall turns away from the
 * viewer, as light runs along the edge of a real one.
 */
const CUT_GLASS = { color: [0.62, 0.86, 0.92], face: 0.03, edge: 0.4, falloff: 3 } as const;

/**
 * With a light in it a clear tube is as clear as before: its light is a thin
 * line where the wall turns away. Its ends have none: they are ring faces a
 * fraction of a pixel wide against the next part, and drew a row of dots there.
 */
const LIT_GLASS = { face: 0.004, edge: 0.7, falloff: 6, ends: 0 } as const;

/** A window's light along a clear wall, on both its sides, where it is turned this much toward the eye: without one a wall with nothing behind it is only dark. */
const SHEEN = { at: 0.5, wide: 0.075, strength: 0.2 } as const;

interface Edges {
  share: { value: number };
  color: { value: THREE.Vector3 };
  face: { value: number };
  edge: { value: number };
  falloff: { value: number };
  ends: { value: number };
  sheen: { value: number };
}

/** Lights the edges of every clear surface under `root` at `share` of what a cut rocket's are; 0 stops it. In `color`, that of a light in it, or else in daylight. */
export function lightEdges(root: THREE.Object3D, share: number, color?: THREE.Color): void {
  root.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    for (const m of (Array.isArray(o.material) ? o.material : [o.material]) as THREE.Material[]) {
      const edges = m.userData["rwEdges"] as Edges | undefined;
      if (edges === undefined) continue;
      edges.share.value = share;
      const glass = color === undefined ? CUT_GLASS : LIT_GLASS;
      for (const k of ["face", "edge", "falloff"] as const) edges[k].value = glass[k];
      edges.ends.value = color === undefined ? 1 : LIT_GLASS.ends;
      edges.color.value.set(...(color === undefined ? CUT_GLASS.color : ([color.r, color.g, color.b] as const)));
    }
  });
}

/** The bore of a tube is lined in the colour of its paper; with a part being placed, in a dark one. */
export const LINER = "tube-liner";
const LINER_QUIET = "#6f6a63";

/**
 * While a part is placed in a cut rocket, what is round it is there to say where
 * it goes: the bores of the other tubes are dark, and a clear tube has a sheen,
 * so it is seen to be there and to be clear.
 */
export function placingLight(root: THREE.Object3D, on: boolean): void {
  root.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    for (const m of (Array.isArray(o.material) ? o.material : [o.material]) as THREE.MeshPhysicalNodeMaterial[]) {
      const edges = m.userData["rwEdges"] as Edges | undefined;
      if (edges !== undefined) edges.sheen.value = on ? SHEEN.strength : 0;
      if (o.name !== LINER) continue;
      m.userData["rwPaper"] ??= m.color.clone();
      m.color.copy(on ? new THREE.Color(LINER_QUIET) : (m.userData["rwPaper"] as THREE.Color));
    }
  });
}

/** How much deeper: 1 leaves the colour as it is. */
export const DEEPER = 5;

/**
 * The colour of a light where there is no other to see by. A warm white lamp is
 * all but white beside daylight, and grey on what it lights dimly; in the dark
 * its warmth is what is seen of it. White stays white and red red.
 */
export function deepened(c: THREE.Color): THREE.Color {
  const top = Math.max(c.r, c.g, c.b);
  const at = (x: number) => (top > 0 ? top * (x / top) ** DEEPER : 0);
  return new THREE.Color().setRGB(at(c.r), at(c.g), at(c.b), THREE.LinearSRGBColorSpace);
}

/** Lightness at most of the colour a lamp is shown by. */
const LAMP_LIGHTNESS = 0.68;

/** The colour of a light, deep enough to be told from white: warm white is amber, red stays red. */
export function lampColor(emission: string): THREE.Color {
  const c = new THREE.Color(emission);
  const { h, s, l } = c.getHSL({ h: 0, s: 0, l: 0 }, THREE.SRGBColorSpace);
  return c.setHSL(h, s, Math.min(l, LAMP_LIGHTNESS), THREE.SRGBColorSpace);
}

/** The physical node material for one look. */
export function physicalMaterial(look: PbrLook, opts: PhysicalOptions = {}): THREE.MeshPhysicalNodeMaterial {
  const m = new THREE.MeshPhysicalNodeMaterial({
    color: new THREE.Color(look.color),
    metalness: look.metalness,
    roughness: look.roughness,
    clearcoat: look.clearcoat,
    clearcoatRoughness: look.clearcoatRoughness,
    ior: look.ior,
    // Section cuts and clear parts show inner walls.
    side: opts.side ?? THREE.DoubleSide,
  });
  applyLook(m, look, opts);
  return m;
}

/** Re-applies a look's parameters to an existing material (compare marks restore through this). */
export function applyLook(m: THREE.MeshPhysicalNodeMaterial, look: PbrLook, opts: PhysicalOptions = {}): void {
  m.color.set(look.color);
  m.metalness = look.metalness;
  m.roughness = look.roughness;
  m.clearcoat = look.clearcoat;
  m.clearcoatRoughness = look.clearcoatRoughness;
  m.ior = look.ior;
  m.specularIntensity = look.specularIntensity;
  m.anisotropy = look.anisotropy;
  // Turned metal: the tangent runs round the circumference (`ensureTangents`); a quarter turn
  // stretches highlights across the lathe marks, along the part (a bright streak, not a lit half).
  if (look.anisotropy > 0) m.anisotropyRotation = ANISOTROPY_ROTATION;
  m.sheen = look.sheen;
  if (look.sheen > 0) {
    m.sheenColor = new THREE.Color(look.color).lerp(new THREE.Color("#ffffff"), 0.35);
    m.sheenRoughness = 0.55;
  }
  m.emissive.set(look.emission ?? "#000000");
  m.emissiveIntensity = look.emission !== undefined ? (look.emissionStrength ?? 1) : 0;
  m.transmission = look.transmission;
  if (look.transmission > 0) {
    ownGlassTargets();
    m.ior = THIN_WALL_IOR;
    m.thickness = opts.thickness ?? 0.0016;
    m.attenuationColor = new THREE.Color(look.color);
    m.attenuationDistance = 0.6;
    m.transparent = false;
    m.opacity = 1;
    m.depthWrite = (opts.clearLayer ?? "outer") === "inner";
    m.userData["rwClear"] = true;
    if (m.userData["rwEdges"] === undefined) {
      const share = uniform(0);
      const color = uniform(new THREE.Vector3(...CUT_GLASS.color));
      const [face, edge, falloff, ends, sheen] = [uniform(CUT_GLASS.face as number), uniform(CUT_GLASS.edge as number), uniform(CUT_GLASS.falloff as number), uniform(1), uniform(0)];
      m.userData["rwEdges"] = { share, color, face, edge, falloff, ends, sheen } satisfies Edges;
      const facing = normalView.dot(positionViewDirection).abs();
      const turned = facing.oneMinus().pow(falloff);
      const off = facing.sub(SHEEN.at).div(SHEEN.wide);
      const window = off.mul(off).negate().exp();
      // A tube lies along its own x.
      const wall = mix(float(1).sub(normalLocal.x.abs()), float(1), ends);
      m.emissiveNode = materialEmissive.add(color.mul(turned.mul(edge).add(face).add(window.mul(sheen))).mul(wall).mul(share));
      // With nothing behind it glass covers next to nothing of the page's backdrop, and its own light shows as little.
      m.outputNode = vec4(output.rgb, output.a.max(window.mul(sheen.greaterThan(0).select(0.8, 0))));
    }
    m.userData["rwDepthWrite"] = m.depthWrite;
  } else {
    m.transparent = look.opacity < 1;
    m.opacity = look.opacity;
    m.depthWrite = look.opacity >= 1;
  }
  m.needsUpdate = true;
}

/** Whether a material samples a tangent frame (anisotropy) and so needs `ensureTangents`. */
export function needsTangents(material: THREE.Material | THREE.Material[]): boolean {
  const list = Array.isArray(material) ? material : [material];
  return list.some((m) => (m as THREE.MeshPhysicalNodeMaterial).anisotropy > 0);
}

/**
 * Writes a `tangent` attribute (vec4, w = 1): the circumferential direction
 * about mesh-local +X, so brushed metal streaks run around revolved parts.
 * Points on the axis get the tangent of a nearby direction orthogonal to the
 * normal. Keeps an existing tangent attribute.
 */
export function ensureTangents(geometry: THREE.BufferGeometry): void {
  if (geometry.getAttribute("tangent")) return;
  const pos = geometry.getAttribute("position");
  if (!pos) return;
  const nrm = geometry.getAttribute("normal");
  const out = new Float32Array(pos.count * 4);
  const t = new THREE.Vector3();
  const n = new THREE.Vector3();
  for (let i = 0; i < pos.count; i++) {
    const y = pos.getY(i);
    const z = pos.getZ(i);
    const r = Math.hypot(y, z);
    if (r > 1e-7) t.set(0, -z / r, y / r);
    else t.set(0, 1, 0);
    if (nrm) {
      // Gram-Schmidt against the normal: flat end faces and fins still get a valid frame.
      n.fromBufferAttribute(nrm, i);
      t.addScaledVector(n, -t.dot(n));
      if (t.lengthSq() < 1e-10) t.set(1, 0, 0).addScaledVector(n, -n.x);
      t.normalize();
    }
    out[i * 4] = t.x;
    out[i * 4 + 1] = t.y;
    out[i * 4 + 2] = t.z;
    out[i * 4 + 3] = 1;
  }
  geometry.setAttribute("tangent", new THREE.BufferAttribute(out, 4));
}
