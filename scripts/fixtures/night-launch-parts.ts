/**
 * The custom parts of the night-launch rocket: the electronics sled and the
 * light carrier, written from the dimensions of the build brief
 * (`tests/bar/cad/lit-rocket/brief.md`).
 *
 * The same solid can come from a feature list nobody can edit, so what this
 * script fixes is the list as much as the shape (its tests and `--check` hold
 * it to that):
 * - the sled's features stand in the order and under the names the Parts
 *   workspace is designed around, "Fillet edges" last;
 * - "Battery cradle" has the length of the battery walls and both strap slots,
 *   each slot placed by one named dimension, and the walls take their length
 *   from the same parameter, so the slots go where the walls go;
 * - what somebody will want to change is a parameter or a named dimension:
 *   the sled's length, the walls' length and height, the switch hole, the
 *   slots, the carrier's wire holes;
 * - the rounded tops of the walls are drawn, in "Wall section", and not rounded
 *   afterwards. Rounds of both edges of so thin a wall leave nothing of the
 *   face between them, and what is gone cannot name the edges around it;
 * - every wire hole is drilled through one wall of the tube. A hole drilled
 *   right across makes two round faces that cannot be told apart by name;
 * - circles whose first point would lie in a joint are drawn turned, so that
 *   the seam the kernel starts them with ends up in material that goes.
 *
 * The parts are not in the rocket: placing them is another step.
 *
 *   node scripts/fixtures/night-launch-parts.ts            writes fixtures/night-launch-parts/
 *   ... --check [--rw <rocketwright>]                      nothing written; exit 1 on a difference.
 *         With a rocketwright (or RW_SIDECAR_BIN) it also reads the parts back
 *         through the product and checks their structure, and with a CAD worker
 *         that has a kernel their numbers and every fillet's edges.
 *   ... --project <dir>                                    makes a new project there: fixtures/night-launch
 *         with the two parts in it, not placed
 */
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
export const ROCKET_DIR = join(REPO_ROOT, "fixtures/night-launch");
export const PARTS_DIR = join(REPO_ROOT, "fixtures/night-launch-parts");
export const PART_IDS = ["sled", "carrier"] as const;
export type PartId = (typeof PART_IDS)[number];

// ---- the brief's dimensions, mm -------------------------------------------------------

const SLED = {
  length: 150,
  width: 58,
  thick: 3,
  corner: 1,
  railSpacing: 40,
  railDepth: 7.5,
  railOd: 11,
  rodBore: 6.6,
  standoff: { first: 16, pitch: 58, width: 23, od: 6, tall: 5, pilot: 2.2 },
  wall: { length: 70, thick: 2, tall: 20, clear: 36, fromEnd: 2 },
  slot: { length: 12, width: 3, fromMiddle: 12 },
  switchHole: { d: 6.2, fromEnd: 6 },
};
const CARRIER = { length: 280, od: 38, id: 35, flat: 10.4, holes: 4, hole: { d: 6, fromEnd: 15, deep: 5 } };

// ---- writing a part document ----------------------------------------------------------

type Pt = readonly [number, number];

const num = (n: number): string => String(Number(n.toFixed(6)) + 0);
const mm = (n: number): string => `"${num(n)} mm"`;
const list = (ids: readonly string[]): string => `[${ids.map((i) => `"${i}"`).join(", ")}]`;

/** Ids are one sequence for a whole document, in the order things are written. */
class Ids {
  private next = 1;
  of(prefix: string): string {
    return `${prefix}${this.next++}`;
  }
  get upcoming(): number {
    return this.next;
  }
}

interface Curve {
  id: string;
  /** Its corner points, for a line. */
  ends?: readonly [string, string];
}

class Sketch {
  readonly entities: string[] = [];
  readonly constraints: string[] = [];
  readonly dimensions: string[] = [];
  readonly shapes: string[] = [];

  private readonly ids: Ids;

  constructor(ids: Ids) {
    this.ids = ids;
  }

