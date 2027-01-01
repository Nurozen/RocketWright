# RocketWright task runner. See docs/dev/environment.md.
# Homebrew's cargo shadows rustup's and cannot add targets, so ~/.cargo/bin wins.
PATH := $(HOME)/.cargo/bin:$(PATH)
export PATH
# Some agent shells export ELECTRON_RUN_AS_NODE=1, which turns Electron into plain Node.
unexport ELECTRON_RUN_AS_NODE
# Keep build dirs small: many agent worktrees build at once on one disk.
export CARGO_INCREMENTAL ?= 0
export CARGO_PROFILE_DEV_DEBUG ?= 0
export CARGO_PROFILE_TEST_DEBUG ?= 0
SHELL := /bin/bash
# macOS make 3.81 resolves simple recipe commands with its *startup* PATH (the
# export above only reaches child processes), so call rustup's cargo by path.
# Where rustup lives elsewhere (GitHub's macOS runners), use the cargo on PATH.
CARGO := $(or $(wildcard $(HOME)/.cargo/bin/cargo),$(shell command -v cargo))
export CARGO

PNPM := pnpm --dir app

# ---- determinism on one shared machine (R1.3, GATE-flake) ----------------------
# Concurrent load (other worktrees building, parallel pnpm suites) used to make
# `make check` flaky: SIGKILLed Rust test binaries, E0463 in docs-check, and a
# nested `cargo run` in the rw-wasm I4 test failing with no stderr. So: cap
# parallelism, build the `rocketwright` binaries once up front, and hand their
# paths to every consumer through env (no nested cargo inside test stages).
#   CARGO_BUILD_JOBS   rustc jobs per cargo invocation (cargo -j)
#   RUST_TEST_THREADS  test threads per Rust test binary
#   PNPM_TEST_JOBS     packages `pnpm -r test` runs at once (--workspace-concurrency)
# Each package's `test` script passes `--fsModuleCachePath node_modules/.vitest-cache`
# (package-local): vitest 5 defaults to one cache at app/node_modules, and parallel
# runs that clear it on a lockfile change race (ENOTEMPTY rmdir).
export CARGO_BUILD_JOBS ?= 6
export RUST_TEST_THREADS ?= 4
PNPM_TEST_JOBS ?= 2
PNPM_TEST := $(PNPM) -r --workspace-concurrency=$(PNPM_TEST_JOBS)
# The workspace target dir (CARGO_TARGET_DIR wins) and the two sidecar builds,
# each copied to its own path because cargo writes both feature sets to
# target/debug/rocketwright (and `cargo test -p rw-cli` leaves the `doubles`
# one there through the dev-dependency):
#   RW_PLAIN_BIN    no doubles: `make dev`, the desktop default
#                   (apps/desktop/src/backend.ts), docs-check, seed-fixture,
#                   bar-visual, bar-live. `xtask audit` fails if it has doubles.
#   RW_DOUBLES_BIN  `--features doubles`: the TS suites and e2e only.
RW_TARGET = $(abspath $(or $(CARGO_TARGET_DIR),target))
RW_DEBUG_BIN = $(RW_TARGET)/debug/rocketwright
RW_PLAIN_BIN = $(RW_TARGET)/rw-plain/rocketwright
RW_DOUBLES_BIN = $(RW_TARGET)/rw-doubles/rocketwright
RW_STEP_BIN = $(RW_TARGET)/rw-step/rocketwright
#   RW_SHIPPED_BIN  the optimised build the desktop app ships. Judge time with
#                   this one only: the others add several times as much to
#                   every call.
RW_SHIPPED_BIN = $(RW_TARGET)/release/rocketwright
# $(call install_bin,<dest>,<want doubles: yes|no>[,<feature it must name>]):
# copies the fresh target/debug build to <dest> atomically, after checking its
# --version names (or does not name) `doubles`, and names the third argument
# when one is given, so a concurrent cargo build of another feature set
# cannot slip in.
define install_bin
	@v=$$("$(RW_DEBUG_BIN)" --version) || exit 1; \
	case "$$v" in *doubles*) has=yes ;; *) has=no ;; esac; \
	if [ "$$has" != "$(2)" ]; then echo "make: $(RW_DEBUG_BIN) is '$$v' (want doubles=$(2)); rerun" >&2; exit 1; fi; \
	if [ -n "$(3)" ]; then case "$$v" in *"$(3)"*) ;; *) echo "make: $(RW_DEBUG_BIN) is '$$v' (want $(3)); rerun" >&2; exit 1 ;; esac; fi; \
	mkdir -p "$(dir $(1))" && cp "$(RW_DEBUG_BIN)" "$(1).tmp.$$$$" && mv -f "$(1).tmp.$$$$" "$(1)"
endef

# Lecturn isolation (B8): every dev, e2e and bar run points Lecturn at temp
# dirs and never at ~/.lecturn: LECTURN_HOME (where a user's Lecturn server
# would be found) and RW_LECTURN_BASE_DIR (the Lecturn sidecar's state, so
# fixtures can be imported and `lecturn pair --base-dir` can target it).
# Values already in the env win. `$(lecturn_env)` makes one fresh pair per
# make run under /tmp (kept for inspection) and expands to the assignments;
# e2e alone adds LECTURN_TEST_PROVIDERS=1 (Lecturn's scripted test provider).
define lecturn_env
$(if $(or $(RW_LECTURN_TMP),$(and $(LECTURN_HOME),$(RW_LECTURN_BASE_DIR))),,$(eval RW_LECTURN_TMP := $(shell mktemp -d /tmp/rw-lecturn.XXXXXX)))LECTURN_HOME="$${LECTURN_HOME:-$(RW_LECTURN_TMP)/home}" RW_LECTURN_BASE_DIR="$${RW_LECTURN_BASE_DIR:-$(RW_LECTURN_TMP)/base}"
endef

