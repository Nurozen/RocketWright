// Evaluates the committed solid trees in the wasm32 build of rw-solid and
// prints a SHA-256 for each output, so the Rust test can require the same
// bytes natively (crates/rw-solid/tests/wasm_native.rs).
//
//   node scripts/solid-wasm-run.mjs <wasm_eval.wasm> <trees dir>
//
// The module is crates/rw-solid/examples/wasm_eval.rs, built by `make
// solid-wasm`; `make solid-wasm-test` runs the whole comparison. For every
// <name>.json in the trees directory, in name order, stdout gets two lines in
// sha256sum form:
//
//   <hex>  <name>.mesh   every bit of the evaluated f64 mesh and its measures
//   <hex>  <name>.stl    the binary STL file
//
// Each tree is evaluated twice: in an instance that has already evaluated
// every tree before it, and in a fresh one. Both must give the same bytes,
// so nothing an earlier evaluation left behind reaches a later one.
// A summary goes to stderr. Exit 1: a tree failed, or usage.
import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const HEAD_LEN = 16;
const STATUS_OK = 1;

function fail(message) {
  console.error(`solid-wasm-run: ${message}`);
  process.exit(1);
}

const [wasmPath, treesDir] = process.argv.slice(2);
if (!wasmPath || !treesDir) fail("usage: node scripts/solid-wasm-run.mjs <wasm_eval.wasm> <trees dir>");

const wasmBytes = readFileSync(wasmPath);
const module = new WebAssembly.Module(wasmBytes);
// No imports: nothing from the host (no clock, no randomness, no math) can
// reach the result.
const imports = WebAssembly.Module.imports(module);
if (imports.length > 0) fail(`the module has imports: ${JSON.stringify(imports)}`);

const newInstance = () => new WebAssembly.Instance(module, {}).exports;

/** One case through the module: JSON text in, the framed result out. */
function evaluate(exports, input) {
  const at = exports.rw_solid_input(input.length);
  new Uint8Array(exports.memory.buffer, at, input.length).set(input);
  const length = exports.rw_solid_run();
  // The memory may have grown: read the buffer again after the call.
  return new Uint8Array(exports.memory.buffer, exports.rw_solid_output(), length).slice();
}

const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");
const same = (a, b) => a.length === b.length && a.every((v, i) => v === b[i]);

const names = readdirSync(treesDir)
  .filter((file) => file.endsWith(".json"))
  .map((file) => file.slice(0, -".json".length))
  .sort();
if (names.length === 0) fail(`no trees in ${treesDir}`);

const shared = newInstance();
const lines = [];
const started = performance.now();
for (const name of names) {
  const input = readFileSync(join(treesDir, `${name}.json`));
  let out;
  let alone;
  try {
    out = evaluate(shared, input);
    alone = evaluate(newInstance(), input);
  } catch (error) {
    // A panic in the module is a trap here.
    fail(`${name}: the module trapped: ${error?.message ?? error}`);
  }
  if (!same(out, alone)) fail(`${name}: a fresh instance gives other bytes than one that has evaluated earlier trees`);
  if (out.length < HEAD_LEN) fail(`${name}: a result of ${out.length} bytes`);
  const view = new DataView(out.buffer, out.byteOffset, out.byteLength);
  const [status, first, second] = [0, 4, 8].map((offset) => view.getUint32(offset, true));
  if (out.length !== HEAD_LEN + first + second) fail(`${name}: bad framing`);
  const mesh = out.subarray(HEAD_LEN, HEAD_LEN + first);
  const stl = out.subarray(HEAD_LEN + first);
  if (status !== STATUS_OK) fail(`${name} did not evaluate: ${new TextDecoder().decode(mesh)}`);
  lines.push(`${sha256(mesh)}  ${name}.mesh`, `${sha256(stl)}  ${name}.stl`);
}
const ms = Math.round(performance.now() - started);

process.stdout.write(`${lines.join("\n")}\n`);
console.error(
  `solid-wasm-run: ${names.length} trees evaluated on wasm32, each in two instances ` +
    `(${wasmBytes.length}-byte module, Node ${process.version}, ${ms} ms)`,
);