  point(at: Pt): string {
    const id = this.ids.of("p");
    this.entities.push(`{ id = "${id}", type = "point", at = [${num(at[0])}, ${num(at[1])}] }`);
    return id;
  }
  line(start: string, end: string, construction = false): Curve {
    const id = this.ids.of("l");
    this.entities.push(`{ id = "${id}", type = "line", start = "${start}", end = "${end}"${construction ? ", construction = true" : ""} }`);
    return { id, ends: [start, end] };
  }
  circle(center: string, d: number, construction = false): string {
    const id = this.ids.of("c");
    this.entities.push(`{ id = "${id}", type = "circle", center = "${center}", radius = ${num(d / 2)}${construction ? ", construction = true" : ""} }`);
    return id;
  }
  /** Counter-clockwise from `start` to `end`. */
  arc(center: string, start: string, end: string): string {
    const id = this.ids.of("a");
    this.entities.push(`{ id = "${id}", type = "arc", center = "${center}", start = "${start}", end = "${end}" }`);
    return id;
  }
  hold(type: string, ...of: string[]): void {
    this.constraints.push(`{ id = "${this.ids.of("k")}", type = "${type}", of = ${list(of)} }`);
  }
  size(name: string, type: string, of: readonly string[], value: string, along?: "x" | "y" | "shortest"): void {
    this.dimensions.push(`{ id = "${this.ids.of("d")}", name = "${name}", type = "${type}", of = ${list(of)}${along ? `, along = "${along}"` : ""}, value = ${value} }`);
  }
  /** Four corners from the low one, counter-clockwise; `level`: its sides are held level, not by something else. */
  rectangle(name: string, lo: Pt, hi: Pt, level = true): { p: string[]; l: string[] } {
    const p = [this.point(lo), this.point([hi[0], lo[1]]), this.point(hi), this.point([lo[0], hi[1]])];
    const l = p.map((a, i) => this.line(a, p[(i + 1) % 4]!).id);
    if (level) l.forEach((id, i) => this.hold(i % 2 === 0 ? "horizontal" : "vertical", id));
    this.shapes.push(`{ id = "${this.ids.of("s")}", type = "rectangle", name = "${name}", members = ${list(l)} }`);
    return { p, l };
  }
}

/** The text of one part: `rw fmt` would leave it as it is. */
class Part {
  readonly ids = new Ids();
  private readonly features: string[] = [];
  private readonly params: string[] = [];

  private readonly about: { comment: string; name: string; description: string };

  constructor(about: { comment: string; name: string; description: string }) {
    this.about = about;
  }

  param(name: string, value: string, description: string): void {
    this.params.push(`[params.${name}]\nvalue = ${value}\nkind = "length"\ndescription = "${description}"\n`);
  }
  /** Adds a feature; `lines` are its fields in the format's order. */
  feature(kind: string, name: string, lines: readonly string[], comment = "", id = this.ids.of("f")): string {
    const head = comment ? comment.split("\n").map((l) => `# ${l}\n`).join("") : "";
    this.features.push(`${head}[[features]]\nid = "${id}"\nname = "${name}"\nkind = "${kind}"\nsuppressed = false\n${lines.join("\n")}\n`);
    return id;
  }
  sketch(name: string, on: string, turn: number, draw: (s: Sketch) => void, comment = ""): string {
    const id = this.ids.of("f");
    const s = new Sketch(this.ids);
    draw(s);
    const items = (key: string, l: readonly string[]): string => (l.length ? `${key} = [\n${l.map((i) => `  ${i},\n`).join("")}]` : `${key} = []`);
    return this.feature(
      "sketch",
      name,
      [`on = ${on}`, "flip = false", `turn = "${turn} deg"`, items("entities", s.entities), items("constraints", s.constraints), items("dimensions", s.dimensions), items("shapes", s.shapes)],
      comment,
      id,
    );
  }
  fillet(name: string, edges: readonly { edge: string; label: string }[], radius: number, comment = ""): string {
    return this.feature("fillet", name, [`edges = [\n${edges.map((e) => `  { edge = "${e.edge}", label = "${e.label}" },\n`).join("")}]`, `radius = ${mm(radius)}`, "tangent_chain = true", 'overflow = "keep_edges"'], comment);
  }
  text(): string {
    const { comment, name, description } = this.about;
    const head = `${comment.split("\n").map((l) => `# ${l}\n`).join("")}format = 1\nname = "${name}"\ndescription = "${description}"\nnext_id = ${this.ids.upcoming}\n`;
    return [head, ...this.params, ...this.features].join("\n");
  }
}