.PHONY: help env-check check check-fast check-rust check-ts check-cea schema schema-check merge-gate audit docs-check test-gpu \
	e2e wasm dev bombadil bombadil-replay bombadil-campaign parity cea-tables cea-data seed-fixture \
	bar bar-visual bar-parity bar-agent bar-cad bar-cad-live bar-cad-check cad-pin-evidence cad-sync-gate bar-live bar-b2-live kit package bin-plain bin-doubles bin-step bin-shipped vendor-lecturn

help:
	@echo "targets: env-check check check-fast check-cea schema schema-check merge-gate audit docs-check e2e wasm test-gpu dev bombadil parity cad-worker cad-test cad-e2e cad-bench"
	@echo "         cea-tables cea-data seed-fixture bar bar-visual bar-parity bar-agent bar-cad bar-cad-live bar-cad-check cad-pin-evidence cad-sync-gate bar-live bar-b2-live kit package vendor-lecturn"

env-check:
	@scripts/env-check.sh

# ---- gates (D16) -------------------------------------------------------------
# Stage 0 (M1.2): Rust fmt/clippy/test/audit + pnpm typecheck/lint/test.
# Lint is oxlint (app/.oxlintrc.json) over every package plus app/e2e and
# scripts/; `lint:self-test` fails if app/lint-fixtures/planted.ts stops failing.
# Stage 2 (M1.9): `make wasm` runs between the Rust and TS halves, because
# @rw/rw-wasm typechecks and tests against the generated pkg/.
# Stage 1 (M1.6): `schema-check` fails on drift between the Rust types,
# schema/, and app/packages/contracts/src/generated/ (invariant I3).
# Stage 3 (M1.18): `make e2e` (Playwright/Electron, incl. b4a.spec.ts) in
# `check` and `merge-gate`. Stage 4 (RL2): `check-cea` in `check` only (not
# `check-fast`/`merge-gate`): it builds the vendored NASA CEA from source.
check-rust:
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings
	$(CARGO) test --workspace
	$(CARGO) test -p rw-liquid --features acceptance
	$(MAKE) check-scripts
	$(MAKE) audit
	$(MAKE) docs-check

# The plain CLI (no doubles) at RW_PLAIN_BIN, as `make dev`, the desktop app,
# docs-check, and `rw` users run it.
bin-plain:
	$(CARGO) build -q -p rw-cli --bin rocketwright
	$(call install_bin,$(RW_PLAIN_BIN),no)

# The plain CLI with the STEP backend (`--features step`, R9.9) at
# RW_STEP_BIN, for the STEP bar captures and anything that exports STEP.
# Needs the OpenCascade install `make occt` builds; fails unless --version
# names `step`.
bin-step:
	$(CARGO) build -q -p rw-cli --features step --bin rocketwright
	$(call install_bin,$(RW_STEP_BIN),no,step)

# The `doubles` CLI at RW_DOUBLES_BIN, which every TS suite and e2e spec
# shares through RW_SIDECAR_BIN (their own cargo fallbacks only run outside make),
# and beside it the stand-in CAD worker for the specs with custom parts, which
# name it in RW_CAD_WORKER: the CLI never picks it up by itself.
bin-doubles:
	$(CARGO) build -q -p rw-cli --features doubles --bin rocketwright --bin rw-cad-worker-stand-in
	$(call install_bin,$(RW_DOUBLES_BIN),yes)
	@to="$(dir $(RW_DOUBLES_BIN))rw-cad-worker-stand-in"; cp "$(dir $(RW_DEBUG_BIN))rw-cad-worker-stand-in" "$$to.tmp.$$$$" && mv -f "$$to.tmp.$$$$" "$$to"

# TS halves get the prebuilt sidecar; an explicit RW_SIDECAR_BIN wins. app/
# installs the vendored Lecturn tarballs, so vendor-lecturn comes first.
check-ts: vendor-lecturn bin-doubles
	$(PNPM) -r typecheck
	$(PNPM) run lint
	$(PNPM) run lint:self-test
	RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_DOUBLES_BIN)}" $(PNPM_TEST) test
	$(PNPM) run bar:typecheck
	$(PNPM) exec tsc -p bombadil/tsconfig.json
	$(PNPM) run bar:test
	$(PNPM) run bar:lint-checklists

# Regenerates schema/ and the TS contracts from the Rust types.
schema:
	$(CARGO) xtask schema
	$(PNPM) --filter @rw/contracts gen

schema-check: vendor-lecturn
	$(CARGO) xtask schema --check
	$(PNPM) --filter @rw/contracts gen:check

