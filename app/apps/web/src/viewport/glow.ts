/**
 * The light a lit part gives what is next to it, at Night: a line of light
 * where its emitting faces are, as wide as the clear tube it shines through.
 * It falls off with the distance from that tube's wall, along the body as well
 * as down to the floor, and reaches a side that does not face it, as the light
 * a clear tube and the air scatter does. Set by eye, like all of Night
 * (`NIGHT.glow`), and cheap: one light a part, whatever it has of LEDs.
 */
import { emissive, float, normalWorld, positionWorld, uniform, vec3 } from "three/tsl";
import * as THREE from "three/webgpu";
import type { Emitter } from "./night.ts";
import { DEEPER, deepened } from "./presets.ts";
import type { AssemblyModel } from "./scene.ts";

/** Where the light is half as strong as at the wall, in widths of the lit body from it. */
export const GLOW_REACH = 0.75;
/** It falls off by the third power of the distance far away, so a pool of light on the floor has an end. */
const FALL = 1.5;
/** Brings (1 + u^2)^FALL to 2 at `GLOW_REACH`. */
const HALF = Math.sqrt(2 ** (1 / FALL) - 1);
/** Of what a side that faces the light gets, what one turned a quarter from it does. */
export const GLOW_WRAP = 0.5;
/** Lit parts with a light of their own; the strongest carry the light of the rest. */
export const GLOWS = 4;

export interface GlowLine {
  part: string;
  from: THREE.Vector3;
  to: THREE.Vector3;
  /** From the line to where the light comes out (m). Nearer to it is behind the faces that shine, and gets less. */
  radius: number;
  color: THREE.Color;
  /** Light given off, over the surface it comes out of. */
  strength: number;
}

/** What `glowAt` gives at `p` on a side facing `n`, as a share of the light at the wall. The shader's twin, for tests. */
export function glowShare(line: Pick<GlowLine, "from" | "to" | "radius">, p: THREE.Vector3, n: THREE.Vector3): number {
  const span = line.to.clone().sub(line.from);
  const length = span.length();
  const along = span.divideScalar(Math.max(length, 1e-6));
  const rel = p.clone().sub(line.from);
  const at = rel.dot(along);
  const ends = THREE.MathUtils.clamp(at, 0, length) - at;
  const off = rel.addScaledVector(along, -at);
  const s = off.length();
  const toward = along.clone().multiplyScalar(ends).addScaledVector(off, -Math.max(0, s - line.radius) / Math.max(s, 1e-6));
  const d = toward.length();
  const facing = GLOW_WRAP + (1 - GLOW_WRAP) * n.dot(toward.divideScalar(Math.max(d, 1e-6)));
  return (Math.max(0, facing) * Math.min(1, s / line.radius) ** 2) / (1 + ((HALF * d) / (2 * line.radius * GLOW_REACH)) ** 2) ** FALL;
}

class GlowLight extends THREE.Light {
  readonly from = uniform(new THREE.Vector3());
  readonly along = uniform(new THREE.Vector3(1, 0, 0));
  readonly length = uniform(0);
  readonly radius = uniform(0.01);
  /** Its colour times its intensity; black while it is off. */
  readonly floor = uniform(new THREE.Vector3());
}

class GlowLightNode extends THREE.AnalyticLightNode<GlowLight> {
  static get type(): string {
    return "GlowLightNode";
  }

  override setup(builder: THREE.NodeBuilder): undefined {
    const share = shareOf(this.light!, normalWorld);
    (builder.context as unknown as { irradiance: ReturnType<typeof vec3> }).irradiance.addAssign((this as unknown as { colorNode: ReturnType<typeof vec3> }).colorNode.mul(share));
    return undefined;
  }
}