const throughHole = (points: readonly string[], d: number): string[] => [
  'place = "sketch_points"',
  `points = [\n${points.map((p) => `  { sketch_point = "${p}" },\n`).join("")}]`,
  "flip = false",
  "bodies = []",
  'mouth = "simple"',
  `diameter = ${mm(d)}`,
  'extent = "through_all"',
  "keep_clear = false",
];

// ---- the sled ---------------------------------------------------------------------------

function sled(): string {
  const S = SLED;
  const part = new Part({
    comment: "The electronics sled of the night-launch rocket. x runs along it from the switch\nend; z = 0 is the top of the plate, which lies on the bay's centre line.",
    name: "Electronics sled",
    description: "Carries the flight computer, its battery and the arming switch on two threaded rods.",
  });
  part.param("sled_length", mm(S.length), "From end to end. The battery end moves with it; the standoffs and the switch hole stay.");
  part.param("wall_height", mm(S.wall.tall), "Of the battery walls, above the plate.");
  part.param("wall_length", mm(S.wall.length), "Of the battery walls. They stop 2 mm short of the battery end.");
  const half = S.width / 2;

  let plate: string[] = [];
  const outline = part.sketch("Sketch 1", '{ plane = "xy" }', 0, (s) => {
    const r = s.rectangle("Plate", [0, -half], [S.length, half]);
    plate = r.l;
    s.hold("midpoint", "origin", r.l[3]!);
    s.size("Plate length", "length", [r.l[0]!], '"= params.sled_length"');
    s.size("Plate width", "length", [r.l[1]!], mm(S.width));
  });
  const extrude = part.feature("extrude", "Extrude plate", [
    `profiles = { sketch = "${outline}", pick = "material" }`,
    'operation = "new_body"',
    'extent = "blind"',
    `distance = ${mm(S.thick)}`,
    "flip = true",
    'start_offset = "0 mm"',
  ]);
  const rails = part.sketch(
    "Rail ends",
    '{ plane = "yz" }',
    90,
    (s) => {
      // Turned by 90 degrees: the sketch's x is the part's z, its y the part's -y.
      const [a, b] = [s.point([-S.railDepth, S.railSpacing / 2]), s.point([-S.railDepth, -S.railSpacing / 2])];
      const out = [s.circle(a, S.railOd), s.circle(b, S.railOd)];
      const bore = [s.circle(a, S.rodBore), s.circle(b, S.rodBore)];
      s.hold("symmetric", a, b, "x_axis");
      s.hold("equal", ...out);
      s.hold("equal", ...bore);
      s.size("Rail spacing", "distance", [a, b], mm(S.railSpacing), "y");
      s.size("Rail depth", "distance", [a, "y_axis"], mm(S.railDepth), "shortest");
      s.size("Rail diameter", "diameter", [out[0]!], mm(S.railOd));
      s.size("Rod clearance", "diameter", [bore[0]!], mm(S.rodBore));
    },
    "Turned so that the seam each circle starts at points up, where the plate takes\nit away: a seam left on a rail would be an edge of the part.",
  );
  part.feature("extrude", "Rails", [
    `profiles = { sketch = "${rails}", pick = "material" }`,
    'operation = "add"',
    "bodies = []",
    'extent = "blind"',
    'distance = "= params.sled_length"',
    "flip = false",
    'start_offset = "0 mm"',
  ]);

  const tops = part.feature("plane", "Standoff tops", ['by = "offset"', 'base = { plane = "xy" }', `offset = ${mm(S.standoff.tall)}`, "flip = false"]);
  let holes: string[] = [];
  const layout = part.sketch("Standoff layout", `{ plane = "${tops}" }`, 0, (s) => {
    const { first, pitch, width, od } = S.standoff;
    const [x0, x1, y] = [first, first + pitch, width / 2];
    holes = [s.point([x0, -y]), s.point([x1, -y]), s.point([x1, y]), s.point([x0, y])];
    const rims = holes.map((p) => s.circle(p, od));
    s.hold("symmetric", holes[0]!, holes[3]!, "x_axis");
    s.hold("symmetric", holes[1]!, holes[2]!, "x_axis");
    s.hold("horizontal", holes[0]!, holes[1]!);
    for (const r of rims.slice(1)) s.hold("equal", rims[0]!, r);
    s.size("First standoff from end", "distance", [holes[0]!, "y_axis"], mm(first), "shortest");
    s.size("Standoff pitch", "distance", [holes[0]!, holes[1]!], mm(pitch), "x");
    s.size("Standoff width", "distance", [holes[0]!, holes[3]!], mm(width), "y");
    s.size("Standoff diameter", "diameter", [rims[0]!], mm(od));
  });
  part.feature("extrude", "Standoffs", [
    `profiles = { sketch = "${layout}", pick = "material" }`,
    'operation = "add"',
    "bodies = []",
    'extent = "up_to_face"',
    'to = { plane = "xy" }',
    'to_offset = "0 mm"',
    "flip = true",
    'start_offset = "0 mm"',
  ]);
  part.feature("hole", "Pilot holes", throughHole(holes.map((p) => `${layout}/${p}`), S.standoff.pilot));

  let at = "";
  const position = part.sketch("Switch position", '{ plane = "xy" }', 0, (s) => {
    at = s.point([S.switchHole.fromEnd, 0]);
    s.hold("coincident", at, "x_axis");
    s.size("Switch hole from end", "distance", [at, "y_axis"], mm(S.switchHole.fromEnd), "shortest");
  });
  part.feature("hole", "Switch hole", throughHole([`${position}/${at}`], S.switchHole.d));

  const slots: string[][] = [];
  const cradle = part.sketch(
    "Battery cradle",
    '{ plane = "xy" }',
    0,
    (s) => {
      const { wall, slot } = S;
      const x1 = S.length - wall.fromEnd;
      const x0 = x1 - wall.length;
      const middle = x0 + wall.length / 2;
      const [near, far] = [s.point([x0, 0]), s.point([x1, 0])];
      const along = s.line(near, far, true);
      s.hold("coincident", near, "x_axis");
      s.hold("coincident", far, "x_axis");
      const halfway = s.point([middle, 0]);
      s.hold("midpoint", halfway, along.id);
      const centers = [1, -1].map((side) => {
        const y = side * slot.fromMiddle;
        const r = s.rectangle(side > 0 ? "Left strap slot" : "Right strap slot", [middle - slot.length / 2, y - slot.width / 2], [middle + slot.length / 2, y + slot.width / 2]);
        slots.push(r.l);
        const across = s.line(r.p[0]!, r.p[2]!, true);
        const center = s.point([middle, y]);
        s.hold("midpoint", center, across.id);
        s.hold("vertical", center, halfway);
        return center;
      });
      s.hold("equal", slots[0]![0]!, slots[1]![0]!);
      s.hold("equal", slots[0]![1]!, slots[1]![1]!);
      s.size("Cradle far end", "distance", [far, "y_axis"], `"= params.sled_length - ${num(wall.fromEnd)} mm"`, "shortest");
      s.size("Cradle length", "length", [along.id], '"= params.wall_length"');
      s.size("Strap slot length", "length", [slots[0]![0]!], mm(slot.length));
      s.size("Strap slot width", "length", [slots[0]![1]!], mm(slot.width));
      s.size("Left strap slot from middle", "distance", [centers[0]!, "x_axis"], mm(slot.fromMiddle), "shortest");
      s.size("Right strap slot from middle", "distance", [centers[1]!, "x_axis"], mm(slot.fromMiddle), "shortest");
    },
    "The line along the middle is as long as the walls and lies between them, so that\nthe slots stay halfway along the walls wherever the walls go.",
  );

  const section = part.sketch(
    "Wall section",
    '{ plane = "yz" }',
    0,
    (s) => {
      // The sketch's x is the part's y, its y the part's z.
      const { thick, tall, clear } = S.wall;
      const [inner, r, shoulder] = [clear / 2, thick / 2, tall - thick / 2];
      const wall = (side: 1 | -1): { p: string[]; l: string[]; arc: string } => {
        const p = ([[inner, 0], [inner + thick, 0], [inner + thick, shoulder], [inner, shoulder]] as const).map(([y, z]) => s.point([side * y, z]));
        const middle = s.point([side * (inner + r), shoulder]);
        const l = [s.line(p[0]!, p[1]!), s.line(p[1]!, p[2]!), s.line(p[3]!, p[0]!)].map((c) => c.id);
        // Over the top, counter-clockwise.
        const arc = side > 0 ? s.arc(middle, p[2]!, p[3]!) : s.arc(middle, p[3]!, p[2]!);
        s.hold("tangent", l[1]!, arc);
        if (side > 0) {
          const top = s.point([inner + r, tall]);
          s.hold("coincident", top, arc);
          s.hold("vertical", middle, top);
          s.hold("tangent", l[2]!, arc);
          s.size("Wall height", "distance", [top, "x_axis"], '"= params.wall_height"', "shortest");
        }
        return { p, l, arc };
      };
      const [left, right] = [wall(1), wall(-1)];
      s.hold("coincident", left.p[0]!, "x_axis");
      s.hold("horizontal", left.l[0]!);
      s.hold("vertical", left.l[1]!);
      s.hold("vertical", left.l[2]!);
      left.p.forEach((p, i) => s.hold("symmetric", p, right.p[i]!, "y_axis"));
      s.size("Wall thickness", "length", [left.l[0]!], mm(thick));
      s.size("Between walls", "distance", [left.p[0]!, right.p[0]!], mm(clear), "x");
    },
    "Both walls seen along the rocket. Their tops are drawn round, not rounded\nafterwards: two rounds of 1 mm on a 2 mm wall leave nothing of the face between\nthem, and a face that is gone cannot name the edges around it.",
  );
  part.feature("extrude", "Battery walls", [
    `profiles = { sketch = "${section}", pick = "material" }`,
    'operation = "add"',
    "bodies = []",
    'extent = "blind"',
    'distance = "= params.wall_length"',
    "flip = false",
    `start_offset = "= params.sled_length - params.wall_length - ${num(S.wall.fromEnd)} mm"`,
  ]);
  part.feature("extrude", "Strap slots", [`profiles = { sketch = "${cradle}", pick = "material" }`, 'operation = "remove"', "bodies = []", 'extent = "through_all"', "both_sides = false", "flip = true", 'start_offset = "0 mm"']);

  const upright = (a: number, b: number): string => [plate[a]!, plate[b]!].sort(byNumber).map((l) => `${extrude}:side:${l}`).join("|");
  part.fillet(
    "Fillet edges",
    [
      { edge: upright(0, 3), label: "Upright edge at the switch end, right" },
      { edge: upright(0, 1), label: "Upright edge at the battery end, right" },
      { edge: upright(1, 2), label: "Upright edge at the battery end, left" },
      { edge: upright(2, 3), label: "Upright edge at the switch end, left" },
    ],
    S.corner,
  );
  return part.text();
}