# Vendored Lecturn (plan B7, docs/dev/environment.md): scripts/vendor-lecturn.sh
# builds the server and @lecturn/embed at vendor/lecturn/PIN in a temporary
# Lecturn worktree, smoke-tests the kit (clean install, Electron as node,
# app.asar) and fails on theme drift (decision 14); then app/ installs the
# tarballs. Re-runs when PIN, the script or the theme file changes (the stamp
# records the vendored commit). LECTURN_REPO=<dir> names the Lecturn
# checkout; FORCE=1 rebuilds.
#   LECTURN_INSTALL=update  (default) `pnpm update lecturn @lecturn/embed`: a
#                           plain install skips a same-version tarball whose bytes changed
#   LECTURN_INSTALL=frozen  (default when CI is set) `pnpm install --frozen-lockfile`:
#                           the lockfile is authoritative, and the script has already
#                           checked the rebuilt tarballs against it
#   LECTURN_INSTALL=none    tarballs only (the CI kit job)
LECTURN_INSTALL ?= $(if $(CI),frozen,update)
LECTURN_STAMP := vendor/lecturn/.stamp
vendor-lecturn: $(LECTURN_STAMP)
# FORCE=1 also makes the stamp out of date.
.PHONY: vendor-lecturn-force
vendor-lecturn-force:
$(LECTURN_STAMP): vendor/lecturn/PIN scripts/vendor-lecturn.sh app/packages/ui/generated/lecturn-theme.json $(if $(FORCE),vendor-lecturn-force)
	scripts/vendor-lecturn.sh
	@case "$(LECTURN_INSTALL)" in \
	  update) echo "$(PNPM) update lecturn @lecturn/embed"; $(PNPM) update lecturn @lecturn/embed ;; \
	  frozen) echo "$(PNPM) install --frozen-lockfile"; $(PNPM) install --frozen-lockfile ;; \
	  none) ;; \
	  *) echo "make: LECTURN_INSTALL must be update, frozen or none" >&2; exit 2 ;; \
	esac

# OpenCascade for the `step` feature (R9.9): scripts/build-occt.sh fetches the
# pristine upstream source pinned in third_party/occt/PIN (tarball checked by
# sha256, else the pinned commit by git) and builds it into one prefix per
# link kind under RW_OCCT_ROOT, the one variable the linking build scripts
# read. Needs a C++17 compiler and cmake; nothing else in the repo needs this
# target. The script decides what is current: each prefix's .stamp holds its
# key (the pin plus every configure option), and a kind whose key matches is
# a no-op. The stamps are not make targets, so RW_OCCT_ROOT may hold spaces
# (make splits target names on them); every recipe here quotes it.
#   OCCT_KINDS=static   build one kind (default: static shared)
#   FORCE=1             rebuild
RW_OCCT_ROOT ?= $(CURDIR)/third_party/occt/install
OCCT_KINDS ?= static shared
.PHONY: occt check-scripts
occt:
	RW_OCCT_ROOT="$(RW_OCCT_ROOT)" $(if $(FORCE),FORCE=1) scripts/build-occt.sh $(OCCT_KINDS)

# The CAD worker (cad/, a cargo workspace of its own on its own compiler):
# scripts/cad/fetch.sh puts the SolidCraft source pinned in
# third_party/solidcraft/PIN, patched, in third_party/solidcraft/src, and does
# nothing when it is there already. The first cad-worker build compiles the
# whole kernel and takes over an hour. cargo runs inside cad/ because rustup
# picks the compiler by the current folder.
#   cad-worker  the release build, copied beside every CLI build above and the
#               debug one: the CLI starts the worker in its own folder, and
#               refuses one made from another pin (`rocketwright cad doctor`)
#   cad-test    cad/'s format check and tests, in the release profile so that
#               the kernel cad-worker built is used and not compiled again
#               (scripts/cad/test.sh)
#   cad-e2e     the part commands of the plain CLI on the real worker
#   cad-bench   the time budgets of custom parts on this machine, as a table; never a
#               gate. Builds the CLI as it ships (bin-shipped). ONLY=open RUNS=5
#               RW_CAD_WORKER=<file> takes that worker and builds none
#   FORCE=1                     fetch again
#   RW_SOLIDCRAFT_GIT=<url>     fetch from a mirror or a local clone
RW_CAD_TARGET = $(abspath $(or $(CARGO_TARGET_DIR),cad/target))
RW_CAD_WORKER_BIN = $(RW_CAD_TARGET)/release/rw-cad-worker
.PHONY: cad-fetch cad-worker cad-test cad-e2e cad-bench
cad-fetch:
	$(if $(FORCE),FORCE=1) scripts/cad/fetch.sh

cad-worker: cad-fetch
	cd cad && CARGO_TARGET_DIR="$(RW_CAD_TARGET)" $(CARGO) build --release --locked
	@for bin in "$(RW_PLAIN_BIN)" "$(RW_STEP_BIN)" "$(RW_DOUBLES_BIN)" "$(RW_DEBUG_BIN)"; do \
	  to="$$(dirname "$$bin")/rw-cad-worker"; \
	  mkdir -p "$$(dirname "$$bin")" && cp "$(RW_CAD_WORKER_BIN)" "$$to.tmp.$$$$" && \
	    mv -f "$$to.tmp.$$$$" "$$to" && echo "make: $$to" || exit 1; \
	done

cad-test: cad-fetch
	cd cad && $(CARGO) fmt --check
	cd cad && CARGO_TARGET_DIR="$(RW_CAD_TARGET)" CARGO="$(CARGO)" ../scripts/cad/test.sh

cad-e2e: bin-plain cad-worker
	RW_BIN="$(RW_PLAIN_BIN)" scripts/cad/real-worker.py
	RW_CAD_WORKER="$(RW_CAD_WORKER_BIN)" $(CARGO) test -p rw-project --lib -- session::parts::tests::real session::parts::tests::reference

cad-bench: $(if $(RW_CAD_WORKER),,cad-worker) bin-shipped
	RW_BIN="$(RW_SHIPPED_BIN)" RW_CAD_WORKER="$(or $(RW_CAD_WORKER),$(RW_CAD_WORKER_BIN))" \
	  scripts/cad/bench.py $(if $(ONLY),--only "$(ONLY)",) $(if $(RUNS),--runs "$(RUNS)",)

