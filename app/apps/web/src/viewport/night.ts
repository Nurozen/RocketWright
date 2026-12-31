/**
 * The Night look: the same rocket in the dark, lit by the parts that give off
 * light. It is a picture and not a brightness calculation: how much light falls
 * on a surface is set by eye (`NIGHT.spill`).
 *
 * It is a pipeline of its own beside the studio's, over the same scene. What
 * the two share (the light rig, the environment, the materials' emission) is
 * set as a view changes look, so the studio renders what it did without this.
 *
 * - Each copy of a part that emits gets one area light over its emitting faces
 *   (`emittersOf`), so a strip of sixteen LEDs costs one light. It is for what is
 *   close in front of the faces. No light casts a shadow, so one passes through
 *   walls: an area light shines one way only, which keeps a strip from lighting
 *   what is behind it.
 * - What is next to a lit part is lit by the part as a whole (`glow.ts`): a strip
 *   in a clear tube shines past the parts before and behind it, and only the
 *   tube's own glow, and the air's, reaches their sides.
 * - The glow comes from emission alone, never from a bright highlight, and is
 *   drawn from a pass of its own: a clear part is drawn over what is inside it, so
 *   in the pass that draws the scene the LEDs behind it are gone from any second
 *   target. Clear parts are not in the glow's pass, and opaque ones hide what is
 *   behind them.
 */
import { RectAreaLightTexturesLib } from "three/addons/lights/RectAreaLightTexturesLib.js";
import { bloom } from "three/addons/tsl/display/BloomNode.js";
import { outline } from "three/addons/tsl/display/OutlineNode.js";
import { emissive, float, interleavedGradientNoise, mix, mrt, pass, positionWorld, screenCoordinate, screenUV, smoothstep, texture, uniform, vec4 } from "three/tsl";
import * as THREE from "three/webgpu";
import { crispOutline } from "./lighting.ts";
import { deep, Glow, glowLines } from "./glow.ts";
import { NIGHT_BACKDROP } from "./look.ts";
import { SELECTION_TEAL, type PbrLook } from "./materials.ts";
import { deepened, lightEdges } from "./presets.ts";
import type { AssemblyModel } from "./scene.ts";

export const NIGHT = {
  /** What is left of the studio's light: enough to read the body and the fins. */
  environment: 0.12,
  glass: 0.05,
  hemisphere: 0.24,
  key: 0.16,
  rim: 0.25,
  /** Light that falls on what is in front of the emitting faces, over what they give off as drawn. */
  spill: 5,
  /** Light the lit parts give what is next to them, over the same. */
  glow: 160,
  /** How strongly the edges of a clear part with a light in it are lit. */
  edges: 0.8,
  bloom: { strength: 6, radius: 0.75, scale: 0.5 },
  floor: { color: "#51504e", roughness: 0.82, /** Where it has faded out, over the reach of the rocket. */ reach: 1.5 },
  /** Area lights at most; each is worked out at every pixel. */
  lights: 8,
} as const;

/** The light of one mesh, in the mesh's own axes. */
export interface Emitter {
  /** The middle of the emitting faces. */
  at: THREE.Vector3;
  /** Local -z is where it shines, x the long way of it; null: it shines all round. */
  turn: THREE.Quaternion | null;
  width: number;
  height: number;
  /** Area of the emitting faces. */
  area: number;
  color: THREE.Color;
  /** Area times strength. */
  power: number;
}

/** Below this share of their area in one direction, emitting faces shine all round. */
const ONE_WAY = 0.5;
/** A light is no narrower than this share of its length: the shading of a thinner one is all noise. */
const MIN_ASPECT = 0.02;

