# NOTICE

RocketWright, Copyright (C) 2026 Cloud Gatherer Labs LLC, is free software:
you can redistribute it and/or modify it under the terms of the GNU Affero
General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version
(SPDX `AGPL-3.0-or-later`). The full text is in [`LICENSE`](LICENSE).

RocketWright is a clean-room implementation built from published literature
(NACA/NASA reports, theses, and papers). It contains no code copied or
translated from GPL or LGPL projects such as OpenRocket, openMotor, or JSBSim
(policy: [`docs/dev/clean-room.md`](docs/dev/clean-room.md)). The only
GPL-licensed material in the repository is test data derived from OpenRocket
(the parity goldens and case fixtures, credited under "Vendored code and data"
below), distributed under OpenRocket's GPL-3.0-or-later.

RocketWright makes use of facilities provided by the Open CASCADE Technology
software. The desktop app and the CLI kit link OpenCascade (LGPL-2.1 with the
Open CASCADE exception) as a library for STEP export. OpenCascade's source is
not in this repository, is not read to write RocketWright's code, and none of
it is copied into RocketWright's source. Where its source is and how to relink
RocketWright against a modified OpenCascade: "STEP kernel" below.

This file lists third-party code and data that RocketWright reuses or ships,
with its license and attribution. License texts the upstream licenses require
to be passed on are in [`LICENSES/`](LICENSES/), one file per upstream (NASA
CEA's are in `third_party/cea/`, the fonts' OFL texts beside the fonts). Add an
entry, and the license text if its license requires one, in the same change
that brings the material in.

## Ported source code

Files that port code keep a `// Ported from <project> (<license>) <path>` header.
Only permissively licensed projects (MIT, BSD, Apache-2.0) are ported.

| Project | License | Upstream | Used in |
|---|---|---|---|
| RocketPy | MIT (Copyright (c) 2018 Giovani Hidalgo Ceotto; [LICENSES/RocketPy-MIT.txt](LICENSES/RocketPy-MIT.txt)) | https://github.com/RocketPy-Team/RocketPy @ 9bd6ad3 | `crates/rw-geom/tests/frames_rocketpy.rs` (test oracle: fin rotation matrices, leading-edge placement, fin force, rail-button placement); `crates/rw-atmos/src/gravity.rs` (`somigliana`: WGS84 normal gravity with height correction); `crates/rw-atmos/tests/rocketpy_isa.rs` (test oracle: ISO 2533 ISA pressure, temperature, density, speed of sound, viscosity); `crates/rw-mass/src/motor.rs` (MM-09 motor-as-solid-cylinder inertia formula, `GenericMotor.propellant_I_11`); `crates/rw-sim/src/sixdof.rs` (6DOF structure from `Flight.u_dot`: Euler-parameter rotation matrix and rates, rotational equations with time-varying inertia, lift force/moment from `AeroSurface.compute_forces_and_moments`); `crates/rw-sim/tests/frames.rs` (test oracle: coast-phase `Flight.u_dot` transcription); `crates/rw-atmos/src/profile.rs` (tabulated pressure, temperature, and wind against geometric height, from `Environment.process_forecast_reanalysis`); `crates/rw-sim/tests/validation.rs` and `tests/validation/bella_lui/` (Bella Lui inputs from RocketPy's Bella Lui acceptance test); `scripts/validation/extract_era5.py` (bilinear interpolation and geopotential-to-geometric height, from `tools.bilinear_interpolation` and `Environment.process_forecast_reanalysis`) |
| three.js | MIT (Copyright © 2010-2026 three.js authors; [LICENSES/three.js-MIT.txt](LICENSES/three.js-MIT.txt)) | https://github.com/mrdoob/three.js @ r186 | `app/apps/web/src/fluid/mpm.ts` (the five-kernel MLS-MPM in TSL with fixed-point atomics, from the upstream example webgpu_compute_particles_fluid.html, which follows matsuoka-601/WebGPU-Ocean, MIT, Copyright (c) 2025 matsuoka-601, <https://github.com/matsuoka-601/WebGPU-Ocean> @ 3bd9327, [LICENSES/WebGPU-Ocean-MIT.txt](LICENSES/WebGPU-Ocean-MIT.txt); adapted to a tank SDF, a gravity vector, draining, and a density texture); `app/apps/web/src/fluid/surface.ts` (the object-space box ray setup of the upstream addon tsl/utils/Raymarching.js) |
| Lecturn | MIT (Copyright (c) 2026 T3 Tools Inc.; Copyright (c) 2026 Cloud Gatherer Labs LLC (Lecturn contributions); [LICENSES/Lecturn-MIT.txt](LICENSES/Lecturn-MIT.txt)) | https://github.com/Nurozen/lecturn @ 27ceac9 | `app/apps/server/src/mcp/http.ts`, `app/apps/server/src/broker/ViewportBroker.ts`, `providerInstanceEnabled` in `app/apps/server/src/lecturn/connection.ts` (designs rewritten in plain TS: the HTTP MCP route, now the live tools route Lecturn calls; viewport automation broker; the per-project provider-enabled rule, at the commit in `vendor/lecturn/PIN`). B17 removed the other ported files with the old chat engine (session registry, provider adapter, runtime instructions, chat timeline, composer, approval panel) |
| SolidCraft | MIT OR Apache-2.0, used here under MIT (Copyright (c) 2026 SolidCraft contributors; [LICENSES/SolidCraft-MIT.txt](LICENSES/SolidCraft-MIT.txt)) | https://github.com/tangency-labs/solidcraft @ 318a441 | `cad/crates/rw-cad/src/drag.rs` (how a dragged sketch is walked to the pointer, from the engine crate's sketch_drag.rs); `cad/crates/rw-cad/src/sketch_tools/` (where a sketch's curves are cut and lengthened, its corners rounded and cut off, its outlines offset, its curves mirrored and repeated, from the engine crate's sketch_modify.rs and sketch_pattern.rs) |