# Shell tests of the scripts that act on folders outside target/: build-occt.sh
# never replaces a folder it did not make, and an install path with spaces works;
# cad/fetch.sh refuses a wrong commit and a patch that does not apply.
check-scripts:
	scripts/step/build-occt-test.sh
	scripts/build-occt-recipe-test.sh
	scripts/cad/fetch-test.sh

# Prerequisites run left to right (no -j): Rust, schema drift, wasm, then TS
# (schema-check and check-ts vendor Lecturn first when its stamp is stale).
check-fast: check-rust schema-check wasm check-ts

check: check-fast check-cea e2e

# Stage 4 (RL2, M4.1-M4.2): builds third_party/cea with gfortran + cmake (in
# OUT_DIR, about 1 min per profile) and runs the live CEA tests (RP-1311 ex
# 8-14, LOX/ethanol, custom reactants, relocated data, static link), then
# `cargo xtask tables --verify` (committed tables vs native CEA, Acc 8a),
# then the sidecar's native-CEA engine path (M4.6 `liquid_flow --features cea`:
# custom N2O(L)/IPA(L) equals a direct rw-cea-sys call, relocated binary).
# Required on macOS; elsewhere it skips with a message when the toolchain is
# missing (non-gating, R11).
check-cea:
	@if ! command -v gfortran >/dev/null || ! command -v cmake >/dev/null; then \
	  if [ "$$(uname)" = Darwin ]; then \
	    echo "check-cea: gfortran and cmake are required (brew install gcc cmake)" >&2; exit 1; \
	  fi; \
	  echo "check-cea: skipped (no gfortran/cmake; non-gating outside macOS)"; exit 0; \
	fi; \
	$(CARGO) clippy -p rw-cea-sys --features cea --all-targets --release -- -D warnings && \
	$(CARGO) test -p rw-cea-sys --features cea --release && \
	$(CARGO) clippy -p xtask --features cea --all-targets -- -D warnings && \
	$(CARGO) run --quiet -p xtask --features cea -- tables --verify && \
	$(CARGO) clippy -p rw-cli --features cea --all-targets -- -D warnings && \
	$(CARGO) test -p rw-cli --features cea --test liquid_flow

# The STEP kernel (plan 6.2, 6.3a, R9.6, R9.9), what the CI `step` job runs:
# scripts/step/check.sh lints rw-occt-sys with the `step` feature, runs its
# tests twice (the ten reference solids, the failure probes, the kit's
# lowered programs, the subprocess check that the kernel prints nothing) and
# requires the two runs' STEP files to agree byte for byte, then measures and
# runs the linked probe, then lints and tests STEP export through rw-project
# and the CLI (tests/export_step.rs). Needs the OpenCascade install `make occt` builds
# (RW_OCCT_ROOT, RW_OCCT_LINK). Required on macOS and in CI; elsewhere it
# skips with a message when the install is missing.
.PHONY: check-step
check-step:
	@if [ ! -f "$(RW_OCCT_ROOT)/$${RW_OCCT_LINK:-static}/include/opencascade/Standard_Version.hxx" ]; then \
	  if [ "$$(uname)" = Darwin ] || [ -n "$${CI:-}" ]; then \
	    echo "check-step: no OpenCascade install under $(RW_OCCT_ROOT); run make occt" >&2; exit 1; \
	  fi; \
	  echo "check-step: skipped (no OpenCascade install; non-gating outside macOS)"; exit 0; \
	fi; \
	RW_OCCT_ROOT="$(RW_OCCT_ROOT)" CARGO="$(CARGO)" scripts/step/check.sh

# The STEP backend with OpenCascade as shared libraries (R9.9, the
# RW_OCCT_LINK=shared option): scripts/step/shared.sh builds the STEP tests
# and the CLI that way in target/rw-occt-shared, moves them with the
# OpenCascade libraries (scripts/step/stage-shared.sh) into
# target/step/shared/reloc, shows the loader finding every library there
# (otool -L and dyld, or ldd), runs the tests from there, and requires the
# ten reference solids and the seven B5 exports to be byte-identical to the
# static build's. Needs both installs `make occt` builds. Not part of any
# gate; the `step-shared` CI job runs it by hand (workflow_dispatch).
.PHONY: check-step-shared
check-step-shared:
	CARGO="$(CARGO)" scripts/step/shared.sh

# The ten reference solids of tests/cases.rs alone (R9.11), on OpenCascade or,
# with RW_STEP_KERNEL_CANDIDATE=/path/to/lib<name>.a, on another B-rep kernel
# that implements the C ABI of crates/rw-occt-sys/include/rwocc.h: the crate
# then links that library instead of the shim and OpenCascade (the doc of
# crates/rw-occt-sys/src/lib.rs). A candidate skips only the test that the
# pinned OpenCascade is linked. Release profile, as check-step builds it.
# Not part of any gate.
.PHONY: step-kernel-cases
step-kernel-cases:
	@if [ -z "$(RW_STEP_KERNEL_CANDIDATE)" ] && \
	    [ ! -f "$(RW_OCCT_ROOT)/$${RW_OCCT_LINK:-static}/include/opencascade/Standard_Version.hxx" ]; then \
	  echo "step-kernel-cases: no OpenCascade install under $(RW_OCCT_ROOT); run make occt or set RW_STEP_KERNEL_CANDIDATE" >&2; exit 1; \
	fi
	RW_OCCT_ROOT="$(RW_OCCT_ROOT)" $(if $(RW_STEP_KERNEL_CANDIDATE),RW_STEP_KERNEL_CANDIDATE="$(RW_STEP_KERNEL_CANDIDATE)") \
	  $(CARGO) test -p rw-occt-sys --features step --release --test cases -- --test-threads=1 --nocapture \
	  $(if $(RW_STEP_KERNEL_CANDIDATE),--skip links_the_pinned_kernel)