/** What `looks` of `mesh` give off, as one light; null for a mesh that is not lit. */
export function emitterOf(mesh: THREE.Mesh, looks: readonly PbrLook[]): Emitter | null {
  const g = mesh.geometry as THREE.BufferGeometry;
  const pos = g.getAttribute("position");
  if (!pos || !looks.some((l) => l.emission !== undefined && (l.emissionStrength ?? 1) > 0)) return null;
  const count = g.index?.count ?? pos.count;
  const groups = looks.length > 1 ? g.groups : [{ start: 0, count, materialIndex: 0 }];
  const [a, b, c] = [new THREE.Vector3(), new THREE.Vector3(), new THREE.Vector3()];
  const normal = new THREE.Vector3();
  const color = new THREE.Color(0, 0, 0);
  const points: THREE.Vector3[] = [];
  let area = 0;
  let power = 0;
  for (const group of groups) {
    const look = looks[group.materialIndex ?? 0];
    const strength = look?.emission === undefined ? 0 : (look.emissionStrength ?? 1);
    if (!(strength > 0)) continue;
    const own = new THREE.Color(look!.emission);
    for (let i = group.start; i + 2 < group.start + group.count; i += 3) {
      const [p, q, r] = [i, i + 1, i + 2].map((k) => (g.index ? g.index.getX(k) : k)) as [number, number, number];
      const corner = a.fromBufferAttribute(pos, p).clone();
      b.fromBufferAttribute(pos, q);
      c.fromBufferAttribute(pos, r);
      points.push(corner, b.clone(), c.clone());
      const cross = b.sub(a).cross(c.sub(a)).multiplyScalar(0.5);
      const size = cross.length();
      normal.add(cross);
      area += size;
      power += size * strength;
      color.r += own.r * size * strength;
      color.g += own.g * size * strength;
      color.b += own.b * size * strength;
    }
  }
  if (!(power > 0)) return null;
  color.multiplyScalar(1 / power);
  const middle = new THREE.Box3().setFromPoints(points).getCenter(new THREE.Vector3());
  if (normal.length() < ONE_WAY * area) return { at: middle, turn: null, width: 0, height: 0, area, color, power };
  // The long way of the faces across the direction they shine in: the larger axis of how their corners are spread.
  const n = normal.normalize();
  const u = (Math.abs(n.x) < 0.9 ? new THREE.Vector3(1, 0, 0) : new THREE.Vector3(0, 1, 0)).addScaledVector(n, -(Math.abs(n.x) < 0.9 ? n.x : n.y)).normalize();
  const v = new THREE.Vector3().crossVectors(n, u);
  let [uu, uv, vv] = [0, 0, 0];
  for (const p of points) {
    const [x, y] = [a.copy(p).sub(middle).dot(u), a.dot(v)];
    uu += x * x;
    uv += x * y;
    vv += y * y;
  }
  const angle = Math.atan2(2 * uv, uu - vv) / 2;
  const along = u.clone().multiplyScalar(Math.cos(angle)).addScaledVector(v, Math.sin(angle));
  const across = new THREE.Vector3().crossVectors(n, along);
  const span = (axis: THREE.Vector3): [number, number] => points.reduce<[number, number]>((s, p) => [Math.min(s[0], p.dot(axis)), Math.max(s[1], p.dot(axis))], [Infinity, -Infinity]);
  const [l, w, d] = [span(along), span(across), span(n)];
  const at = new THREE.Vector3().addScaledVector(along, (l[0] + l[1]) / 2).addScaledVector(across, (w[0] + w[1]) / 2).addScaledVector(n, d[1]);
  // A light shines along its own -z.
  const turn = new THREE.Quaternion().setFromRotationMatrix(new THREE.Matrix4().makeBasis(along.clone().negate(), across, n.clone().negate()));
  const width = l[1] - l[0];
  return { at, turn, width, height: Math.max(w[1] - w[0], width * MIN_ASPECT), area, color, power };
}

/** The parts of `model` that give off light: each copy with its light, the strongest first. */
export function emittersOf(model: AssemblyModel): { part: string; mesh: THREE.Mesh; emitter: Emitter; power: number }[] {
  const out: { part: string; mesh: THREE.Mesh; emitter: Emitter; power: number }[] = [];
  // Copies share their triangles, so one look at them does for all.
  const known = new Map<THREE.BufferGeometry, Emitter | null>();
  for (const p of model.parts.values()) {
    let at = 0;
    for (const mesh of p.meshes) {
      const n = Array.isArray(mesh.material) ? mesh.material.length : 1;
      const looks = p.looks.slice(at, at + n);
      at += n;
      const g = mesh.geometry as THREE.BufferGeometry;
      if (!known.has(g)) known.set(g, emitterOf(mesh, looks));
      const emitter = known.get(g)!;
      if (emitter === null) continue;
      const scale = mesh.matrixWorld.getMaxScaleOnAxis();
      out.push({ part: p.id, mesh, emitter, power: emitter.power * scale * scale });
    }
  }
  return out.sort((a, b) => b.power - a.power);
}

/** Whether anything of the rocket gives off light, shown or hidden: without it there is no Night to see. */
export function isLit(model: AssemblyModel | null): boolean {
  return model !== null && [...model.parts.values()].some((p) => p.looks.some((l) => l.emission !== undefined && (l.emissionStrength ?? 1) > 0));
}

interface Lamp {
  light: THREE.RectAreaLight | THREE.PointLight;
  /** Its intensity at full brightness. */
  full: number;
}

/**
 * The lights of a model's emitting faces, as children of their meshes: they
 * move with the exploded view and are out when their part is hidden.
 */
