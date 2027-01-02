# CI and releases

## CI (`.github/workflows/ci.yml`)

Runs on every pull request and on pushes to `main`; together the jobs are
`make check-fast`.

| Job | Runner | Runs |
|---|---|---|
| Lecturn kit | macos-15 | the vendored Lecturn tarballs (`lecturn-kit.yml`) |
| Rust | ubuntu-24.04 | `make check-rust`: fmt, clippy, tests, `rw-liquid` acceptance, audit, docs-check |
| Schema, WASM and TypeScript | ubuntu-24.04 | `make schema-check wasm check-ts` |
| E2E | macos-15 | `make wasm e2e` (Playwright and Electron) |
| STEP kernel | ubuntu-24.04, macos-15 | OpenCascade from the cache or the pinned source (`setup-occt`), `make check-step`, then `scripts/step/binary.sh`: the stripped release CLI with and without STEP, at most 20 MB apart, loading only system libraries |
| CAD worker | ubuntu-24.04, macos-15 | the kernel from the cache or compiled from the pinned source (`build-cad-worker`), `make cad-test`, then `rocketwright cad doctor` and `scripts/cad/real-worker.py` with the worker beside the CLI; the worker is uploaded as `rw-cad-worker-<runner>` |
| Check | ubuntu-24.04 | passes only when every job above passed |
| STEP shared | ubuntu-24.04, macos-15 | by hand only (Run workflow): `make check-step-shared`, OpenCascade as shared libraries; not in `Check` |

Branch protection should require `Check` alone: add a required job to
`Check`'s `needs` and the ruleset does not change. A hosted macOS runner that
never picks up a job fails `Check` too, so rerun that job before reading it as
a test failure.

The Lecturn kit job checks out Nurozen/lecturn at `vendor/lecturn/PIN` beside
RocketWright and runs `make vendor-lecturn LECTURN_INSTALL=none` (the full
`scripts/vendor-lecturn.sh`, smoke included). The kit is cached on the PIN
plus the script, the theme, `lecturn-pack.json`, and
`app/pnpm-workspace.yaml`, so most runs only restore it. Other jobs download
it as the `lecturn-kit` artifact (`.github/actions/setup-app`), write
`vendor/lecturn/.stamp`, and install `app/` with `--frozen-lockfile`. It runs
on macOS arm64 because `app/pnpm-lock.yaml` records the tarballs' sha512 from
macOS builds, and the build is only known to be byte-reproducible there. If
that job fails with "not reproducible", a kit rebuilt in CI differs from the
committed lockfile: rebuild it locally with `FORCE=1 make vendor-lecturn`,
diff the two tarballs, and fix the cause in the script.

The CAD worker job is the only one that compiles the kernel. Its cache is keyed
on the pin, the patches, the compiler and `cad/`'s manifests, and is saved as
soon as the build ends. A pull request that moves the pin compiles it (two
hours or more, hence the 300-minute limit), and so does the first run on
`main` after it, because a cache saved on a pull request is seen by that pull
request alone.

Under `CI`, `make vendor-lecturn` installs `app/` with `pnpm install
--frozen-lockfile` instead of `pnpm update` (`LECTURN_INSTALL` in the
Makefile). `schema-check` and `check-ts` depend on `vendor-lecturn`, so a fresh
clone's `make check-fast` vendors Lecturn first.

## Cutting a release (`.github/workflows/release.yml`)