merge-gate: check-fast e2e

# Clean-room and purity gate (M1.3, docs/dev/clean-room.md).
audit: cad-fetch
	$(CARGO) xtask audit
	$(CARGO) xtask audit --self-test

# Agent briefing (M1.56): generated tables current (`cargo xtask diag-docs`
# rewrites them), every `rw` command/flag in docs/agents/ exists, and every
# fenced `rw` block runs with its stated exit code on a temp project.
# Then the worked examples for custom parts, which need a CAD worker with a
# kernel (RW_CAD_WORKER, or beside the CLI) and are counted as skipped without
# one, and the look for held-out agent tasks in what agents are given.
# Reuses the workspace target dir: the CLI is built by `bin-plain` (one cargo,
# not one nested inside `cargo run -p xtask`), then handed over as RW_BIN.
docs-check: bin-plain
	RW_BIN="$(RW_PLAIN_BIN)" $(CARGO) xtask docs-check
	node scripts/bar/cad-docs.ts --rw "$(RW_PLAIN_BIN)"
	python3 tests/bar/cad/check_heldout.py

# Stage 2 (M1.9): rw-wasm -> app/packages/rw-wasm/pkg (wasm-bindgen --target web),
# asserting the wasm-bindgen CLI equals the crate pin.
wasm:
	scripts/build-wasm.sh

# M1.9 GPU gate; needs a logged-in GUI session (not part of check-fast).
test-gpu:
	$(PNPM) --filter desktop test:gpu

# Stage 3 (M1.18): e2e on the live sidecar over the seeded research vehicle
# (M1.53b, M1.55; no contract JSON): Playwright specs app/e2e/*.spec.ts
# (page01 on the web bundle, b4a.spec.ts driving Electron; the JSON report
# feeds `make bar`), then the desktop page-04 spec (vitest, hidden Electron
# window). Builds the sidecar (RW_SIDECAR_BIN overrides) and the web bundle.
#   PAGES=01,04  only those pages' specs (01-03, 05: page0N.spec.ts on the web bundle, 06: page06-eng/page06-visual/fluid/cfd.spec.ts, 04: page04.spec.ts)
#   LIVE=1       accepted for the plan's `make e2e PAGES=01,04 LIVE=1`; live is the only mode
comma := ,
E2E_PAGES := $(subst $(comma), ,$(PAGES))
E2E_PW := $(if $(PAGES),$(strip $(foreach p,$(filter 01 02 03 05,$(E2E_PAGES)),e2e/page$(p).spec.ts) $(if $(filter 06,$(E2E_PAGES)),e2e/page06-eng.spec.ts e2e/page06-visual.spec.ts e2e/page06-rail.spec.ts e2e/fluid.spec.ts e2e/cfd.spec.ts)),all)
E2E_DESKTOP := $(if $(PAGES),$(filter 04,$(E2E_PAGES)),04)
E2E_BIN = $(RW_DOUBLES_BIN)
e2e: vendor-lecturn
	@if [ -z "$$RW_SIDECAR_BIN" ]; then $(MAKE) -s bin-doubles; fi
	$(PNPM) --filter @rw/web build
	$(if $(E2E_PW),$(lecturn_env) LECTURN_TEST_PROVIDERS=1 RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(E2E_BIN)}" $(PNPM) exec playwright test -c e2e/playwright.config.ts $(filter-out all,$(E2E_PW)))
	$(if $(E2E_DESKTOP),$(lecturn_env) LECTURN_TEST_PROVIDERS=1 RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(E2E_BIN)}" RW_E2E_SKIP_BUILD=1 $(PNPM) run e2e:desktop)

# ---- later steps ---------------------------------------------------------------
# M1.52 desktop dev loop: builds the plain sidecar (no doubles, RW_PLAIN_BIN),
# rw-wasm, and the web bundle, then starts Electron 44 (`env -u
# ELECTRON_RUN_AS_NODE`) on a fresh /tmp copy of fixtures/research-vehicle.
# Electron spawns the app server (apps/server/src/rpc/cli.ts) and serves the
# bundle on http://127.0.0.1.
#   PROJECT=<dir>  open that project in place instead
#   BROWSER=1      no Electron: serve the app for a browser (prints RW_APP_URL, OPEN=1 opens it)
#   SMOKE=1        hidden window (or, with BROWSER=1, an RPC round trip); checks the live project, exits
DEV_PROJECT_ARGS = $(if $(PROJECT),--project "$(abspath $(PROJECT))",--dev-project)
DEV_SIDECAR = $(RW_PLAIN_BIN)
dev: vendor-lecturn wasm bin-plain
	$(PNPM) --filter @rw/web build
	cd app/apps/desktop && $(lecturn_env) RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(DEV_SIDECAR)}" env -u ELECTRON_RUN_AS_NODE \
	  $(if $(BROWSER),node src/backend.ts --browser $(if $(OPEN),--open,),./node_modules/.bin/electron src/main.ts -ApplePersistenceIgnoreState YES) \
	  $(DEV_PROJECT_ARGS) $(if $(SMOKE),--smoke,)
