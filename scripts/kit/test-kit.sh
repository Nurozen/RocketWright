#!/usr/bin/env bash
# Kit smoke test (`make kit` runs it last): the kit's own binary, with no
# RW_CEA_DATA and no repository paths, designs a custom-propellant engine
# through native CEA, finding the databases at <kit>/share/rocketwright/cea/,
# and exports a STEP part (D16: the kit carries the STEP backend).
#
#   scripts/kit/test-kit.sh [<kit dir>]   (default dist/kit)
#
# The engine is the research vehicle's demo engine with CEA species names
# (N2O(L)/IPA(L)), which no shipped table covers. Checks: exit 0, thermo
# `cea:native N2O(L)/IPA(L)`, a positive c*, chamber temperature, and burn
# time, and c* within 0.5% of the committed n2o-ipa table at the same point.
# STEP: the printable kit's fins written as an AP214 file with one solid, its
# faces counted, nothing on stderr; and the OpenCascade licence texts in
# <kit>/LICENSES/. CAD: the CLI finds the worker beside itself and its kernel works.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd -P)
kit=$(cd "${1:-$root/dist/kit}" && pwd -P)
rw=$kit/bin/rw
die() { echo "kit test: $*" >&2; exit 1; }

[ -x "$rw" ] || die "no $rw"
for f in thermo.lib trans.lib; do
  [ -f "$kit/share/rocketwright/cea/$f" ] || die "missing $kit/share/rocketwright/cea/$f"
done
case "$("$rw" --version)" in *cea*) ;; *) die "$rw was built without --features cea ($("$rw" --version))" ;; esac
case "$("$rw" --version)" in *step*) ;; *) die "$rw was built without --features step ($("$rw" --version))" ;; esac
for f in OpenCascade-LGPL-2.1.txt OpenCascade-LGPL-exception-1.0.txt; do
  [ -s "$kit/LICENSES/$f" ] || die "missing $kit/LICENSES/$f (OpenCascade's licence, R9.10)"
done
case "$("$rw" --version)" in *doubles*) die "$rw was built with doubles" ;; esac

work=$(mktemp -d /tmp/rw-kit-test.XXXXXX)
trap 'rm -rf "$work"' EXIT
cp -R "$root/fixtures/research-vehicle" "$work/p"
demo=$work/p/engines/demo.rw.toml
grep -q 'propellants = { oxidizer = "n2o", fuel = "ethanol" }' "$demo" || die "unexpected $demo"
sed -e 's/propellants = { oxidizer = "n2o", fuel = "ethanol" }/propellants = { oxidizer = "N2O(L)", fuel = "IPA(L)" }/' \
    -e 's/fluid = "n2o"/fluid = "N2O(L)"/' -e 's/fluid = "ethanol"/fluid = "IPA(L)"/' "$demo" >"$work/p/engines/native.rw.toml"
sed -e 's/"N2O(L)"/"n2o"/g' -e 's/"IPA(L)"/"ipa"/g' "$work/p/engines/native.rw.toml" >"$work/p/engines/tabled.rw.toml"

# A clean environment: only PATH and HOME, run from outside the repository.
run() { (cd "$work" && env -i PATH=/usr/bin:/bin HOME="$work" RW_OFFLINE=1 "$rw" --json --project "$work/p" "$@"); }
native=$(run engine design native) || die "rw engine design native failed: $native"
tabled=$(run engine design tabled) || die "rw engine design tabled failed: $tabled"

node -e '
const [native, tabled] = process.argv.slice(1).map((s) => JSON.parse(s.slice(s.indexOf("{"))));
const fail = (m) => { console.error("kit test: " + m); process.exit(1); };
const d = native.design;
if (d.thermo !== "cea:native N2O(L)/IPA(L)") fail("thermo is " + d.thermo);
const s = d.sizing;
for (const k of ["c_star", "chamber_temperature", "cf_vac"]) if (!(s[k] > 0)) fail(k + " = " + s[k]);
if (!(d.blowdown.burn_time > 1)) fail("burn_time = " + d.blowdown.burn_time);
if (tabled.design.thermo !== "table:n2o-ipa") fail("tabled thermo is " + tabled.design.thermo);
const rel = Math.abs(s.c_star - tabled.design.sizing.c_star) / s.c_star;
if (!(rel < 5e-3)) fail("c* native " + s.c_star + " vs table " + tabled.design.sizing.c_star);
console.log("kit test: ok: N2O(L)/IPA(L) through native CEA: c* " + s.c_star.toFixed(1) + " m/s, Tc " +
  s.chamber_temperature.toFixed(0) + " K, burn " + d.blowdown.burn_time.toFixed(2) + " s (table c* within " + (rel * 100).toFixed(2) + "%)");
' "$native" "$tabled"

# CAD: the worker beside the CLI (found through the `rw` link), with no RW_CAD_WORKER.
doctor=$(cd "$work" && env -i PATH=/usr/bin:/bin HOME="$work" "$rw" cad doctor) \
  || die "rw cad doctor failed: $doctor"
echo "kit test: ok: CAD worker: $doctor"

# STEP (D16): a part of the printable kit, written inside a temp copy of it.
cp -R "$root/fixtures/printable-kit" "$work/kit"
step_json=$(cd "$work" && env -i PATH=/usr/bin:/bin HOME="$work" RW_OFFLINE=1 "$rw" --json --project "$work/kit" \
  export step "$work/kit/out/fins.step" --component fins 2>"$work/step.err") \
  || die "rw export step failed: $step_json $(cat "$work/step.err")"
[ ! -s "$work/step.err" ] || die "rw export step wrote to stderr: $(cat "$work/step.err")"
head -1 "$work/kit/out/fins.step" | grep -q '^ISO-10303-21;' || die "out/fins.step is not a STEP file"
grep -q "FILE_SCHEMA(('AUTOMOTIVE_DESIGN" "$work/kit/out/fins.step" || die "out/fins.step is not AP214"
node -e '
const out = JSON.parse(process.argv[1]);
const fail = (m) => { console.error("kit test: " + m); process.exit(1); };
const s = out.solids ?? [];
if (s.length !== 1 || s[0].name !== "fins") fail("STEP solids are " + JSON.stringify(s.map((x) => x.name)));
if (!(s[0].faces > 0)) fail("STEP faces = " + s[0].faces);
console.log("kit test: ok: STEP export of the printable kit fins: " + out.bytes + " bytes, " + s[0].faces + " faces, " +
  s[0].volume_mm3 + " mm^3");
' "$step_json"