1. Check that `main` is green, and that the packaged agent pane can start
   (see [`@cursor/sdk`](#cursorsdk) below).
2. Push a tag: `git tag v0.2.0 && git push origin v0.2.0`. The workflow
   builds that commit and publishes the release. A version with a suffix
   (`v0.2.0-rc.1`) is published as a prerelease.
3. Or rehearse first: Actions > Release > Run workflow. It builds the selected
   branch as a draft release tagged `v<version>` (default: the version in
   `app/apps/desktop/package.json` plus `-dev.<run number>`). Check the assets
   and notes, then publish the draft on GitHub, which creates the tag at the
   built commit, or delete it.

The tag sets the app version; `app/apps/desktop/package.json` only supplies
the default for manual runs. Re-running a failed publish job uploads the
assets again (`--clobber`) to the release it created.

Assets:

| File | Built by | Notes |
|---|---|---|
| `RocketWright-<v>-mac-arm64.dmg`, `.zip` | macos-15, `make package` | required: no release without it |
| `RocketWright-<v>-linux-x86_64.AppImage` | ubuntu-24.04, `make package` | published when it builds; never run by CI |
| `rocketwright-kit-<v>-macos-arm64.tar.gz` | macos-15, `RW_KIT_NO_DATA=1 make kit` | published when it builds; native CEA and STEP; no `data/` (CI has no OpenRocket checkout or oracle cache) |
| `opencascade-<tag>-source.tar.gz` | the publish job, `scripts/build-occt.sh source release <BUILD_INFO>...` | required: the corresponding source of the OpenCascade every binary links (LGPL-2.1 section 6); the PIN's archive, or `git archive` of the pinned commit. The job fails if any OpenCascade build of the run was not of that pinned, unmodified source |
| `SHA256SUMS` | the publish job | over every asset above |

The release notes list the downloads, name any asset that failed to build,
and say whether the macOS app is signed, followed by GitHub's generated
change list. A missing Linux app also raises a `::warning::` on the run, and
the notes say whether OpenCascade, the CAD worker or the app itself failed.

Every binary a release ships carries the STEP backend (`--features step`).
The `OpenCascade (macOS arm64)` and `OpenCascade (Linux x64)` jobs run
`.github/actions/setup-occt`: they restore the static install from the cache,
or build it from `third_party/occt/PIN` (about 20 minutes on either runner;
a tag run sees only caches saved on `main`, so the first release after a pin
change builds). Each hands the install to its runner's app and kit jobs as a
one-day artifact (`occt-macos`, `occt-linux`), so those jobs build nothing of
OpenCascade. The Linux OpenCascade job is separate so its failure drops only
the AppImage. The publish job reads each artifact's `BUILD_INFO` and
publishes the pinned source beside the binaries; `NOTICE.md` names that
asset and gives the relink recipe (`RW_OCCT_SOURCE` builds a modified tree
with the release's options; `make check-scripts` tests both without
building OpenCascade).

The `CAD worker (macOS arm64)` and `CAD worker (Linux x64)` jobs do the same
for `rw-cad-worker` with `.github/actions/build-cad-worker` (artifacts
`cad-macos` and `cad-linux`). Tag only after `main`'s CAD worker job has
passed for the current pin, or the release compiles the kernel itself.

## The packaged app (`make package`)

`make package` builds the release `rocketwright` (no `doubles`, no native
CEA, with STEP: `--features step`, so it needs the static OpenCascade
install `make occt` builds), the WASM core, and the web bundle, takes the CAD
worker `make cad-worker` built (`RW_PACKAGE_CAD_WORKER` names another), then
`scripts/desktop/package.ts` stages the app and runs electron-builder for the host into `dist/desktop/`
(macOS: dmg and zip; Linux: AppImage). `TARGETS=dir` builds only the unpacked
app, `VERSION=x.y.z` sets the version, and `SIGNED=1` signs and notarizes.

- `app.asar` keeps the repo's relative layout: the Electron main and the app
  server as rolldown bundles (`main.mjs`, `cli.mjs`) beside their sources'
  paths, the web bundle, the embed theme, and `node_modules/` with a clean
  hoisted install of the vendored `lecturn` and `@lecturn/embed` (the kit's
  pnpm settings and patches). Natives are unpacked into `app.asar.unpacked`.
- Beside the archive: `bin/rocketwright`, `bin/rw-cad-worker` (signed like
  it), `LICENSE`, `NOTICE.md`, and
  `LICENSES/` (OpenCascade's LGPL-2.1 and its exception among them).
  `make kit` ships the same texts in `dist/kit/`.
- At runtime (`app/apps/desktop/src/packaged.ts`) the server runs under
  Electron as Node with the shipped `rocketwright`, and the Lecturn sidecar
  keeps its state in `<userData>/lecturn` (`~/Library/Application
  Support/RocketWright/lecturn`). Without `--project`, the window reopens the
  last project, or shows Welcome on first run; a release build never opens a
  `/tmp` copy. Open another project with `open -a RocketWright --args
  --project ~/my-rocket` or a `rocketwright://open?workspace=<dir>` link.
- The script fails unless the binary's `--version` names `step` (and not
  `doubles`), the archive has both bundles, the web bundle and the Lecturn
  packages, the resources have the binary and the OpenCascade licence texts,
  `bin/rocketwright cad doctor` passes in the package, and (with the switch
  on) no `@cursor/sdk` is anywhere in it.
  With `RW_OCCT_LINK=shared` (a release CLI built the same way) it stages the
  OpenCascade libraries beside `bin/rocketwright` and checks that the packaged
  binary starts with them.

Smoke-test a local build without touching `~/.lecturn` or your Electron
profile:

```sh
make package TARGETS=dir
t=$(mktemp -d /tmp/rw-pkg.XXXXXX)
app=dist/desktop/mac-arm64/RocketWright.app/Contents
"$app/Resources/bin/rocketwright" init "$t/sample" --name sample --template sample --json
LECTURN_HOME=$t/home RW_LECTURN_BASE_DIR=$t/base RW_USER_DATA_DIR=$t/electron \
  "$app/MacOS/RocketWright" --project "$t/sample" --smoke
```

It prints the probe JSON (`page.status` `ready`, `project` set) and exits 0.

## `@cursor/sdk`

`@cursor/sdk` is proprietary and grants no redistribution right, so the
package leaves `@cursor/sdk` and `@cursor/sdk-*` out of the Lecturn server's
`node_modules`. The switch is `EXCLUDE_CURSOR_SDK` near the top of
`scripts/desktop/package.ts` (on by default). `RW_PACKAGE_CURSOR_SDK=1`
keeps the SDK for a local test build; never publish one.

Lecturn's server runs without the SDK from 847fc19f3f on (the pinned
commit): the packaged sidecar starts and reports Cursor as not installed,
and the agent pane works with the other providers. A PIN older than that
brings back the startup failure (`Cannot find module '@cursor/sdk'`, the
agent pane reports Lecturn unavailable). The smoke above shows the pane
connecting when run with `--render-out <png>`: stderr says `lecturn:
connected (sidecar)` and the capture includes the pane.

## Signing

The macOS app is signed with a Developer ID, built with the hardened runtime,
and notarized (electron-builder staples the ticket) when every one of these
repository secrets (Settings > Secrets and variables > Actions) is set:

| Name | Kind | Value |
|---|---|---|
| `CSC_LINK` | secret | the Developer ID Application certificate and key as a `.p12`, base64 (`base64 -i cert.p12`) |
| `CSC_KEY_PASSWORD` | secret | the `.p12` password |
| `APPLE_API_KEY` | secret | the App Store Connect API key: the `.p8` file's contents |
| `APPLE_API_KEY_ID` | secret | that key's ID |
| `APPLE_API_ISSUER` | secret | the issuer ID |
| `APPLE_TEAM_ID` | variable | the team ID (optional; passed to electron-builder) |

The workflow imports the certificate into a throwaway keychain, writes the
key to a `.p8` file, and runs `make package SIGNED=1`, then checks
`codesign --verify`, `stapler validate`, and `spctl --assess`. With only some
of the secrets it warns and builds unsigned; with none it builds unsigned
quietly. Linux AppImages and the kit are never signed.

Locally: `make package SIGNED=1` with the certificate in your login keychain
(or `CSC_LINK`/`CSC_KEY_PASSWORD`) and `APPLE_API_KEY` set to the `.p8` path.

## Unsigned builds

An unsigned macOS build is ad-hoc signed (its seal is intact, so macOS does
not call it damaged) but carries no Developer ID and is not notarized, so
Gatekeeper blocks the first open of a downloaded copy. Users open it once
by Control-clicking (right-clicking) the app in Applications and choosing
Open, then Open again. On macOS 15 and later there may be no Open button:
choose Done, then System Settings > Privacy & Security > Open Anyway. Or
clear the quarantine flag: `xattr -dr com.apple.quarantine
/Applications/RocketWright.app` (for the kit, the unpacked folder). After
that it opens normally. The release notes carry these steps whenever the
build is unsigned.