# One Bombadil run against that same Electron app (docs/dev/environment.md).
# Not part of `make check`. TIME_LIMIT is Bombadil's --time-limit (default 1m).
# The runner makes fresh Lecturn dirs under its run dir for every run.
TIME_LIMIT ?= 1m
bombadil: vendor-lecturn wasm bin-plain
	$(PNPM) --filter @rw/web build
	TIME_LIMIT="$(TIME_LIMIT)" RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(DEV_SIDECAR)}" node scripts/bombadil/run.ts
# Replays one trace against a fresh window (Bombadil --reproduce). Same exit
# outcomes as `make bombadil`. Make turns every failure into exit 2; the last
# `bombadil:` line and result.json carry the outcome.
bombadil-replay: vendor-lecturn wasm bin-plain
	@test -n "$(TRACE)" || { echo "usage: make bombadil-replay TRACE=<trace.bin>" >&2; exit 2; }
	$(PNPM) --filter @rw/web build
	REPRODUCE="$(TRACE)" RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(DEV_SIDECAR)}" node scripts/bombadil/run.ts
# One night of runs: classifies the diff since the last tested commit, runs
# until UNTIL, replays what it finds, and prints a JSON verdict
# (docs/dev/bombadil-campaign.md). ARGS passes flags through.
bombadil-campaign: vendor-lecturn wasm bin-plain
	$(PNPM) --filter @rw/web build
	TIME_LIMIT="$(TIME_LIMIT)" RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(DEV_SIDECAR)}" node scripts/bombadil/campaign.ts run $(ARGS)
# M2.5 (maintainer-only input): `rw import ork` on OpenRocket's examples 1-7
# (read as data from an openrocket/ checkout above the repo or
# $$RW_ORK_EXAMPLES; never committed; docs/dev/environment.md), then
# `rw check` must exit 0; flight numbers vs the original matrix are report
# mode (target/parity/import.json). RW_PARITY_FETCH=1 also fetches missing
# curves from ThrustCurve.org into tests/oracle/cache/ (network, I10).
parity:
	RW_PARITY=1 $(CARGO) test -p rw-cli --test import_parity -- --nocapture
# M4.2: regenerate data/thermo/*.rwtbl with native CEA (about 2-4 min), then
# `cargo xtask tables --verify`. Commit the tables (D19d).
cea-tables:
	$(CARGO) run --quiet -p xtask --features cea -- tables
# M4.1b: install this build's thermo.lib/trans.lib into
# $(PREFIX)/share/rocketwright/cea/ (beside $(PREFIX)/bin/<binary>).
cea-data:
	@test -n "$(PREFIX)" || { echo "usage: make cea-data PREFIX=<dir>" >&2; exit 2; }
	$(CARGO) run --quiet -p rw-cea-sys --features cea --release --bin rw-cea-probe -- --install-data "$(PREFIX)"
# M1.55 (D10a): fixtures/research-vehicle/seed.sh on a fresh DEST (real rw
# commands under RW_CLOCK: steps 01-04, Rev 07, runs), then the check against
# seed.expected.json (titles, origins, revision, run statuses, hashes).
seed-fixture:
	@test -n "$(DEST)" || { echo "usage: make seed-fixture DEST=<new dir>" >&2; exit 2; }
	$(MAKE) -s bin-plain
	RW="$${RW:-$(DEV_SIDECAR)}" node scripts/fixtures/seed.ts "$(DEST)"
# Bar scoreboard (M1.18): refreshes the B2 parity report, then aggregates every
# bar's outputs into target/bar/scoreboard.{md,json} (artifacts/reviews/
# rocketwright_bar/ in a maintainer workspace). Report mode: exits 0.
bar:
	node scripts/bar/scoreboard.ts --self-test
	node scripts/bar/parity.ts
	node scripts/bar/scoreboard.ts
# B1 visual bar (M1.19 shell rows, M1.53 live captures): per page, one command
# writes dist/bar-visual/<page>/{capture.png,tokens.json,regions.json,report.txt}
# and the critic packet (packet/). Pages with a capture script
# (app/e2e/capture/pages/<id>.ts: 01-06; variants such as PAGES=06-engineering run
# <id>-<variant>.ts) run the real app on the live sidecar
# (built here, no doubles) over a fresh copy of fixtures/research-vehicle, driven
# through the RW_TEST_HOOKS=1 app_* broker hooks; other pages capture the static
# shell. ROWS=shell (default) gates the shell rows and lists page-body rows as
# pending; ROWS=all gates every row. Critic packet scope: FIDELITY=1 (fidelity
# verdicts; the page's fidelity milestone, 01-04 M3), BC=BC5 (that checkpoint's
# milestone; fidelity on from BC5), MILESTONE=M3 (override); default M1.
# SURFACES=s-welcome,s-new-project captures the usability pass's new surfaces
# (tests/bar/surfaces.json, app/e2e/capture/surfaces/) into
# dist/bar-visual/<surface>/ with a critic packet; a surface no step has built
# yet is reported, not captured, and the run exits non-zero.
# A surface whose sidecar is `step` runs on RW_SIDECAR_STEP_BIN and a `plain`
# one on RW_SIDECAR_PLAIN_BIN (docs/dev/bar-tooling.md); each defaults to
# RW_STEP_BIN (`make bin-step`) and RW_PLAIN_BIN when that file exists, and
# a relative value is taken from the repository root, so one run captures
# both kinds.
# Needs a GUI session (Electron window).
bar_abs = p=$(1); [ -z "$$p" ] || [ "$${p\#/}" != "$$p" ] || p="$$PWD/$$p"; printf %s "$$p"
bar-visual: vendor-lecturn wasm bin-plain
	$(PNPM) --filter @rw/web build
	$(lecturn_env) RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(DEV_SIDECAR)}" \
	  RW_SIDECAR_STEP_BIN="$$($(call bar_abs,"$${RW_SIDECAR_STEP_BIN:-$(wildcard $(RW_STEP_BIN))}"))" \
	  RW_SIDECAR_PLAIN_BIN="$$($(call bar_abs,"$${RW_SIDECAR_PLAIN_BIN:-$(wildcard $(RW_PLAIN_BIN))}"))" \
	  node app/e2e/bar/visual.ts $(if $(SURFACES),--surfaces "$(SURFACES)",) $(if $(PAGES),--pages "$(PAGES)",$(if $(SURFACES),,--pages 01)) --rows "$(or $(ROWS),shell)" \
	  $(if $(filter 1 true yes,$(FIDELITY)),--fidelity,) $(if $(BC),--bc "$(BC)",) $(if $(MILESTONE),--milestone "$(MILESTONE)",)
