# Release signing

This guide elaborates on `TAREX.md` and `README.md`. If anything conflicts with those files, they win.

## What is signed and why

The release workflow signs the **updater artifacts** — the packages the in-app Tauri updater downloads and installs. Per `scripts/release.mjs` (`collect`), these are the `.app.tar.gz` archives (macOS Apple Silicon and Intel), the Linux `.AppImage`, and the Windows NSIS `.exe` and `.msi` installers. The DMG, DEB, and RPM installers are shipped as downloads but are not updater platforms. Signing happens after `scripts/fix-appimage.sh` post-processes the AppImage, so the final bytes on disk are what get signed; `collect` runs `pnpm tauri signer sign --app-version <version> <file>` for each updater artifact and produces a sibling `.sig` file.

The Tauri updater verifies each signature **client-side** before installing: the app checks the signature against `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`, and `requireSignedVersion: true` additionally binds the signed version. `README.md` describes the same contract — update packages download in the background and "their signature and signed version are verified before use."

## Where the keypair lives

- **Private key and passphrase:** GitHub repository Secrets named exactly `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (the names used in `.github/workflows/release.yml`). The workflow injects them as environment variables for the build and `collect` steps. Per `docs/audits/CI_FAILURE_AUDIT.md`, the private key and its passphrase also live in `~/.tauri/` on the maintainer machine — never in the tree.
- **Public key:** embedded in `src-tauri/tauri.conf.json` under `plugins.updater.pubkey` (a base64 minisign public key). The updater endpoint is `plugins.updater.endpoints`, pointing at `https://github.com/Kishir298/tarex-ui/releases/latest/download/latest.json`.

**Never** commit private key material or passphrases, never log them, and never paste them into issues, pull requests, or chat. `.gitignore` already excludes local signing credentials (`.secrets/`, `*.key`, and similar). Rotate both repository secrets together if a private key is ever exposed.

## How the keypair was generated

The exact generation command is not recorded anywhere in this repository — **unknown**. What is verified: the pipeline signs with the Tauri CLI signer (`pnpm tauri signer sign` in `scripts/release.mjs`), and `docs/audits/CI_FAILURE_AUDIT.md` records a signature round-trip (Ed25519 over Blake2b-512) verifying against the committed pubkey. To regenerate a keypair, a maintainer uses the Tauri CLI signer tooling, replaces `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`, and updates both `TAURI_SIGNING_*` repository secrets in the same change. Do not guess at a command form not documented here; check with a maintainer before regenerating.

## Release pipeline stages

`.github/workflows/release.yml` runs only on manual dispatch (**Actions → Release Tarex UI → Run workflow**) and moves through these stages:

1. **verify** — `pnpm install --frozen-lockfile`, `pnpm check-types`, `pnpm exec vitest run --maxWorkers=4`, and `node --test scripts/release.check.mjs`.
2. **build (matrix)** — four parallel targets: macOS Apple Silicon (`aarch64-apple-darwin`, `app,dmg`), macOS Intel (`x86_64-apple-darwin`, `app,dmg`), Linux x64 (`x86_64-unknown-linux-gnu`, `appimage,deb,rpm`), Windows x64 (`x86_64-pc-windows-msvc`, `nsis,msi`). Each run stamps a monotonic release version (`node scripts/release.mjs stamp`), builds with `pnpm tauri build --ci ... --config '{"bundle":{"createUpdaterArtifacts":true}}'` under the signing secrets, fixes the Linux AppImage, collects and signs the final artifacts (`node scripts/release.mjs collect`), and uploads `release-assets/*` as a per-target artifact.
   On Windows, if `SIGNPATH_API_TOKEN` and the `SIGNPATH_*` repository variables are set, the job additionally stages the unsigned EXE and MSI, submits them to the SignPath Foundation, installs the returned files back into the bundle, and fails unless `Get-AuthenticodeSignature` reports `Valid` for both. Without those settings the Windows installers are published **unsigned** — see [windows-code-signing.md](../architecture/windows-code-signing.md).
3. **assemble/validate manifest** — the publish job downloads all `release-*` artifacts and runs `node scripts/release.mjs manifest`, merging the per-target `updater-*.json` fragments into `latest.json` (and writing `SHA256SUMS`). `mergeManifests` rejects mixed versions, duplicate targets, URLs outside the release prefix, missing updater platforms, and any signature that fails `validateSignature`.
4. **verify assembled assets** — a shell check that at least one of each of `dmg`, `app.tar.gz`, `AppImage`, `deb`, `rpm`, `exe`, `msi` exists, and that `latest.json` and `SHA256SUMS` are non-empty.
5. **upload artifact** — the assembled set is uploaded as `assembled-release-assets`.
6. **publish** — creates the `build-<run-number>-<attempt>` release with `gh release create` from `release-assets/`, gated by the `dry_run` input (below). It re-runs the assembled-asset checks, derives the version as `major.minor.(patch + run-number)` via `releaseVersion`, marks the release `latest` only when the workflow ran on the tip of `main`, and states the Windows Authenticode status that actually applied.

## The `dry_run` input

`workflow_dispatch` exposes a boolean `dry_run` input (description: "Build and validate everything without publishing a release") with **default `true`**. The publish step runs only when `inputs.dry_run != true`, so a default run builds and validates everything — verify, all four matrix builds, manifest assembly, and the assembled-asset checks — but does not create a GitHub release. Set `dry_run` to `false` to actually publish.

## What is *not* signed