/** `l9` before `l10`. */
function byNumber(a: string, b: string): number {
  return Number(a.slice(1)) - Number(b.slice(1));
}

// ---- the carrier ------------------------------------------------------------------------

function carrier(): string {
  const C = CARRIER;
  const part = new Part({
    comment: "The light carrier of the night-launch rocket. The tube's axis is x, which runs\nfrom the end with the wire holes.",
    name: "Light carrier",
    description: "A thin tube with a flat for each of four light strips, and a wire hole through each flat.",
  });
  part.param("carrier_length", mm(C.length), "From end to end.");
  const along = (sketch: string, operation: "new_body" | "remove"): string[] => [
    `profiles = { sketch = "${sketch}", pick = "material" }`,
    `operation = "${operation}"`,
    ...(operation === "new_body" ? ['extent = "blind"', 'distance = "= params.carrier_length"'] : ["bodies = []", 'extent = "through_all"', "both_sides = false"]),
    "flip = false",
    'start_offset = "0 mm"',
  ];
  const outside = part.sketch(
    "Tube outside",
    '{ plane = "yz" }',
    90,
    (s) => s.size("Outside diameter", "diameter", [s.circle("origin", C.od)], mm(C.od)),
    "Turned so that the seam the circle starts at points up, where the first flat takes\nit away: a seam left on the tube would be an edge of the part.",
  );
  part.feature("extrude", "Tube", along(outside, "new_body"));
  const inside = part.sketch(
    "Tube inside",
    '{ plane = "yz" }',
    45,
    (s) => s.size("Inside diameter", "diameter", [s.circle("origin", C.id)], mm(C.id)),
    "A sketch of its own, so that the bore's seam lies between the wire holes.",
  );
  part.feature("extrude", "Bore", along(inside, "remove"));

  const r = C.od / 2;
  const half = C.flat / 2;
  const depth = Math.sqrt(r * r - half * half);
  const [wide, high] = [20, r + 1];
  const section = part.sketch(
    "Flat section",
    '{ plane = "yz" }',
    0,
    (s) => {
      const rim = s.circle("origin", C.od, true);
      const [a, b] = [s.point([-half, depth]), s.point([half, depth])];
      const flat = s.line(a, b, true);
      s.hold("coincident", a, rim);
      s.hold("coincident", b, rim);
      s.hold("horizontal", flat.id);
      const cut = s.rectangle("Flat", [-wide / 2, depth], [wide / 2, high]);
      s.hold("collinear", cut.l[0]!, flat.id);
      s.hold("symmetric", cut.p[0]!, cut.p[1]!, "y_axis");
      s.size("Outside diameter", "diameter", [rim], mm(C.od));
      s.size("Flat width", "length", [flat.id], mm(C.flat));
      s.size("Cut width", "length", [cut.l[0]!], mm(wide));
      s.size("Cut top", "distance", [cut.p[2]!, "x_axis"], mm(high), "shortest");
    },
    "What is cut away for the first flat. The two points on the circle are the flat's\nedges, so its width alone sets how deep it is. The outline runs past them, because\na corner of it on the tube would leave a sliver.",
  );
  const first = part.feature("extrude", "First flat", along(section, "remove"));
  const around = (feature: string): string[] => ['of = "features"', `features = [\n  { feature = "${feature}" },\n]`, 'axis = { axis = "x" }', "flip = false", `count = ${C.holes}`, 'spread = "full"', "turn_copies = true"];
  part.feature("circular_pattern", "Flats", around(first));

  const above = part.feature("plane", "Above the first flat", ['by = "offset"', 'base = { plane = "xy" }', `offset = ${mm(r)}`, "flip = false"]);
  let at = "";
  const position = part.sketch("Wire hole position", `{ plane = "${above}" }`, 0, (s) => {
    at = s.point([C.hole.fromEnd, 0]);
    s.hold("coincident", at, "x_axis");
    s.size("Wire hole from end", "distance", [at, "y_axis"], mm(C.hole.fromEnd), "shortest");
  });
  const hole = part.feature(
    "hole",
    "First wire hole",
    ['place = "sketch_points"', `points = [\n  { sketch_point = "${position}/${at}" },\n]`, "flip = false", "bodies = []", 'mouth = "simple"', `diameter = ${mm(C.hole.d)}`, 'extent = "blind"', `depth = ${mm(C.hole.deep)}`, 'tip_angle = "180 deg"', "keep_clear = false"],
    "Deep enough for one wall of the tube and no more.",
  );
  part.feature("circular_pattern", "Wire holes", around(hole));
  return part.text();
}