export function lampsFor(model: AssemblyModel): Lamp[] {
  const all = emittersOf(model);
  const kept = all.slice(0, NIGHT.lights);
  const sum = (l: typeof all) => l.reduce((s, e) => s + e.power, 0);
  // With more than can be drawn, those that are carry the light of the rest.
  const share = kept.length > 0 ? sum(all) / sum(kept) : 1;
  return kept.map(({ mesh, emitter: e, power }) => {
    const scale = mesh.matrixWorld.getMaxScaleOnAxis();
    const [width, height] = [e.width * scale, e.height * scale];
    const light = e.turn === null ? new THREE.PointLight(deepened(e.color)) : new THREE.RectAreaLight(deepened(e.color), 1, width, height);
    light.name = "rw-lamp";
    light.position.copy(e.at);
    if (e.turn !== null) light.quaternion.copy(e.turn);
    light.visible = false;
    mesh.add(light);
    // The light of the faces, spread over the rectangle or into every direction.
    return { light, full: NIGHT.spill * share * (e.turn === null ? power / 4 : power / (width * height)) };
  });
}

let ltc = false;
/** The table area lights are shaded from, loaded with the first Night. */
function prepareAreaLights(): void {
  if (ltc) return;
  ltc = true;
  THREE.RectAreaLightNode.setLTC(RectAreaLightTexturesLib.init());
}

/** Where in the world the floor's shadow lies, as the studio bakes it. */
export interface FloorShadow {
  x: number;
  z: number;
  w: number;
  d: number;
}

export interface NightCameras {
  view: THREE.PerspectiveCamera;
  /** Sees the opaque parts only. */
  opaque: THREE.PerspectiveCamera;
  outline: THREE.PerspectiveCamera;
}

export class NightView {
  readonly pipeline: THREE.RenderPipeline;
  readonly outline: ReturnType<typeof outline>;
  readonly outlineOn: { value: number };
  readonly floor: THREE.Mesh;
  private lamps: Lamp[] = [];
  private lights: ReturnType<typeof emittersOf> = [];
  /** Null while the look is off. */
  private brightness: number | null = null;
  private readonly glow: Glow;
  private model: AssemblyModel | null = null;
  private readonly bloomOn = uniform(0);
  private readonly shadowOn = uniform(1);
  private readonly shadowAt = uniform(new THREE.Vector2());
  private readonly shadowSize = uniform(new THREE.Vector2(1, 1));
  private readonly centre = uniform(new THREE.Vector2());
  private readonly reach = uniform(1);

  constructor(renderer: THREE.WebGPURenderer, scene: THREE.Scene, cameras: NightCameras, shadow: THREE.Texture) {
    prepareAreaLights();
    this.glow = new Glow(renderer, scene);
    this.floor = this.makeFloor(shadow);
    scene.add(this.floor);
    const depthStencil = new THREE.DepthTexture(1, 1);
    depthStencil.format = THREE.DepthStencilFormat;
    depthStencil.type = THREE.UnsignedInt248Type;
    const scenePass = pass(scene, cameras.view, { stencilBuffer: true, depthTexture: depthStencil });
    // That camera sees no light either, so what is drawn here is not lit first.
    const emission = pass(scene, cameras.opaque);
    emission.transparent = false;
    emission.setMRT(mrt({ output: vec4(deep(emissive), 1) }));
    emission.setResolutionScale(NIGHT.bloom.scale);
    const glow = bloom(emission.getTextureNode("output"), NIGHT.bloom.strength, NIGHT.bloom.radius, 0);
    glow.setResolutionScale(NIGHT.bloom.scale);
    const [top, bottom] = NIGHT_BACKDROP.map((c) => uniform(beforeToneMapping(new THREE.Color(c)))) as [ReturnType<typeof uniform<"color", THREE.Color>>, ReturnType<typeof uniform<"color", THREE.Color>>];
    const behind = mix(top, bottom, screenUV.y);
    // The dark end has few steps to it: without noise the backdrop and the edge of the glow show as bands.
    const noise = interleavedGradientNoise(screenCoordinate.xy).sub(0.5).mul(0.0015);
    const lit = scenePass.rgb.add(behind.mul(float(1).sub(scenePass.a))).add(glow.rgb.mul(this.bloomOn)).add(noise);
    this.outline = outline(scene, cameras.outline, { selectedObjects: [], edgeThickness: uniform(1), edgeGlow: uniform(0) });
    const crisp = crispOutline(this.outline, vec4(lit, 1), SELECTION_TEAL);
    this.outlineOn = crisp.enabled;
    this.pipeline = new THREE.RenderPipeline(renderer);
    this.pipeline.outputNode = crisp.output;
  }