# B2 parity scoreboard (M1.16): report mode exits 0; GATE=1 fails on any
# non-passing toleranced generic-matrix row. CASE=1|2..7, KEYS=apogee_m,...
# --refresh first rewrites our run records (case 1: the M1.42 parity test).
bar-parity:
	node scripts/bar/parity.ts --self-test
	node scripts/bar/triage.ts --self-test
	@# Triage (per-term table) runs even when the gate fails; the gate's status wins.
	CARGO="$(CARGO)" CASE="$(CASE)" KEYS="$(KEYS)" node scripts/bar/parity.ts --refresh $(if $(GATE),--gate,); \
	  s=$$?; CASE="$(CASE)" node scripts/bar/triage.ts || exit $$?; exit $$s
# B3 fresh-agent runner + scorer (RL4): TASK=T1..T5 (default all), KIT=<dir>
# (default dist/kit, built by `make kit` at M2.11). Non-gating: a no-op unless
# RW_LIVE=1 (network + your Claude credentials). Never in `make check`.
bar-agent:
	node scripts/bar/agent-loop.ts --task "$(or $(TASK),all)" $(if $(KIT),--kit "$(KIT)",) $(if $(OUT),--out "$(OUT)",)
# The CAD bar (docs/dev/bar-tooling.md, CAD bar): an agent makes custom parts
# through scripts/bar/cad-gateway.ts, and the judge and cad-score.ts say what
# came of it. Without a CAD worker the cases are skipped and only the gateway's
# refusals are tried.
#   bar-cad          replays the eval suite, no model; FROM=<turn folder> replays that turn
#   bar-cad-live     RW_LIVE=1 (network + your Claude login), else a no-op: SET=evals|tasks|brief
#                    MODEL=<id>  EFFORT=<level>  SUBAGENTS=1
#                    SET=brief is the whole lit rocket, scored by cad-brief.ts; ONLY=sled one part of it
#   bar-cad-check    what needs no worker: generated cases and fixtures, leaks of held-out tasks
#   cad-pin-evidence what the pinned kernel makes of each fixture part, into tests/bar/cad/pins/<tag>.json;
#                    needs a CAD worker with a kernel; CHECK=1 compares and writes nothing
#   cad-sync-gate    is the product whole at the kernel PIN names (docs/dev/cad-kernel-sync.md): builds it and
#                    runs every check there is, half an hour or more. ONLY=<line>,<line>  AGAINST=<tag>  OUT=<dir>
#   both runs: ONLY=<id>,<id>  OUT=<dir>  RW_SIDECAR_BIN=<rocketwright> instead of building one
cad_loop = RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_PLAIN_BIN)}" node scripts/bar/cad-loop.ts $(if $(ONLY),--only "$(ONLY)",) $(if $(OUT),--out "$(OUT)",)
bar-cad:
	@[ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain
	$(cad_loop) $(if $(FROM),--from "$(FROM)",)
bar-cad-live:
	@[ "$$RW_LIVE" != "1" ] || [ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain
	$(cad_loop) --live --set "$(or $(SET),evals)" $(if $(MODEL),--model "$(MODEL)",) $(if $(EFFORT),--effort "$(EFFORT)",) $(if $(SUBAGENTS),--subagents,)
bar-cad-check:
	node scripts/fixtures/night-launch-parts.ts --check
	node scripts/fixtures/night-launch-lit.ts --check
	node scripts/bar/cad-pins.ts --check
	python3 tests/bar/cad/evals/make_evals.py --check
	python3 tests/bar/cad/check_heldout.py --selftest
	python3 tests/bar/cad/check_heldout.py
cad-pin-evidence:
	@[ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain
	RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_PLAIN_BIN)}" node scripts/bar/cad-pins.ts $(if $(CHECK),--check,)
cad-sync-gate:
	@[ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain cad-worker
	RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_PLAIN_BIN)}" node scripts/bar/cad-sync-gate.ts $(if $(ONLY),--only "$(ONLY)",) $(if $(AGAINST),--against "$(AGAINST)",) $(if $(OUT),--out "$(OUT)",)