export const partText: Record<PartId, () => string> = { sled, carrier };

// ---- what an editor of these parts relies on ---------------------------------------------

/** What `rw part get --json` says, as far as it is read here. */
export interface PartGet {
  part: string;
  state: string;
  params: { name: string; resolved?: number }[];
  features: { id: string; name: string; kind: string; status: string; lost?: unknown[]; fields?: Record<string, unknown> }[];
  numbers?: { bodies: number; volume_mm3: number; min_mm: number[]; max_mm: number[] };
}

interface Expected {
  params: Record<string, number>;
  /** In this order; others may stand between them. */
  features: string[];
  /** Dimensions by the sketch that holds them. */
  dimensions: Record<string, string[]>;
  shapes: Record<string, string[]>;
  fillets: Record<string, number>;
  /** The brief's volume and size. */
  volume: number;
  size: [number, number, number];
}

export const EXPECTED: Record<PartId, Expected> = {
  sled: {
    params: { sled_length: 150, wall_length: 70, wall_height: 20 },
    features: ["Sketch 1", "Extrude plate", "Rails", "Standoffs", "Battery walls", "Strap slots", "Fillet edges"],
    dimensions: {
      "Battery cradle": ["Left strap slot from middle", "Right strap slot from middle", "Cradle far end", "Cradle length"],
      "Wall section": ["Wall height", "Wall thickness", "Between walls"],
      "Switch position": ["Switch hole from end"],
    },
    shapes: { "Battery cradle": ["Left strap slot", "Right strap slot"] },
    fillets: { "Fillet edges": 4 },
    volume: 48731.119,
    size: [150, 58, 33],
  },
  carrier: {
    params: { carrier_length: 280 },
    features: ["Tube", "Bore", "First flat", "Flats", "First wire hole", "Wire holes"],
    dimensions: { "Wire hole position": ["Wire hole from end"], "Flat section": ["Flat width"] },
    shapes: {},
    fillets: {},
    volume: 42410.663,
    size: [280, 36.549, 36.549],
  },
};