- **Windows Authenticode** is optional and off unless the SignPath secret and variables exist. `gh secret list` and `gh variable list` are the fastest way to confirm before a release run; an empty variable list means Windows assets ship unsigned, and the release notes should say so.
- **macOS Developer ID signing and notarisation** are not performed. The `.app`/DMG carry an ad-hoc signature only, so Gatekeeper shows an unidentified-developer warning on first launch. The updater signature is independent of this and is still verified.
- **DEB and RPM** are unsigned packages and are not updater platforms; they are manual downloads.

## Checks that must pass before publishing

- `node --test scripts/release.check.mjs` runs in the **verify** job; the build and publish jobs never start if it fails. It asserts three invariants:
  1. CI versions advance monotonically and remain valid Windows installer versions (`releaseVersion`).
  2. Publication requires all six updater platforms with version-bound signature metadata and this release's URL (`mergeManifests` / `validateSignature`), including rejection of a different release tag.
  3. Stamping keeps the app (`package.json`), `tauri.conf.json`, Cargo workspace (`Cargo.toml`), `Cargo.lock`, and the CI-exported `TAREX_RELEASE_VERSION` identical.
- `validateSignature` decodes each base64 signature and requires a `trusted comment:` line containing `version:<release version>` (tab-separated), so a signature cannot be replayed across versions.
- The publish job's assembled-asset shell check (stage 4 above) must pass before the publish step is even reached.
- Publishing itself is additionally gated by `dry_run != true`.

## Release URL contract

- Asset URLs are `https://github.com/<repo>/releases/download/build-<run-number>-<attempt>/<name>` — `mergeManifests` rejects any fragment URL outside that prefix, and `release.check.mjs` asserts that a fragment for a different tag throws.
- The in-app updater endpoint is `https://github.com/Kishir298/tarex-ui/releases/latest/download/latest.json` (`src-tauri/tauri.conf.json`, `TAREX.md`); the manifest written by `release.mjs manifest` is what that endpoint serves once a release is published.
- `scripts/release-config.json` does not exist in this repository; all release configuration lives in `release.yml`, `release.mjs`, and `tauri.conf.json`.

## Worked example: `build-12-1`

The first release dispatched from `main` after the `dry_run` gate landed:

| Step | Result |
| --- | --- |
| Commit | `60f0a53` on `main`; CI run 47744905475 green on all ten jobs |
| Dry run | run 47745418557, `dry_run=true`; all four builds passed, `Publish release` recorded as `skipped`, 19 files + manifest in `assembled-release-assets` |
| Publication | run 47746644711, `dry_run=false`; tag `build-12-1`, title "Tarex UI build 12.1", version `0.1.12` |
| Assets | 20 files: 9 packages, 5 updater `.sig` files, 4 `updater-*.json` fragments, `latest.json`, `SHA256SUMS` |
| Checksums | `shasum -a 256 -c SHA256SUMS` passed for all 19 listed files |
| Updater signatures | Ed25519 over the Blake2b-512 digest verified for both `.app.tar.gz`, the `.AppImage`, the `.exe` and the `.msi`, with key id `84e8b9b75e6be1ab` and `version:0.1.12` |
| Updater endpoint | `releases/latest/download/latest.json` returned 200 and matched the released `latest.json` byte for byte |
| macOS | arm64 DMG: `Signature=adhoc`, no `TeamIdentifier`, `codesign --verify` exit 0, `spctl` rejected (not notarized) |
| Windows | EXE PE certificate table absent, MSI signature streams absent — unsigned, because SignPath is not configured |

Both dry run and publication were dispatched against the same commit, so the
artifacts differ only in version number (`0.1.11` versus `0.1.12`, since the
version derives from `GITHUB_RUN_NUMBER`).

To verify a release by hand:

```sh
gh release download build-12-1 --dir release-assets
cd release-assets && shasum -a 256 -c SHA256SUMS
```

The `.sig` files are base64-wrapped minisign signatures: decode the file, then
check Ed25519 over the Blake2b-512 digest of the package against
`plugins.updater.pubkey`. The Tauri CLI in this repository has no `signer
verify` subcommand, so a script (or `minisign -V -P <pubkey>`) is the way to
check without installing anything.

## macOS runner labels and queue cancellation

The `build-13-1` run queued both macOS jobs on `macos-latest` and GitHub cancelled
them before any step ran because no runner was assigned: the job had an empty
`runner_name` and no steps. The workflow now pins explicit images:
`macos-15` (Apple Silicon, arm64) for `aarch64-apple-darwin` and
`macos-15-intel` (Intel, x64) for `x86_64-apple-darwin`. Follow-up dry run
50043428210 showed that `macos-15-intel` runs, but `macos-15` (arm64) and `macos-latest` stay queued
with no runner and are cancelled after 15 minutes. The workflow therefore uses
`macos-15-intel` for both macOS jobs: the Intel job builds its native target,
and the Apple Silicon job cross-compiles `aarch64-apple-darwin` on the same
working image. If GitHub makes an arm64 image available to this repository
again, the Apple Silicon job can be moved back to a native arm64 label.
A non-cancelling `release-<ref>` concurrency group stops overlapping dispatches
from competing for the same macOS capacity.

`scripts/release.mjs manifest` now runs `auditReleaseDirectory` before upload:
all nine packages must exist and be non-empty, `latest.json` must reference each
of the six updater platforms with a non-empty `.sig` file, and `SHA256SUMS` must
list every file with a matching SHA-256 digest. `node scripts/release.mjs verify`
runs the same audit on an assembled directory.
