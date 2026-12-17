// The upstream side of `make kernel-diff` (R7.8): runs the programs that
// crates/rw-solid/examples/kernel_diff.rs printed through the upstream C++
// Manifold kernel (the manifold-3d npm build) and compares the measures.
// scripts/kernel-diff/run.sh fetches the kernel and says why this exists.
//
//   node scripts/kernel-diff/compare.mjs <manifold.js> <rw.json>
//
// A program is a tree of `mesh` leaves under `transform`, `union`,
// `difference` and `intersection` nodes. It is evaluated as rw-solid's
// kernel adapter does (crates/rw-solid/src/mesh/kernel.rs): every boolean a
// left fold, each step forced, every status read. Then, per tree:
//
//   volume, area   relative difference at most REL
//   bbox           every coordinate within BOX_MM
//   shells         equal: upstream's connected components (decompose) against
//                  rw-solid's boundary shells; rw-solid's `parts` merges a
//                  shell sealed inside another, which upstream has no word for
//   leaves         rw-solid's own evaluation of the tree with f64 leaf meshes
//                  against the tree as export evaluates it, within REL, so a
//                  difference is the kernel's and not the harness's
//
// Prints a table to stdout. Exit 1: a tree differs or failed on either side;
// 2: usage.
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

// Same leaf meshes on both sides, so these bound the kernels' arithmetic,
// not sampling: the spike's largest volume difference over 454 outputs was
// 5.9e-11 relative.
const REL = 1e-9;
const BOX_MM = 1e-9;

const [modulePath, rwPath] = process.argv.slice(2);
if (!modulePath || !rwPath) {
  console.error("usage: node scripts/kernel-diff/compare.mjs <manifold.js> <rw.json>");
  process.exit(2);
}
const Module = (await import(pathToFileURL(modulePath).href)).default;
const wasm = await Module();
wasm.setup();
const { Manifold, Mesh } = wasm;

/** Column-major 4x4, as `transform` takes it, of a row-major 3x4. */
const mat4 = (m) => [0, 1, 2, 3].flatMap((c) => [m[0][c], m[1][c], m[2][c], c === 3 ? 1 : 0]);

/** Evaluates a program node; every manifold made is pushed to `made`. */
function build(node, made) {
  const keep = (m, what) => {
    made.push(m);
    const status = String(m.status()); // also forces a deferred boolean
    if (status !== "NoError") throw new Error(`${node.id}: ${what}: ${status}`);
    return m;
  };
  const [kind, arg] = Object.entries(node.op)[0];
  const fold = (first, rest, step, what) =>
    rest.reduce((acc, n, i) => keep(step(acc, build(n, made)), `${what} after operand ${i + 2}`), first);
  switch (kind) {
    case "mesh": {
      const mesh = new Mesh({
        numProp: 3,
        vertProperties: Float32Array.from(arg.positions.flat()),
        triVerts: Uint32Array.from(arg.triangles.flat()),
      });
      return keep(new Manifold(mesh), "the imported mesh");
    }
    case "transform":
      return keep(build(arg.child, made).transform(mat4(arg.m)), "the moved solid");
    case "union":
      return fold(build(arg[0], made), arg.slice(1), (a, b) => a.add(b), "the union");
    case "intersection":
      return fold(build(arg[0], made), arg.slice(1), (a, b) => a.intersect(b), "the intersection");
    case "difference":
      return fold(build(arg.base, made), arg.cutters, (a, b) => a.subtract(b), "the difference");
    default:
      throw new Error(`${node.id}: a \`${kind}\` node; the example replaces every leaf with a mesh`);
  }
}

function upstream(program) {
  const made = [];
  try {
    const m = build(program, made);
    if (m.isEmpty()) throw new Error("the solid has no volume");
    const parts = m.decompose();
    made.push(...parts);
    const box = m.boundingBox();
    return { volume: m.volume(), area: m.surfaceArea(), min: box.min, max: box.max, shells: parts.length };
  } finally {
    for (const m of made) m.delete();
  }
}

const rel = (a, b) => Math.abs(a - b) / Math.max(Math.abs(a), Math.abs(b), Number.MIN_VALUE);
const e = (x) => (x === 0 ? "0" : x.toExponential(1));

const doc = JSON.parse(readFileSync(rwPath, "utf8"));
const header = ["tree", "volume mm^3", "d volume", "d area", "d bbox mm", "shells rw/up", "leaves", "result"];
const rows = [];
let failed = 0;
for (const t of doc.trees) {
  let row;
  try {
    if (t.error) throw new Error(`rw-solid: ${t.error}`);
    const up = upstream(t.program);
    const dv = rel(t.rw.volume, up.volume);
    const da = rel(t.rw.area, up.area);
    const db = Math.max(...[0, 1, 2].flatMap((k) => [Math.abs(t.rw.min[k] - up.min[k]), Math.abs(t.rw.max[k] - up.max[k])]));
    const dl = Math.max(rel(t.leaves.volume, t.tree.volume), rel(t.leaves.area, t.tree.area));
    const bad = [
      dv > REL && "volume",
      da > REL && "area",
      !(db <= BOX_MM) && "bbox",
      t.rw.shells !== up.shells && "shells",
      dl > REL && "leaves",
    ].filter(Boolean);
    row = [t.name, t.rw.volume.toFixed(4), e(dv), e(da), e(db), `${t.rw.shells}/${up.shells}`, e(dl), bad.length ? `DIFF ${bad.join(",")}` : "ok"];
    if (bad.length) failed++;
  } catch (error) {
    failed++;
    row = [t.name, "", "", "", "", "", "", `FAIL ${error?.message ?? error}`];
  }
  rows.push(row);
}
const widths = header.map((h, i) => Math.max(h.length, ...rows.map((r) => r[i].length)));
const line = (r) => r.map((c, i) => (i === r.length - 1 ? c : c.padEnd(widths[i]))).join("  ");
console.log([line(header), ...rows.map(line)].join("\n"));
console.log(
  `kernel-diff: ${doc.trees.length - failed} of ${doc.trees.length} trees agree with upstream Manifold ` +
    `(volume and area within ${e(REL)} relative, bbox within ${e(BOX_MM)} mm, same shell count)`,
);
process.exit(failed ? 1 : 0);