/** What of `got` is not as an editor of the part expects it. */
export function structureProblems(got: PartGet, want: Expected): string[] {
  const bad: string[] = [];
  for (const [name, value] of Object.entries(want.params)) {
    const p = got.params.find((q) => q.name === name);
    if (p?.resolved !== value) bad.push(`parameter ${name} is ${String(p?.resolved)}, not ${value}`);
  }
  const order = got.features.map((f) => f.name);
  let from = 0;
  for (const name of want.features) {
    const i = order.indexOf(name, from);
    if (i < 0) bad.push(`no feature "${name}" in its place`);
    else from = i + 1;
  }
  const named = (feature: string, key: string): string[] => {
    const items = got.features.find((f) => f.name === feature)?.fields?.[key];
    return Array.isArray(items) ? items.map((i) => String((i as { name?: unknown }).name ?? "")) : [];
  };
  for (const key of ["dimensions", "shapes"] as const) {
    for (const [feature, names] of Object.entries(want[key])) {
      const has = named(feature, key);
      for (const n of names) if (has.filter((h) => h === n).length !== 1) bad.push(`"${feature}" has not one of ${key} "${n}"`);
    }
  }
  const fillets = got.features.filter((f) => f.kind === "fillet");
  if (fillets.length !== Object.keys(want.fillets).length) bad.push(`${fillets.length} fillets, not ${Object.keys(want.fillets).length}`);
  for (const f of fillets) {
    const edges = f.fields?.["edges"];
    const n = Array.isArray(edges) ? edges.length : 0;
    if (n !== want.fillets[f.name]) bad.push(`"${f.name}" names ${n} edges, not ${String(want.fillets[f.name])}`);
  }
  return bad;
}