/** `glowShare` where the shader is. */
function shareOf({ from, along, length, radius }: GlowLight, normal: typeof normalWorld) {
  const rel = positionWorld.sub(from);
  const at = rel.dot(along);
  const ends = at.clamp(0, length).sub(at);
  const off = rel.sub(along.mul(at));
  const s = off.length();
  const toward = along.mul(ends).sub(off.mul(s.sub(radius).max(0).div(s.max(1e-6))));
  const d = toward.length();
  const facing = normal.dot(toward.div(d.max(1e-6))).mul(1 - GLOW_WRAP).add(GLOW_WRAP).max(0);
  return facing.mul(s.div(radius).min(1).pow(2)).div(float(1).add(d.mul(HALF).div(radius.mul(2 * GLOW_REACH)).pow(2)).pow(FALL));
}

/** `deepened` where the shader is, for the glow in the air. */
export function deep(light: typeof emissive) {
  const top = light.r.max(light.g).max(light.b).max(1e-6);
  return light.div(top).max(0).pow(vec3(DEEPER)).mul(top);
}

/** One lit part: its lights, and what they shine through or into. */
interface Lit {
  part: string;
  lights: { mesh: THREE.Mesh; emitter: Emitter }[];
}

/** What the light of `emitter` meets on its way out: the clear parts it goes through, how far out the last of them is, and whether something stops it. */
function wayOut(model: AssemblyModel, part: string, at: THREE.Vector3, way: THREE.Vector3, axis: { at: THREE.Vector3; along: THREE.Vector3 }, ray: THREE.Raycaster): { through: string[]; radius: number; stopped: boolean } {
  const out = { through: [] as string[], radius: 0, stopped: false };
  // A little off the line: straight out from the middle of a round part runs along the seam between two of its triangles.
  const aside = new THREE.Vector3().crossVectors(way, axis.along);
  ray.set(at, way.clone().addScaledVector(axis.along, 0.013).addScaledVector(aside, 0.017).normalize());
  for (const hit of ray.intersectObjects(model.pickables(), false)) {
    const id = model.partOf(hit.object);
    if (id === null || id === part || (model.section && model.sectionPlane.distanceToPoint(hit.point) < 0)) continue;
    if (model.parts.get(id)?.look.clear !== true) return { ...out, stopped: true };
    if (!out.through.includes(id)) out.through.push(id);
    const rel = hit.point.clone().sub(axis.at);
    out.radius = Math.max(out.radius, rel.addScaledVector(axis.along, -rel.dot(axis.along)).length());
  }
  return out;
}

const around = (axis: THREE.Vector3): THREE.Vector3[] => {
  const u = new THREE.Vector3(0, 1, 0).cross(axis);
  if (u.lengthSq() < 1e-6) u.set(0, 0, 1);
  u.normalize();
  const v = new THREE.Vector3().crossVectors(axis, u);
  return [u, v, u.clone().negate(), v.clone().negate()];
};