# B4(b) live smoke (M1.18 harness, M5.6 driver): non-gating until Q2; a no-op
# unless RW_LIVE=1 (network + your provider CLI's login). Never in `make check`.
# With RW_LIVE=1: builds rw-wasm, the web bundle, and the plain CLI
# (RW_SIDECAR_BIN overrides), then drives the real Electron app's embedded
# Lecturn pane on a fresh `rw init --template minimum` project.
#   OUT=<dir>        artifacts (default <bar out>/live/b4b; result.json is also copied there)
#   TIMEOUT_MIN=<n>  turn timeout (default 15)
# B16 (W-B2, CP-W2): the B4(b) turn, then the approval follow-up turn on a
# temp copy of fixtures/research-vehicle (Supervised approval, Full-access
# and Auto checks, simulate mc=500), recorded apart in result.follow_up.
#   PROVIDER=claude|codex  CP-W2 step 1 (default) or 2 (the CLI must be on PATH, logged in)
#   MODEL=<instance>/<model>  another Lecturn model   NO_FOLLOW_UP=1  skip the follow-up
#   ATTACH=1         CP-W2 step 4 (W-B2.4): live switch, closed, fallback, re-copy; scripted, no RW_LIVE needed
# B16b (CP-W2 step 3): the B4(b) thread's next turn, rw:c/fins from the
# viewport's @, the span question, the reply chip's click; result.mention.
#   NO_MENTION=1     skip it
bar-live: vendor-lecturn
	@if [ "$$RW_LIVE" = "1" ] || [ -n "$(ATTACH)" ]; then \
	  $(MAKE) -s wasm && $(PNPM) --filter @rw/web build && \
	  { [ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain; } || exit $$?; \
	fi
	$(lecturn_env) RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_PLAIN_BIN)}" node scripts/bar/live-smoke.ts \
	  $(if $(OUT),--out-dir "$(OUT)",) $(if $(TIMEOUT_MIN),--timeout-min $(TIMEOUT_MIN),) \
	  $(if $(PROVIDER),--provider $(PROVIDER),) $(if $(MODEL),--model "$(MODEL)",) $(if $(NO_FOLLOW_UP),--no-follow-up,) $(if $(NO_MENTION),--no-mention,) $(if $(ATTACH),--attach,)
# B2-b live trials (U41, D24, D28): three per path (accept, cancel, remaining
# work) in the real app against a real provider, each with its own temp Lecturn
# home and Documents override. Non-gating: a no-op unless RW_LIVE=1 (network +
# your provider login). Never in `make check`. Report at
# target/bar/usability/b2-live.json, trial records in b2-live/ beside it.
#   PROVIDER=claude|codex  MODEL=<instance>/<model>  TRIALS=<n>  PATHS=accept,cancel,remaining  TIMEOUT_MIN=<n>
# (TRIALS and PATHS are for trying it out: fewer than all nine never meets the bar.)
bar-b2-live:
	@if [ "$$RW_LIVE" = "1" ]; then \
	  $(MAKE) -s vendor-lecturn && $(MAKE) -s wasm && $(PNPM) --filter @rw/web build && \
	  { [ -n "$$RW_SIDECAR_BIN" ] || $(MAKE) -s bin-plain; } || exit $$?; \
	fi
	RW_SIDECAR_BIN="$${RW_SIDECAR_BIN:-$(RW_PLAIN_BIN)}" node scripts/bar/agent-project-live.ts \
	  $(if $(OUT),--out "$(OUT)",) $(if $(PROVIDER),--provider $(PROVIDER),) $(if $(MODEL),--model "$(MODEL)",) \
	  $(if $(TRIALS),--trials $(TRIALS),) $(if $(PATHS),--paths $(PATHS),) $(if $(TIMEOUT_MIN),--timeout-min $(TIMEOUT_MIN),)
# B3 kit (M2.11, D8, D20): dist/kit/ with the release CLI built with native
# CEA and the STEP backend (`--features cea,step`, D16) (+ `rw` symlink),
# its relocatable databases (share/rocketwright/cea/), the CAD worker, the unsigned
# electron-builder `rocketwright-render` app, the skill docs, and
# dist/kit/data/ (the example .ork from ../openrocket, the cached variant from
# tests/oracle/cache/, the case-1 golden; the first two are maintainer-only
# inputs, docs/dev/environment.md). Fails naming any missing input, including
# the OpenCascade install `make occt` builds and the worker `make cad-worker` does.
# Ends with scripts/kit/test-kit.sh: the kit binary designs a custom
# N2O(L)/IPA(L) engine through native CEA and exports a STEP part, with no env
# and no repo paths.
#   RW_KIT_NO_DATA=1  no data/ (the release kit: CI has neither .ork input)
#   RW_PACKAGE_CAD_WORKER=<file>  ship this CAD worker, not cad-worker's build
kit:
	CARGO="$(CARGO)" scripts/kit/build-kit.sh

# Desktop release (docs/dev/releasing.md): the release CLI (no doubles, with
# the STEP backend: `--features step`, D16; needs the OpenCascade install
# `make occt` builds, and package.ts fails unless --version names `step`), the
# WASM core and the web bundle, then scripts/desktop/package.ts stages the app
# (bundled main and server, a clean install of the vendored Lecturn kit with
# @cursor/sdk left out) and runs electron-builder for this host into
# dist/desktop/ (macOS: dmg + zip; Linux: AppImage).
#   TARGETS=dir   other electron-builder targets (dir: the unpacked app only)
#   VERSION=x.y.z the app version (default app/apps/desktop/package.json)
#   SIGNED=1      sign and notarize (macOS; the CSC_* and APPLE_API_* env, see the doc)
#   RW_PACKAGE_CAD_WORKER=<file>  ship this CAD worker, not cad-worker's build
#                 (never built here: it can take hours; missing is an error)
bin-shipped:
	$(CARGO) build --release -p rw-cli --features step --bin rocketwright

package: vendor-lecturn wasm bin-shipped
	$(PNPM) --filter @rw/web build
	node scripts/desktop/package.ts $(if $(TARGETS),--targets "$(TARGETS)",) $(if $(VERSION),--version "$(VERSION)",) $(if $(SIGNED),--signed,)