/** What of the built numbers is not the brief's. Only for a part a kernel built. */
export function shapeProblems(got: PartGet, want: Expected): string[] {
  const bad = got.features.filter((f) => f.status !== "ok").map((f) => `"${f.name}" is ${f.status}`);
  for (const f of got.features) if (f.lost?.length) bad.push(`"${f.name}" lost ${f.lost.length} of what it refers to`);
  const n = got.numbers;
  if (!n) return [...bad, `not built: it is ${got.state}`];
  if (n.bodies !== 1) bad.push(`${n.bodies} bodies`);
  if (Math.abs(n.volume_mm3 / want.volume - 1) > 1e-5) bad.push(`${n.volume_mm3} mm^3, the brief has ${want.volume}`);
  n.max_mm.forEach((hi, i) => {
    const size = hi - n.min_mm[i]!;
    if (Math.abs(size - want.size[i]!) > 0.002) bad.push(`${size} mm along ${"xyz"[i]!}, the brief has ${want.size[i]!}`);
  });
  return bad;
}

// ---- the command ---------------------------------------------------------------------------

/** A new project at `dir`: the rocket, with these parts in it and not placed. */
export function makeProject(dir: string, parts: readonly PartId[] = PART_IDS): void {
  if (existsSync(dir)) throw new Error(`${dir} is already there`);
  cpSync(ROCKET_DIR, dir, { recursive: true, filter: (p) => !/\/(\.rw|renders|runs|out)$/.test(p) });
  mkdirSync(join(dir, "parts"), { recursive: true });
  for (const id of parts) writeFileSync(join(dir, "parts", `${id}.part.toml`), partText[id]());
}

function run(rw: string, args: readonly string[]): string {
  const r = spawnSync(rw, args, { encoding: "utf8", maxBuffer: 1 << 28 });
  if (r.status !== 0) throw new Error(`rw ${args.join(" ")}: ${r.stderr || r.stdout || String(r.error)}`);
  return r.stdout;
}

export type Worker = "none" | "stand-in" | "kernel";