## Vendored code and data

| Component | Version | License | Location |
|---|---|---|---|
| NASA CEA (Chemical Equilibrium with Applications), Copyright (c) 2025 United States Government as represented by the Administrator of the National Aeronautics and Space Administration, <https://github.com/nasa/cea> @ 2f79a64 | 3.3.4 | Apache-2.0 (`third_party/cea/LICENSE.txt`, `third_party/cea/NOTICE.txt`) | `third_party/cea/` (source; built and statically linked by `crates/rw-cea-sys` with feature `cea`). Modified: docs, Python, MATLAB, and Excel bindings and agent/CI files removed; `patches/0001-bindc-libtype.patch` applied at build time (static `cea_bindc`). See `third_party/cea/ROCKETWRIGHT.md` |
| NASA CEA thermodynamic and transport databases (`thermo.inp`, `trans.inp`), NASA TP-2002-211556 | 3.3.4 | Apache-2.0 (with CEA) | `third_party/cea/data/`; compiled to `thermo.lib`/`trans.lib` at build time, never committed (`make kit` installs them in `dist/kit/share/rocketwright/cea/`). `data/thermo/*.rwtbl` are rocket-performance tables CEA computes from them (`cargo xtask tables`, M4.2) |
| NASA RP-1311 example inputs and reference outputs | 3.3.4 | Apache-2.0 (with CEA) | `third_party/cea/test/main_interface/`, `third_party/cea/samples/` (test oracle for `crates/rw-cea-sys/tests/{cea,rp1311}.rs`) |
| Lecturn server (`lecturn`) and embed helper (`@lecturn/embed`), Copyright (c) 2026 T3 Tools Inc.; Copyright (c) 2026 Cloud Gatherer Labs LLC (Lecturn contributions), <https://github.com/Nurozen/lecturn> @ the commit in `vendor/lecturn/PIN` (847fc19f3f) | 0.0.50 | MIT ([LICENSES/Lecturn-MIT.txt](LICENSES/Lecturn-MIT.txt)) | `vendor/lecturn/` (built by `scripts/vendor-lecturn.sh`; the `lecturn.tgz` and `lecturn-embed.tgz` tarballs and `patches/` are gitignored; the tarballs install into `app/` as `file:` dependencies; `patches/` holds Lecturn's patches for `@ff-labs/fff-node` 0.11.0 (MIT) and `node-pty` 1.2.0-beta.15 (MIT), applied by pnpm through `app/pnpm-workspace.yaml`; `lecturn-pack.json` is Lecturn's kit descriptor). The server's runtime dependencies install from npm under their own licenses (see below) |
| openrocket-database parts catalogs (`orc/*.orc`), <https://github.com/openrocket/openrocket-database> @ c2e7c29 | c2e7c29 | Apache-2.0 ([LICENSES/openrocket-database-Apache-2.0.txt](LICENSES/openrocket-database-Apache-2.0.txt); upstream has no NOTICE file) | `lib/presets/*.json` (converted by `scripts/presets/gen_presets.py`, which changes the format and drops unmapped parts; each file records its upstream file, revision, and license; see `lib/presets/README.md`). Compiled into the `rocketwright` binary by `crates/rw-project/src/presets.rs` |
| OpenRocket-derived test data: the B2 parity goldens, exported by the oracle harness from OpenRocket runs of seven example designs bundled with OpenRocket (`A simple model rocket.ork`, `3D printable nose cone and fins.ork`, `Clustered motors.ork`, `Tube fin rocket.ork`, `Dual parachute deployment.ork`, `Three stage low power rocket.ork`, `Two stage high power rocket.ork`), and the case fixtures re-authored from those goldens. OpenRocket, Copyright (C) 2007-2025 Sampo Niskanen and others, <https://github.com/openrocket/openrocket> @ 591c5e5f7b73 | 26.xx-SNAPSHOT | GPL-3.0-or-later, with OpenRocket's additional permission under GPL section 7 to convey covered works with non-compilable data files ([LICENSES/OpenRocket-GPL-3.0-or-later.txt](LICENSES/OpenRocket-GPL-3.0-or-later.txt), OpenRocket's `LICENSE.TXT` verbatim) | `tests/oracle/case<n>-generic.json`, `case<n>-generic.series.json`, `case<n>-original.json`, `case<n>.aero_sweep.json`, `case<n>.geometry.json`, `case<n>.provenance.json` (n = 1-7; numbers and component names only, see `tests/oracle/README.md`); `tests/oracle/denylist.or.txt` (OpenRocket class names, used only by the clean-room audit); `fixtures/case1/` to `fixtures/case7/` (generated from the goldens, see `fixtures/README.md`). No `.ork` file is committed. `make kit` copies OpenRocket's `A simple model rocket.ork` from an OpenRocket checkout, a generic-motor variant of it, and the case 1 golden into `dist/kit/data/` |
| RocketPy Bella Lui data: K828FJ thrust curve (`data/motors/aerotech/AeroTech_K828FJ.eng`) and filtered flight data (`data/rockets/EPFL_Bella_Lui/bella_lui_flight_data_filtered.csv`, EPFL Rocket Team, used with permission), <https://github.com/RocketPy-Team/RocketPy> @ 9bd6ad3 | 9bd6ad3 | MIT (Copyright (c) 2018 Giovani Hidalgo Ceotto; [LICENSES/RocketPy-MIT.txt](LICENSES/RocketPy-MIT.txt)) | `tests/validation/bella_lui/lib/motors/`, `tests/validation/bella_lui/flight_data.csv` |
| ERA5 hourly data on pressure levels (Hersbach et al. 2018, doi:10.24381/cds.bd0915c6), Kaltbrunn 2020-02-22 13:00 UTC, via RocketPy `data/weather/bella_lui_weather_data_ERA5.nc` | 2020-02-22 | Copernicus licence: contains modified Copernicus Climate Change Service information 2020. Neither the European Commission nor ECMWF is responsible for any use that may be made of the Copernicus information or data it contains | `tests/validation/bella_lui/era5_profile.csv` (extracted by `scripts/validation/extract_era5.py`) |
| DREV-TM-9703 Basic Finner range data: Tables VII, IX, and X, and the shot and Mach number of the 16 Table X models from Tables IV and VIII, of Dupuis, A. D. and Hathaway, W., "Aeroballistic Range Tests of the Basic Finner Reference Projectile at Supersonic Velocities", Defence Research Establishment Valcartier, August 1997 (DTIC ADA636861, <https://archive.org/details/DTIC_ADA636861>), transcribed as printed | 1997-08 | Approved for public release; distribution unlimited. Crown copyright, Canada | `tests/validation/basic_finner_drev/` (four CSV files, see `PROVENANCE.md` there; Tables IX and X are the references for `crates/rw-aero/tests/basic_finner_baseline.rs`) |
| NACA Report 1328 body-alone data: Tables I and II of Syvertson, C. A., and Dennis, D. H., "A Second-Order Shock-Expansion Method Applicable to Bodies of Revolution Near Zero Lift", 1957 (<https://ntrs.nasa.gov/citations/19930091011>), the experiment and second-order columns transcribed as printed | 1957 | Public domain (NACA, U.S. Government work); NTRS distribution PUBLIC | `tests/validation/naca_tr_1328/` (one CSV, see `PROVENANCE.md` there; the reference for the `tr_1328_tables_i_and_ii` test in `crates/rw-aero/src/supersonic/body.rs`) |
| NASA SP-3007 cone normal-force slope: Table 2 of Sims, J. L., "Tables for Supersonic Flow Around Right Circular Cones at Small Angle of Attack", 1964 (<https://ntrs.nasa.gov/citations/19640015103>), transcribed as printed | 1964 | Public domain (NASA, U.S. Government work); NTRS distribution PUBLIC | `tests/validation/nasa_sp_3007/` (one CSV, see `PROVENANCE.md` there) and the same values in `crates/rw-aero/src/supersonic/cone.rs` (model data) |

## Fonts and assets

| Asset | License | Location |
|---|---|---|
| Inter 4.1 (Regular, SemiBold), © 2016 The Inter Project Authors, <https://github.com/rsms/inter> | SIL OFL 1.1 (`crates/rw-cli/assets/fonts/OFL.txt`) | `crates/rw-cli/assets/fonts/`, `app/apps/web/public/fonts/`; Latin subsets (woff2, `Inter-OFL.txt` beside them) in `app/packages/ui/generated/fonts/` |
| JetBrains Mono 2.304 (Regular), © 2020 The JetBrains Mono Project Authors, <https://github.com/JetBrains/JetBrainsMono>, from the official release archive <https://github.com/JetBrains/JetBrainsMono/releases/download/v2.304/JetBrainsMono-2.304.zip> (sha256 in `app/packages/ui/fonts/PROVENANCE.md`) | SIL OFL 1.1 (`app/packages/ui/fonts/OFL.txt`) | `app/packages/ui/fonts/` (source); Latin subset (woff2, `JetBrainsMono-OFL.txt` beside it) in `app/packages/ui/generated/fonts/`, embedded in `app/packages/ui/generated/lecturn-theme.json` |
| Liberation Sans 2.x (Regular), digitized data © 2010 Google Corporation, © 2012 Red Hat, Inc., <https://github.com/liberationfonts>, unmodified | SIL OFL 1.1 ([LICENSES/LiberationSans-OFL-1.1.txt](LICENSES/LiberationSans-OFL-1.1.txt)) | Not in this repository: SolidCraft's sketch crate embeds it (`crates/sketch/assets/fonts/liberation-sans/` in the source `make cad-fetch` fetches), so the CAD worker contains it |
| SolidCraft Drawing Symbols: three glyphs of Adwaita Mono (© 2016 The Inter Project Authors, © 2015-2025 Renzhi Li, © 2025 Jamie Gravendeel, © 2025 Florian Müllner, <https://github.com/GNOME/adwaita-fonts> @ 51.0), renamed by SolidCraft and joined by a diameter sign of its own | SIL OFL 1.1 ([LICENSES/SolidCraftDrawingSymbols-OFL-1.1.txt](LICENSES/SolidCraftDrawingSymbols-OFL-1.1.txt)) | As above, from `crates/sketch/assets/fonts/drawing-symbols/` |
| RocketWright mark, wordmark, and 31 line icons: original artwork created for RocketWright, hand-authored SVG with no third-party icon set, embedded raster, or external reference (`app/apps/web/public/brand/PROVENANCE.md`) | AGPL-3.0-or-later (the project license) | `app/apps/web/public/brand/` |
| Desktop app icon: the RocketWright mark in `#61b5ad` on `#1b1e20`, a rasterization made for RocketWright from the same SVG mark (the 1024 px original and a 128 px downscale; the 128 px file's sha256 is `aea5f56195d77cb38a15958feaf4aaeaf32028d8a5ca2e828460a5fe647e2a65`) | AGPL-3.0-or-later (the project license) | `app/apps/desktop/assets/app-icon-1024.png` (packaged app icon), `app/apps/desktop/assets/app-icon-128.png` (Lecturn registration icon) |
| Studio environment panorama (2048×1024 LDR equirectangular): generated for RocketWright with Codex's built-in image-generation tool from a project prompt and resampled without cropping; no third-party image or stock source (`app/apps/web/public/env/PROVENANCE.md`) | AGPL-3.0-or-later (the project license) | `app/apps/web/public/env/` |

## Data downloaded on request

| Source | Terms | How it is used |
|---|---|---|
| [ThrustCurve](https://www.thrustcurve.org) motor data files (RASP `.eng`, RockSim `.rse`) and search results, through its public API | No data license is granted to RocketWright | Never in this repository and never bundled. When a user asks (`rw motor thrustcurve search\|fetch`, the `thrustcurve_search`/`thrustcurve_fetch` tools, Search ThrustCurve in the app), the user's machine downloads the file into that user's project (`lib/motors/`, recorded under `rocketwright.toml [lib.source]` with its ThrustCurve ids, page URL, and download time). RocketWright does not redistribute it |

## Rust and npm dependencies

Crate and package licenses are recorded by their own manifests
(`Cargo.lock`, `app/pnpm-lock.yaml`). Only MIT, Apache-2.0, BSD, BSL-1.0, ISC,
Zlib, CC0, Unlicense, MPL-2.0 (unmodified), and OFL (fonts) dependencies are
allowed, except the two proprietary agent-provider SDKs below. Both resolve in
`app/pnpm-lock.yaml`, neither is in this repository, and neither is part of a
RocketWright release build:

| Package | License | Where |
|---|---|---|
| `@anthropic-ai/claude-agent-sdk` 0.3.301 (and its platform packages) | Anthropic commercial terms (`SEE LICENSE IN README.md`) | Only `app/packages/bar-agent`, the bar-only package that `make bar-agent` (`scripts/bar/agent-loop.ts`) loads. The app does not depend on it and it is never shipped |
| `@cursor/sdk` 1.0.35 and `@cursor/sdk-<platform>` | Cursor SDK License: © Anysphere Inc., all rights reserved, use subject to Cursor's Terms of Service | A runtime npm dependency of the vendored `lecturn` server. It is not in this repository and is left out of RocketWright release builds (`EXCLUDE_CURSOR_SDK` in `scripts/desktop/package.ts`); Lecturn loads it only when present |

The ThrustCurve client in `rw-cli` uses `ureq` (MIT OR Apache-2.0) with
`rustls` (Apache-2.0 OR ISC OR MIT), `ring` (Apache-2.0 AND ISC), and
`rustls-platform-verifier` (MIT OR Apache-2.0), which checks certificates
with the operating system's trust store, so no root certificate bundle ships.
`Cargo.lock` also lists `webpki-root-certs` (CDLA-Permissive-2.0) as a
dependency of `rustls-platform-verifier` on targets RocketWright does not
build; it is not compiled into macOS or Linux builds.

### Part export kernel

`rw-solid` builds exported parts with the mesh boolean kernel `manifold-rust`,
a pure-Rust port of the Manifold library, and `rw-geom` and `rw-solid` take
their trigonometry from `libm` so every platform computes the same bits. Of
these crates `rw-wasm` links `libm` only, through `rw-geom`. The versions are
the ones `Cargo.lock` pins. BSL-1.0, the Boost Software License, is
permissive: it asks only that its text accompany copies of the source, and it
is allowed here for `clipper2-rust`.

| Crate | License | Upstream | Brought in by |
|---|---|---|---|
| `manifold-rust` 0.19.8 (pinned exactly, `parallel` feature off) | Apache-2.0 | <https://github.com/larsbrubaker/manifold-rust> | `crates/rw-solid/` |
| `clipper2-rust` 2.0.2 | BSL-1.0 | <https://github.com/larsbrubaker/clipper2-rust> | `manifold-rust` |
| `dashu-int` 0.5.1, `dashu-ratio` 0.5.1, `dashu-base` 0.5.1 | MIT OR Apache-2.0 | <https://github.com/cmpute/dashu> | `manifold-rust` |
| `num-modular` 0.6.5 | Apache-2.0 | <https://github.com/cmpute/num-modular> | `dashu-int` |
| `static_assertions` 1.1.0 | MIT OR Apache-2.0 | <https://github.com/nvzqz/static-assertions-rs> | `dashu-int` |
| `rustc-hash` 2.1.4 | Apache-2.0 OR MIT | <https://github.com/rust-lang/rustc-hash> | `manifold-rust` |
| `num-traits` 0.2.19, `cfg-if` 1.0.5, `rustversion` 1.0.23, `autocfg` 1.5.1 (already dependencies of other crates here) | MIT OR Apache-2.0 | their crates.io pages | `manifold-rust` and the crates above |
| `libm` 0.2.16 (default features off) | MIT | <https://github.com/rust-lang/compiler-builtins> | `crates/rw-geom/`, `crates/rw-solid/` |

### STEP kernel

STEP export is the cargo feature `step`, off by default for contributors and
on in every binary a release ships: the desktop app's `bin/rocketwright`
(`make package`) and the CLI kit's (`make kit`). With it, `crates/rw-occt-sys`
compiles a C++ shim written for RocketWright and links OpenCascade as a
library, static by default or shared with `RW_OCCT_LINK=shared`; releases
link it statically. OpenCascade's source is not in this repository:
`make occt` (`scripts/build-occt.sh`) fetches the release pinned in
`third_party/occt/PIN`, builds it unmodified, and installs its two licence
texts beside the libraries (`share/doc/opencascade/`). It is the one LGPL
component RocketWright links, an exception to the list above; none of its
code is copied into RocketWright's own source, and a build without the
feature contains none of it. Its licence texts, taken unchanged from the
pinned source archive, are
[LICENSES/OpenCascade-LGPL-2.1.txt](LICENSES/OpenCascade-LGPL-2.1.txt) and
[LICENSES/OpenCascade-LGPL-exception-1.0.txt](LICENSES/OpenCascade-LGPL-exception-1.0.txt);
the app (beside `bin/rocketwright`, `Contents/Resources/` on macOS) and the
kit (`LICENSES/`) ship them with this file.

| Component | Version | License | Upstream | Brought in by |
|---|---|---|---|---|
| Open CASCADE Technology (OCCT), Copyright (c) OPEN CASCADE SAS | 8.0.2 (tag `V8_0_2`, commit `83f9abe9477af36e4ca218e1468068aed052779f`) | LGPL-2.1-only with the Open CASCADE exception 1.0 (upstream `LICENSE_LGPL_21.txt`, `OCCT_LGPL_EXCEPTION.txt`) | <https://github.com/Open-Cascade-SAS/OCCT> | `crates/rw-occt-sys/` with feature `step` |
| `cc` 1.8.0, with `shlex` 2.0.1 and `find-msvc-tools` 0.1.14 (build-time only; already build dependencies of `blake3`) | MIT OR Apache-2.0 | <https://github.com/rust-lang/cc-rs> | `crates/rw-occt-sys/build.rs` |

#### OpenCascade's source and relinking

The OpenCascade in a RocketWright release is the unmodified upstream
release named in `third_party/occt/PIN` at the release's tag: today tag
`V8_0_2`, commit `83f9abe9477af36e4ca218e1468068aed052779f` of
<https://github.com/Open-Cascade-SAS/OCCT>. That commit is the exact
corresponding source. Each release publishes it beside its binaries, from
the same release page, as the asset `opencascade-V8_0_2-source.tar.gz`
(listed in the release's `SHA256SUMS`): GitHub's archive of the tag that the
PIN records
(<https://github.com/Open-Cascade-SAS/OCCT/archive/refs/tags/V8_0_2.tar.gz>,
sha256 `4b3ecaa559cd4f772a8a763668ca692bf79a36b05c41e8871139eb8d4625de9c`),
or, should GitHub no longer serve those bytes, `git archive` of the pinned
commit. Before publishing, the release job checks that each OpenCascade
build in the release was of that pinned, unmodified source;
`scripts/build-occt.sh source <dir>` writes the same archive.
`scripts/build-occt.sh` is the complete build recipe (configure options,
compiler flags, the toolkits built), and each install records them in
`BUILD_INFO` (the release jobs print it in their logs). RocketWright's own source, the C++ shim included, is public
under AGPL-3.0-or-later at <https://github.com/Nurozen/RocketWright>; the
release tag `v<version>` is the source of that release.

To run RocketWright with a modified OpenCascade (LGPL-2.1 section 6):

1. Check out RocketWright at the release tag and build your OpenCascade
   with the release's configuration:
   `RW_OCCT_SOURCE=<your source tree> RW_OCCT_ROOT=<root> scripts/build-occt.sh static`
   (or `shared`). Keep your source tree outside `third_party/occt/build/`
   and outside `<root>/static` and `<root>/shared`: the script clears and
   replaces those folders, so it refuses a tree inside them (a copy kept
   with `RW_OCCT_KEEP_BUILD=1` included) before it touches anything. Start
   from the release's source asset, or from
   `scripts/build-occt.sh source <dir>`, unpacked in a folder of your own.
   It configures your tree with the options the release
   used, installs into `<root>/static` with upstream's Unix layout
   (`include/opencascade/`, `lib/`), and records the build as modified in
   `<root>/static/BUILD_INFO`. To run CMake yourself instead, the `options=`
   line of a `BUILD_INFO` is shell-quoted:
   `eval "set -- $(sed -n 's/^options=//p' BUILD_INFO)"`, then
   `cmake -S <your source tree> -B <build> "$@" -DINSTALL_DIR=<root>/static`,
   `cmake --build <build>` and `cmake --install <build>`.
2. Relink: `RW_OCCT_ROOT=<root> cargo build --release -p rw-cli --features
   step --bin rocketwright` (the kit's binary: `--features cea,step`; add
   `RW_OCCT_LINK=shared` to load OpenCascade as shared libraries instead,
   placed beside the binary).
3. Replace `bin/rocketwright` in the kit, or
   `RocketWright.app/Contents/Resources/bin/rocketwright` in the app (on
   Linux, the AppImage's `resources/bin/rocketwright` after
   `--appimage-extract`). A changed macOS app must be signed again to open;
   an ad-hoc signature is enough on your own Mac:
   `codesign --force --deep --sign - RocketWright.app`.

### CAD kernel

Custom parts are built by a separate worker program, compiled from the cargo
workspace in `cad/` (`make cad-worker`). It links SolidCraft's kernel, sketch
and document crates and, under them, the B-rep kernel SolidCore. Their source
is not in this repository: `make cad-fetch` (`scripts/cad/fetch.sh`) fetches
the commit pinned in `third_party/solidcraft/PIN` and applies the changes in
`third_party/solidcraft/patches/`, each of which states its reason. The
`rocketwright` binary and the WASM build contain none of it.

SolidCraft's name, mark and interface icons are under a brand licence of
their own (upstream `LICENSE-BRAND`) and are not used: the one such file among
these crates, the application mark, is left out of the fetch.

| Component | Version | License | Upstream | Brought in by |
|---|---|---|---|---|
| SolidCraft (`solidcraft-*` crates), Copyright (c) 2026 SolidCraft contributors | 0.79.0 (tag `v0.79.0`, commit `5aa5a2321c2b3c37799ce69174d7ccbf438618ff`), modified by the patches | MIT OR Apache-2.0 ([LICENSES/SolidCraft-MIT.txt](LICENSES/SolidCraft-MIT.txt), upstream's notice in [LICENSES/SolidCraft-NOTICE.txt](LICENSES/SolidCraft-NOTICE.txt)) | <https://github.com/tangency-labs/solidcraft> | `cad/crates/rw-cad/` |
| SolidCore (`solidcore*` and `cad-*` crates), Copyright (c) 2026 The solidcore contributors: a Rust port of the SMLib and SM_API parts of USD BRep, Copyright (c) 2020-2026 NVIDIA CORPORATION & AFFILIATES | 1.0.1 (in the same commit, under `solidcore/`), modified by the patches | Apache-2.0 ([LICENSES/SolidCore-Apache-2.0.txt](LICENSES/SolidCore-Apache-2.0.txt), [LICENSES/SolidCore-NOTICE.txt](LICENSES/SolidCore-NOTICE.txt)) | <https://github.com/tangency-labs/solidcraft> | SolidCraft |
| untessellator-rs, a Rust port of the Untessellator, Copyright (c) 2026 Derek Van Allen and the Untessellator contributors, Copyright (c) 2026 CNCKitchen (Stefan Elitz) | 0.4.0 | MIT ([LICENSES/Untessellator-MIT.txt](LICENSES/Untessellator-MIT.txt)) | <https://github.com/romanjumper/untessellator-rs> | SolidCraft (`crates/feature-mesh-fit/src/untessellator/`) |
| scx-cadir-model, plain data types for a body, Copyright (c) 2026 The solidcorex contributors, parts derived from SolidCore and, through it, from USD BRep, Copyright (c) 2020-2026 NVIDIA CORPORATION & AFFILIATES | 0.5.0 | Apache-2.0 ([LICENSES/SolidCore-Apache-2.0.txt](LICENSES/SolidCore-Apache-2.0.txt), [LICENSES/Scx-NOTICE.txt](LICENSES/Scx-NOTICE.txt)) | <https://github.com/tangency-labs/scx> | SolidCraft (`crates/kernel-api/`) |

The other crates the worker links are recorded in `cad/Cargo.lock`. Each may be
used under a license in the list above, except that `unicode-ident`, which
only the build's macros run, adds Unicode-3.0 for its tables.