/** The lit parts of `model` as lines of light, where they are now, and the clear parts with one in them. A light shut in by an opaque part is none. */
export function glowLines(model: AssemblyModel, lights: readonly { part: string; mesh: THREE.Mesh; emitter: Emitter }[]): { lines: GlowLine[]; through: Set<string> } {
  const parts = new Map<string, Lit>();
  for (const l of lights) {
    if (!model.isVisible(l.part)) continue;
    const known = parts.get(l.part) ?? { part: l.part, lights: [] };
    known.lights.push(l);
    parts.set(l.part, known);
  }
  const ray = new THREE.Raycaster();
  ray.layers.enableAll();
  const through = new Set<string>();
  const lines: GlowLine[] = [];
  for (const lit of parts.values()) {
    // The ends of every copy's faces, in the world.
    const ends = lit.lights.map(({ mesh, emitter: e }) => {
      const half = e.turn === null ? new THREE.Vector3() : new THREE.Vector3(e.width / 2, 0, 0).applyQuaternion(e.turn);
      return [half.clone().negate().add(e.at), half.add(e.at)].map((p) => p.applyMatrix4(mesh.matrixWorld)) as [THREE.Vector3, THREE.Vector3];
    });
    const [a, b] = ends.reduce((m, e) => (e[0].distanceTo(e[1]) > m[0].distanceTo(m[1]) ? e : m));
    const along = b.clone().sub(a);
    // A light with no length lies along the rocket.
    if (along.lengthSq() < 1e-12) along.set(1, 0, 0);
    along.normalize();
    const points = ends.flat();
    const at = points.reduce((sum, p) => sum.add(p), new THREE.Vector3()).divideScalar(points.length);
    const [lo, hi] = points.reduce<[number, number]>((s, p) => [Math.min(s[0], p.clone().sub(at).dot(along)), Math.max(s[1], p.clone().sub(at).dot(along))], [Infinity, -Infinity]);
    let radius = Math.max(0.002, ...points.map((p) => p.clone().sub(at).cross(along).length()));
    let power = 0;
    const color = new THREE.Color(0, 0, 0);
    for (const { mesh, emitter: e } of lit.lights) {
      const scale = mesh.matrixWorld.getMaxScaleOnAxis();
      const from = e.at.clone().applyMatrix4(mesh.matrixWorld);
      const ways = e.turn === null ? around(along) : [new THREE.Vector3(0, 0, -1).applyQuaternion(e.turn).transformDirection(mesh.matrixWorld)];
      const met = ways.map((way) => wayOut(model, lit.part, from, way, { at, along }, ray));
      for (const m of met) {
        if (m.stopped) continue;
        radius = Math.max(radius, m.radius);
        m.through.forEach((id) => through.add(id));
      }
      const own = (e.power * scale * scale * met.filter((m) => !m.stopped).length) / met.length;
      power += own;
      const c = deepened(e.color);
      color.add(c.multiplyScalar(own));
    }
    if (!(power > 0)) continue;
    const surface = 2 * Math.PI * radius * (hi - lo + 2 * radius);
    lines.push({ part: lit.part, from: at.clone().addScaledVector(along, lo), to: at.clone().addScaledVector(along, hi), radius, color: color.multiplyScalar(1 / power), strength: power / surface });
  }
  lines.sort((p, q) => q.strength - p.strength);
  const kept = lines.slice(0, GLOWS);
  const sum = (l: readonly GlowLine[]) => l.reduce((s, x) => s + x.strength, 0);
  const share = kept.length > 0 ? sum(lines) / sum(kept) : 1;
  return { lines: kept.map((l) => ({ ...l, strength: l.strength * share })), through };
}

/** The lines of light of the model on screen, as lights of the scene. */
export class Glow {
  private readonly lights: GlowLight[];

  constructor(renderer: THREE.WebGPURenderer, scene: THREE.Scene) {
    const { library } = renderer as unknown as { library: { getLightNodeClass(l: unknown): unknown; addLight(node: unknown, light: unknown): void } };
    if (library.getLightNodeClass(GlowLight) === null) library.addLight(GlowLightNode, GlowLight);
    this.lights = Array.from({ length: GLOWS }, () => new GlowLight());
    for (const l of this.lights) {
      l.name = "rw-glow";
      l.visible = false;
      scene.add(l);
    }
  }

  /** The light of the lines on the floor here, `fall` times as soon at an end as on the rocket. */
  onFloor(fall: number) {
    const up = vec3(0, 1, 0) as unknown as typeof normalWorld;
    return this.lights.map((l) => l.floor.mul(shareOf(l, up).pow(fall))).reduce((sum, l) => sum.add(l) as typeof sum);
  }

  set(lines: readonly GlowLine[], gain: number): void {
    for (const [i, light] of this.lights.entries()) {
      const line = lines[i];
      light.visible = line !== undefined;
      light.floor.value.setScalar(0);
      if (line === undefined) continue;
      light.intensity = gain * line.strength;
      light.color.copy(line.color);
      light.floor.value.set(line.color.r, line.color.g, line.color.b).multiplyScalar(light.intensity);
      light.from.value.copy(line.from);
      const span = line.to.clone().sub(line.from);
      light.length.value = span.length();
      if (span.lengthSq() > 0) light.along.value.copy(span.normalize());
      light.radius.value = line.radius;
    }
  }

  dispose(): void {
    for (const l of this.lights) {
      l.removeFromParent();
      l.dispose();
    }
  }
}