  /** Puts the look on (`brightness` 0 to 1) or, with null, takes it off again. */
  set(model: AssemblyModel | null, brightness: number | null): void {
    if (model !== this.model) {
      // The lights go with the model they hang from.
      this.model = model;
      this.lamps = model === null ? [] : lampsFor(model);
      this.lights = model === null ? [] : emittersOf(model);
    }
    const on = brightness !== null;
    this.floor.visible = on;
    this.bloomOn.value = brightness === null || brightness > 0 ? 1 : 0;
    model?.setEmission(brightness ?? 1);
    this.brightness = brightness;
    this.moved();
    for (const { light, full } of this.lamps) {
      light.intensity = full * (brightness ?? 0);
      light.visible = on && !(model!.section && model!.sectionPlane.distanceToPoint(light.getWorldPosition(new THREE.Vector3())) < 0);
    }
  }

  /** Parts moved, or came and went: the light next to the lit ones is found again. */
  moved(): void {
    const { model, brightness } = this;
    const found = model === null || brightness === null ? null : glowLines(model, this.lights);
    this.glow.set(found?.lines ?? [], NIGHT.glow * (brightness ?? 0));
    if (model === null || brightness === null) return;
    const color = found?.lines[0]?.color;
    for (const p of model.parts.values()) if (p.look.clear) for (const node of p.detail ? [p.node, p.detail] : [p.node]) lightEdges(node, found?.through.has(p.id) === true ? NIGHT.edges * brightness : 0, color);
  }

  /** How many lights are on. */
  lit(): number {
    return this.lamps.filter((l) => l.light.visible && l.light.intensity > 0).length;
  }

  /** The floor under the rocket: its height, the middle and the radius of what stands on it, and the shadow there. */
  place(y: number, sphere: THREE.Sphere, shadow: FloorShadow | null): void {
    const reach = sphere.radius * NIGHT.floor.reach;
    this.floor.position.set(sphere.center.x, y, sphere.center.z);
    this.floor.scale.set(2 * reach, 2 * reach, 1);
    this.floor.updateMatrixWorld(true);
    this.centre.value.set(sphere.center.x, sphere.center.z);
    this.reach.value = reach;
    this.shadowOn.value = shadow === null ? 0 : 1;
    if (shadow === null) return;
    this.shadowAt.value.set(shadow.x, shadow.z);
    this.shadowSize.value.set(shadow.w, shadow.d);
  }

  dispose(): void {
    this.pipeline.dispose();
    this.glow.dispose();
    this.floor.geometry.dispose();
    (this.floor.material as THREE.Material).dispose();
  }

  private makeFloor(shadow: THREE.Texture): THREE.Mesh {
    const m = new THREE.MeshStandardNodeMaterial({ color: NIGHT.floor.color, roughness: NIGHT.floor.roughness, metalness: 0, side: THREE.DoubleSide });
    const uv = positionWorld.xz.sub(this.shadowAt).div(this.shadowSize);
    const inside = uv.x.greaterThan(0).and(uv.x.lessThan(1)).and(uv.y.greaterThan(0)).and(uv.y.lessThan(1));
    const shade = texture(shadow, uv).a.mul(this.shadowOn).mul(inside.select(1, 0));
    // The shadow is the studio light's: what the rocket itself lights is not in it.
    m.colorNode = vec4(uniform(new THREE.Color(NIGHT.floor.color)).mul(shade.mul(this.glow.onFloor().oneMinus()).oneMinus()), 1);
    m.opacityNode = smoothstep(float(1), float(0.15), positionWorld.xz.sub(this.centre).length().div(this.reach));
    // As the studio's floor: drawn first and without depth, so a fin tip below it still shows.
    m.transparent = false;
    m.depthWrite = false;
    m.blending = THREE.CustomBlending;
    m.blendSrc = THREE.SrcAlphaFactor;
    m.blendDst = THREE.OneMinusSrcAlphaFactor;
    m.blendSrcAlpha = THREE.OneFactor;
    m.blendDstAlpha = THREE.OneMinusSrcAlphaFactor;
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), m);
    floor.rotation.x = Math.PI / 2;
    floor.renderOrder = -1;
    floor.name = "rw-night-floor";
    floor.visible = false;
    return floor;
  }
}

/** What the view's tone mapping turns into `c`, for the dark colours it presses towards black (three's neutral curve, below 0.08). */
export function beforeToneMapping(c: THREE.Color): THREE.Color {
  const low = Math.min(c.r, c.g, c.b);
  const x = Math.sqrt(low / 6.25);
  return new THREE.Color(c.r - low + x, c.g - low + x, c.b - low + x);
}