/** What builds parts here, by a ten millimetre cube through the product. The stand-in worker of the tests answers, with numbers it makes up. */
export function workerHere(rw: string, project: string): Worker {
  const ops = [
    { op: "create_part", name: "Cube" },
    {
      op: "add_feature",
      name: "Square",
      feature: {
        kind: "sketch",
        on: { plane: "xy" },
        entities: [
          { id: "a", type: "point", at: [0, 0] },
          { id: "b", type: "point", at: [10, 0] },
          { id: "c", type: "point", at: [10, 10] },
          { id: "d", type: "point", at: [0, 10] },
          ...["ab", "bc", "cd", "da"].map((l) => ({ id: l, type: "line", start: l[0], end: l[1] })),
        ],
      },
    },
    { op: "add_feature", name: "Up", feature: { kind: "extrude", profiles: { sketch: "Square" }, distance: "10 mm" } },
  ];
  const r = spawnSync(rw, ["-C", project, "part", "edit", "kernel_probe", JSON.stringify(ops), "--dry-run", "--json"], { encoding: "utf8" });
  if (r.status !== 0) return "none";
  const v = (JSON.parse(r.stdout) as { numbers?: { volume_mm3?: number } }).numbers?.volume_mm3;
  return v !== undefined && Math.abs(v - 1000) < 1e-3 ? "kernel" : "stand-in";
}

/** Every problem, and a line for each part on what was looked at. */
export function check(rw: string | undefined): { problems: string[]; said: string[] } {
  const problems: string[] = [];
  const said: string[] = [];
  for (const id of PART_IDS) {
    const file = join(PARTS_DIR, `${id}.part.toml`);
    if (!existsSync(file) || readFileSync(file, "utf8") !== partText[id]()) problems.push(`${id}: ${file} is not what the generator writes; run it without --check`);
  }
  if (!rw) {
    said.push("the committed text only: no rocketwright to read the parts with (--rw or RW_SIDECAR_BIN)");
    return { problems, said };
  }
  const dir = mkdtempSync("/tmp/rw-nlp-");
  try {
    const project = join(dir, "night-launch");
    makeProject(project);
    const kernel = workerHere(rw, project) === "kernel";
    run(rw, ["-C", project, "fmt", "--check"]);
    for (const id of PART_IDS) {
      // An edit has the part built; reading it does not.
      if (kernel) run(rw, ["-C", project, "part", "edit", id, JSON.stringify([{ op: "describe_part", description: "Built by the check." }])]);
      const got = JSON.parse(run(rw, ["-C", project, "part", "get", id, "--json"])) as PartGet;
      problems.push(...structureProblems(got, EXPECTED[id]).map((p) => `${id}: ${p}`));
      if (kernel) problems.push(...shapeProblems(got, EXPECTED[id]).map((p) => `${id}: ${p}`));
      said.push(`${id}: ${got.features.map((f) => `${f.id} ${f.name}`).join(", ")}`);
      said.push(`${id}: ${kernel ? `built, ${got.numbers?.volume_mm3 ?? "?"} mm^3` : "structure only; numbers and fillet edges skipped, no CAD worker with a kernel"}`);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  return { problems, said };
}

function main(argv: readonly string[]): number {
  const value = (name: string): string | undefined => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const project = value("--project");
  if (project) {
    makeProject(resolve(project));
    console.log(`night-launch with ${PART_IDS.join(" and ")}, not placed: ${resolve(project)}`);
    return 0;
  }
  if (argv.includes("--check")) {
    const { problems, said } = check(value("--rw") ?? process.env["RW_SIDECAR_BIN"]);
    for (const s of said) console.log(`night-launch-parts: ${s}`);
    for (const p of problems) console.error(`night-launch-parts: ${p}`);
    console.log(problems.length ? `night-launch-parts: ${problems.length} problem(s)` : "night-launch-parts: ok");
    return problems.length ? 1 : 0;
  }
  mkdirSync(PARTS_DIR, { recursive: true });
  for (const id of PART_IDS) writeFileSync(join(PARTS_DIR, `${id}.part.toml`), partText[id]());
  console.log(`wrote ${PART_IDS.map((i) => `${i}.part.toml`).join(", ")} to ${PARTS_DIR}`);
  return 0;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
