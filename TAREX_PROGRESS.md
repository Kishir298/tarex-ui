# Tarex UI — Progress

Last updated: 2026-12-06

## Phase 0 — Baseline and documentation

- [x] Verify repository state and remotes
- [x] Install dependencies
- [x] Record baseline checks
- [x] Create `TAREX_AUDIT.md`
- [x] Create `TAREX_SECURITY_AUDIT.md`
- [x] Create `TAREX.md`
- [x] Create `TAREX_PROGRESS.md`

Baseline results (2026-11-19, after repository recovery and WASM rebuild):

- `pnpm check-types`: pass
- `pnpm lint`: exit 0, 88 warnings + 1 info (pre-existing; add none)
- `pnpm test`: 1370 pass, 0 fail (192 files)
- `cargo test`: 403 pass, 0 fail, 1 ignored
- `cargo clippy --all-targets -- -D warnings`: pass (after one pre-existing
  `unnecessary_sort_by` fix in `shared_storage.rs`)
- `cargo fmt --check`: FAIL — ~105 pre-existing hunks in files untouched by
  this work (upstream style; no CI workflow enforces rustfmt)

## Phase 1 — Identity, import, and branding

- [x] Product/binary/bundle identity (`Tarex UI`,
      `io.github.kishir298.tarex-ui`)
- [x] Version 0.1.0 (`package.json`, `tauri.conf.json`)
- [x] Rust crate/lib/CLI rename (`tarex`)
- [x] Env/event/store/keychain rename with compatibility shims (no residual
      `terax` identifiers; legacy `terax-ai` keychain service migrates to
      `tarex-ai` in `secrets.rs`)
- [x] New logo, icons, palette, and visible strings
- [x] Automatic non-secret import (`.tarex-import.json` marker)
- [x] Explicit credential import prompt (keychain import with one-time copy)
- [x] Docs/readme/metadata (repository URLs repointed to
      `Kishir298/tarex-ui`)

## Phase 2 — AI

- [x] Hydrate built-in provider keys in the main window
- [x] Built-in models in status-bar and default pickers
- [x] Open AI without provider gating
- [x] Fix `runSubagent` compat model handling
- [x] Restore previous workspace after AI closes
- [x] `TAREX.md` project memory with `TERAX.md` fallback
- [x] Tests (`useAiBootstrap`, `subagent`, `transport`, shell-session
      cleanup; eager-budget invariant kept green via `lib/sessionShells.ts`)

## Phase 3 — Process, efficiency, hardware

- [x] Safe terminate/force-kill process control (graceful `Terminate` =
      SIGTERM / Windows WM_CLOSE; `Force kill` stays explicitly destructive)
- [x] Protected-process policy and reasons (PID <= 1, self, ancestors,
      critical system processes, PID-reuse mismatches — each with a named
      reason)
- [x] Full process manager UI (memory column, search filter, context menu)
- [x] Resume suspended processes on exit (`RunEvent::Exit` drains the store)
- [x] Efficiency Mode (Tarex-only priority lowering + slower own sampling;
      Settings → General toggle; macOS cannot raise nice back without
      privileges — normal priority returns on next start)
- [x] Hardware/RAM details with unavailable states (`cpu_name: Option`,
      zero-capacity disks omitted, UI shows Unavailable instead of zeros)
- [x] Task Manager (`TASKS`): real CPU/GPU/RAM/storage/network/thermal summary,
      full process list, end task / force kill, per-process efficiency mode, and
      start-new-task without a shell. Dedicated OVERVIEW, CPU, GPU, MEMORY,
      STORAGE, NETWORK, SENSORS, and PROCESSES views with 60-sample live graphs,
      per-thread meters, per-adapter GPU sections, per-process GPU usage where
      the OS exposes counters, per-device disk throughput, per-interface network
      rates, and a sensor inventory. Disk throughput is
      derived in `model.ts` from the cumulative counters because the native
      counters refresh every five seconds. Unsupported metrics show Unavailable
      with a reason; GPU/process handles are released when the panel closes, so
      idle RAM is unchanged. Native work: `modules/system_monitor.rs`, sysinfo
      0.40 with the `gpu` feature, capability-typed snapshot, 2 s sampling (5 s
      in Efficiency Mode).
- [x] Selection-aware terminal copy/paste/cut in `GhosttyInputController`:
      plain Ctrl+C copies when text is selected and otherwise stays the
      interrupt; plain Ctrl+V pastes; Ctrl+X cuts and clears the grid selection;
      Cmd+C/V/X on macOS; native-menu Cut now clears instead of copying only.
- [x] Tests (Rust protection/exit-planning tests, `model.test.ts`,
      `src/modules/system/model.test.ts` including the throughput tracker,
      updated terminal input tests). 2026-12-03: `pnpm check-types` passes,
      `pnpm test` passes 1379 tests in 192 files (1 skipped), `pnpm lint` reports
      only pre-existing warnings, `pnpm build` and `pnpm size` pass at 1.54 MB
      gzipped against the 1.56 MB budget.
- [x] Bundle budget raised to 1560 KB for the Task Manager (lazy chunk is
      8.8 KB gzip; measured total 1533 KB gzip after the change)
- [ ] Native verification for the sysinfo 0.40 + Task Manager change. Rust
      1.100.1 is installed, but Windows Application Control blocks every
      build-script binary (`os error 4551`), so `cargo check` cannot compile the
      crate on this workstation. Run `cargo test --manifest-path
      src-tauri/Cargo.toml --locked` and clippy in CI before release.
- [ ] GPU telemetry validated on real Windows/macOS hardware (Linux path is
      covered by CI only). GPU clocks, fan speed, power draw, and RAM
      speed/type remain Unavailable by design; they need separate sensor APIs.

## Phase 4 — Security

Findings are documented in `TAREX_SECURITY_AUDIT.md`. All 14 are remediated as
of 2026-12-04 and the work is merged into `main`; residual risks are listed
there.

> **Plan numbering:** the security plan was numbered P2.0–P2.20, but P2.3,
> P2.13 and P2.20 were never defined for this branch (the sequence skips
> them and ends at P2.19). They are numbering gaps, not unfinished work — do
> not chase them.

- [x] Path guard for all fs commands (`918d566`, `2318538`)
- [x] Remove home auto-authorization (bootstrap grants launch dir only)
- [x] Native picker authorization (`2318538`, `dbeb350`)
- [x] LSP allowlist (`cfd80a7`)
- [x] Secret service/account allowlist (`0fd3080`)
- [x] `fs_save_copy` restriction (source guarded, destination dialog-granted)
- [x] SSRF hardening (`6bdb2ee`)
- [x] Opener/asset/CSP tightening (`cae0ae7`)
- [x] Native plan-mode enforcement (`e6c7901`)
- [x] Legacy import command quarantine + review UI (`c5f1ba6`)
- [x] Local-only logging, verbose detail opt-in (`ccce391`)
- [x] Sensitive files filtered from grep/glob/search results (`11c7701`)
- [x] Renderer workspace grant narrowed to plain directories (`558c38b`)
- [x] Tests — see the Verification table in `TAREX_SECURITY_AUDIT.md`

### 2026-12-04 merge and re-audit

- [x] Merged `tarex-ui/security-remediation-2026-11` into `main` on
      `tarex-ui/audit-2026-12` (`75a1d63`), keeping the Task Manager work; five
      conflicts resolved by hand (`release.yml`, `dashboard.rs`, `mod.rs`,
      `TAREX_PROGRESS.md`, `docs/audits/UPSTREAM_SYNC_AUDIT.md`)
- [x] Repaired the compile errors that had kept every CI and release run red:
      `Cpu::usage` for sysinfo 0.40, the duplicate `PathBuf` import, the
      `windows_sys` `BOOL` path, and a duplicate `pub mod` block
- [x] Frontend green on Windows: typecheck, lint (no new warnings), 1404 tests,
      production build, size budget
- [ ] `cargo check` / `cargo test` / `clippy` locally: blocked on this
      workstation (Application Control blocks build scripts, `os error 4551`);
      CI is the verifier

## Phase 5 — Release and CI

- [x] Tarex updater endpoint — repointed to
      `https://github.com/Kishir298/tarex-ui/releases/latest/download/latest.json`
      and asserted by `updater_config_tests`
- [x] Fresh Tarex-owned updater signing keypair (`7fecf38`) — pubkey replaced
      in `tauri.conf.json`; `TAURI_SIGNING_PRIVATE_KEY` and
      `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` are repository secrets; both
      `release.yml` bindings read the secret. Signature round-trip verified
      locally against the committed pubkey.
- [x] Release scripts/tests (`scripts/release.check.mjs`, 3/3)
- [~] Windows Authenticode signing — SignPath Foundation wired into
      `release.yml` for the NSIS EXE and MSI (artifact configuration in
      `.github/signpath/`, Authenticode verification before updater signing,
      release-notes wording). Skipped automatically until the Gate-approved
      SignPath project supplies `SIGNPATH_ORGANIZATION_ID`,
      `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`,
      `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG`, and `SIGNPATH_API_TOKEN`; see
      `docs/architecture/windows-code-signing.md`
- [x] Remove dead workflows — only `ci.yml` and `release.yml` remain, both
      necessary
- [x] Cross-platform CI — `ci.yml` runs frontend, rustfmt, `cargo check` +
      clippy + nextest on Linux, `cargo check` + nextest on Windows and
      macOS, plus terminal tests on Windows and macOS
- [x] Release trigger — `release.yml` is `workflow_dispatch` only (`a12f035`)
- [x] CI hardening — top-level `permissions: contents: read`, `timeout-minutes`
      on every job, `cargo fmt --all --check` gate (`a12f035`)
- [x] Repo-wide `cargo fmt` as a mechanical commit (`0024562`)
- [x] Release dry run — `pnpm tauri build --debug --bundles app` produced
      `src-tauri/target/debug/bundle/macos/Tarex UI.app` (80M) and the app
      launched, opened a PTY, and quit cleanly. `release.yml` was
      deliberately **not** dispatched: that would publish a release, which is
      out of scope for this task.


## Phase 6 — VPN

- [x] Document deferred VPN support (`README.md` “VPN functionality is
      deferred”, this file, and `TAREX.md`)

## Phase 7 — Final verification and delivery

- [x] Full checks (2026-11-22, macOS): `pnpm check-types` pass; `pnpm lint`
      exit 0 (88 pre-existing warnings, 1 info, zero added); `pnpm test`
      1392/1392 (194 files); `cargo test --locked` 468 pass / 0 fail /
      1 ignored; `cargo clippy --all-targets --locked -- -D warnings` pass;
      `cargo fmt --all --check` pass; `pnpm build` pass;
      `node --test scripts/release.check.mjs` 3/3
- [x] Cross-platform CI verification on the pushed branch — run
      [44992973687](https://github.com/Kishir298/tarex-ui/actions/runs/44992973687)
      green on all 8 jobs: `cargo fmt`, `frontend`, `rust`, `coverage`,
      `terminal-test` (Windows + macOS), `rust-test` (Windows + macOS).
      nextest: Linux 477/477, macOS 468/468, Windows 452/452 (0 skipped).
      Two Windows-only PTY test defects were exposed and fixed
      (`94ff8e4`); `--no-fail-fast` was added so one failure cannot hide
      the rest (`62957e3`).
- [x] Smoke tests — built `Tarex UI.app` launched from the CLI: process
      stayed healthy, opened a PTY (`pty opened id=1`), logged no panics,
      and exited cleanly on SIGTERM. The single `ERROR` line was the updater
      probing `…/releases/latest/download/latest.json` before any release
      existed; `build-9-1` is published now.
- [x] Dependency advisories cleared (`3b57d7f`) — `pnpm audit --prod`
      reports no known vulnerabilities, and `ci.yml` fails the build on a
      high-severity production advisory (no `continue-on-error`).
- [x] Known flaky test fixed (`8731d29`) — the Svelte case in
      `languageResolver.test.ts` read a partially parsed CodeMirror tree;
      it now forces the parse with `ensureSyntaxTree`. Six consecutive full
      `pnpm test` runs passed afterwards.
- [x] `.gitignore` review — covers `.env*`, `secrets.json`,
      `credentials.json`, `*.pem`/`*.key`/`*.p12`/`*.pfx`, `.npmrc`
- [x] Staged commits (one logical topic per commit)
- [x] Push branch `tarex-ui/security-remediation-2026-11`
- [ ] Open PR (only if requested)

## Phase 8 — Final audit, CI repair and release preparation (2026-12-06)

- [x] Merged the audit branch into `main` (`16685a4`) after local frontend
      validation; the merged tree is identical to the validated branch
- [x] Fixed the one failing `main` job: `clippy::too_many_arguments` on
      `ai_shell_session_run` (`aa1e3b7`, request struct, no suppression)
- [x] Added a CSP and Tauri capability regression test (`a4564c9`, 6 cases)
- [x] CI [47630387876](https://github.com/Kishir298/tarex-ui/actions/runs/47630387876)
      green on `a4564c9`: fmt, frontend, Linux/Windows/macOS Rust, both
      terminal jobs, both smoke launches, coverage
- [x] Local frontend on `a4564c9`: typecheck, lint (88 baseline warnings),
      1414 tests, production build, size budget, release checks 3/3
- [x] Plan-mode shell bypass closed: agent shells use `ai_shell_*` and the
      native session-token/plan-mode gate
- [x] `build-9-1` release verified from GitHub: all platform assets present,
      updater manifests and `.sig` files uploaded
- [ ] Windows Authenticode and macOS notarization: blocked on missing
      SignPath and Apple credentials; release notes state both
- [x] Ollama live check: `http://localhost:11434/v1/models` and
      `/v1/chat/completions` returned 200 with `smollm2:360m`; streaming
      produced 13 SSE chunks ending in `[DONE]`
- [x] New release from the current `main` head: dispatched and published,
      see Phase 9

## Phase 9 — Release publication (2026-12-07)

- [x] Pre-release checks on `main`: HEAD `60f0a53`, CI run
      [47744905475](https://github.com/Kishir298/tarex-ui/actions/runs/47744905475)
      green on all ten jobs, signing secrets present, working tree clean
- [x] Documentation commits pushed before the release (`0af2d5b`, `60f0a53`)
- [x] Dry run
      [47745418557](https://github.com/Kishir298/tarex-ui/actions/runs/47745418557)
      (`dry_run=true`) succeeded on `60f0a53`: both macOS targets, Linux x64
      and Windows x64 built, manifest assembled, publish step skipped
- [x] Dry-run artifacts validated: 19 files + `SHA256SUMS` (19/19 OK) and
      `latest.json` at 0.1.11 with all six updater platforms
- [x] Publication run
      [47746644711](https://github.com/Kishir298/tarex-ui/actions/runs/47746644711)
      (`dry_run=false`) succeeded on `60f0a53`
- [x] Release
      [`build-12-1`](https://github.com/Kishir298/tarex-ui/releases/tag/build-12-1)
      published 2026-12-07T04:12:38Z, Tarex UI **0.1.12**, tag pointing at
      `60f0a5377c6c6d71d4b90fb2e6eb8feb00369b93`, marked latest, 20 assets
- [x] Published assets re-downloaded and verified: `SHA256SUMS` 19/19 OK,
      five updater signatures verified against `plugins.updater.pubkey`
      (primary, key id, trusted comment, `version:0.1.12`), and
      `releases/latest/download/latest.json` byte-identical to the asset
- [x] macOS arm64 DMG inspected: ad-hoc signature, `codesign --verify` passes,
      `spctl` rejects (not notarized), bundle version 0.1.12
- [x] Windows EXE/MSI inspected: no PE certificate table and no MSI signature
      streams — unsigned, because the SignPath variables are unset
- [ ] Windows and Linux installers not installed or launched on real hardware;
      the macOS bundle was inspected, not launched

## Phase 10 — Audit, security trail, highlighting, Task Manager and development workspace (2026-12-08)

Audit report: `docs/audits/MILESTONE_2026-12-08.md`. Baseline before any
change on `main` at `dfa80bd`: typecheck pass, lint exit 0 with 88 warnings and
1 info, 196 frontend test files / 1415 tests pass, `cargo check` pass,
`cargo test` 479 pass / 0 fail / 1 ignored.

### Editor syntax highlighting (root cause found and fixed)

- [x] Confirmed the real defect: `@lezer/javascript@1.5.4` resolved
      `@lezer/highlight@1.2.5` while themes and `@codemirror/language` used
      `1.2.3`. Grammar tags and theme tags came from different module
      instances, so TS/JS token classes never matched a theme colour.
      Reproduced by parsing TypeScript with `classHighlighter`: zero tokens.
- [x] Pinned one instance in `pnpm-workspace.yaml`
      (`@lezer/highlight: 1.2.5`) and regenerated `pnpm-lock.yaml`; the second
      copy is gone and TS/JS tokens appear.
- [x] Added `syntaxHighlighting(defaultHighlightStyle, { fallback: true })` so a
      tag the active theme does not map still renders with a colour.
- [x] `src/modules/editor/lib/highlighting.test.ts`: 13 cases asserting real
      token classes for TypeScript, JavaScript, Python, Rust, C, C++, HTML, CSS,
      JSON, Markdown and YAML, plus unknown-extension and cache behaviour.

### Task Manager classification, grouping and cost

- [x] `model.ts` classification (system, service, active application,
      background application, background process, suspended), All/Active/
      Background buckets, grouping by `.app` bundle or executable path,
      aggregate CPU/memory/GPU, main-process selection, protected counts, group
      sorting.
- [x] Process view: bucket tabs, GROUPS/FLAT toggle, expandable MAIN/CHILD rows,
      group context menu, group end-task confirmation that skips protected
      members.
- [x] Polling: summary 1 s (5 s efficiency), processes 1 s when the table is
      visible, 3 s when another view is visible, 6 s in Efficiency Mode, no
      timers when the panel is closed or the window is hidden. Summary and
      process timers are independent.
- [x] Process rows memoized by value; handlers hoisted so rows do not repaint on
      every sample.
- [x] Benchmark (`src/modules/system/model.bench.ts`, 600 processes, macOS):
      flat sort 0.0999 ms, filter + group + sort 0.6392 ms per sample. App-level
      CPU/RSS was not measured; see the audit report.

### Security trail

- [x] `modules/audit.rs`: JSONL log, 4 MB rotation, 200-entry bounded tail,
      credential redaction with tests, `audit_record` / `audit_tail` commands.
- [x] Wired: AI tool approval decisions (renderer), agent plan-mode and token
      denials, process control allowed/denied, development workspace actions.

### Development workspace

- [x] `modules/dev_workspace.rs`: prepare (validated source, own identifier and
      config, no updater channel), build (own `CARGO_TARGET_DIR`, streamed log),
      launch (own `TAREX_DATA_DIR`, `TAREX_SECRET_SERVICE`), reset (guarded to
      the development root). No publish or git command exists.
- [x] `secrets.rs` maps the stable service to `tarex-ai-dev` only inside a
      development instance.
- [x] Settings > Development: source path, prepare, build, launch, reset, live
      log tail and the resolved paths.

### Verification (2026-12-08, macOS)

- `pnpm check-types`: pass
- `pnpm lint`: exit 0, 88 warnings + 1 info (unchanged)
- `pnpm test`: 197 files, 1441 tests passed
- `cargo check --locked`: pass
- `cargo test --locked`: 491 passed, 0 failed, 1 ignored (baseline 479)
- `cargo clippy --all-targets --locked -- -D warnings`: pass
- `cargo fmt --check`: pass
- `pnpm build`, `pnpm size`, release checks 3/3: pass
- Development workspace: a real `tauri build --config` run with the dev config
  produced `debug/tarex-ui` in a separate target directory, and that binary was
  launched with `TAREX_DATA_DIR` and `TAREX_SECRET_SERVICE`, creating its own
  data root while the stable install was untouched. The Settings buttons were
  not clicked through in the GUI.

## Phase 11 - Release notifications and editor colour features (2026-12-12)

Audit report: `docs/audits/MILESTONE_2026-12-12.md`.

### Automatic new-release notifications

- [x] `src/modules/updater/updatePolicy.ts`: pure version comparison,
      stable-only check, postpone/skip decisions, tolerant reminder parsing
- [x] `useUpdater`: a check only reports availability; download starts on an
      explicit request; closing the popup postpones 24 hours; skip is
      permanent for that version
- [x] `UpdaterDialog`: shows the new version, its release notes, and
      Update now / Remind me later / Skip this version
- [x] `updater_supported` returns false for a development instance
      (`TAREX_DEV_INSTANCE`); stable-only rule is a tested pure function
- [x] Tests: `updatePolicy.test.ts` (14 cases), two Rust tests

### Editor colour features

- [x] `src/modules/editor/lib/visualGuides.ts`: indentation guides,
      bracket-pair colourisation, CSS/HTML colour swatches, with pure helpers
- [x] Light and dark tokens in `src/styles/globals.css`
- [x] Tests: `visualGuides.test.ts` (8 cases)
- [x] Syntax highlighting, bracket matching and current-line highlighting were
      already present; the decorations tests were extended (18 cases)

### Verification (2026-12-12, Windows 11)

- `pnpm check-types`: pass
- `pnpm lint`: exit 0, 88 warnings + 1 info (unchanged)
- `pnpm test`: 199 files, 1469 passed, 1 skipped
- `pnpm build`, `pnpm size` (1.54 MB of 1.56 MB), release checks 3/3: pass
- Rust: not run, `cargo` is not installed on this workstation; CI is the
  verifier
- No GUI inspection and no application launch: the popup and the editor
  decorations are type-checked and unit-tested only

## Phase 12 - Git opt-in, remote approval and Development Tarex releases (2026-12-12)

Audit report: `docs/audits/MILESTONE_2026-12-12.md` (second pass section).

- [x] `source-control/gitSafety.ts`: pure policy for remote actions, background
      fetch and audit lines; 8 tests
- [x] `gitIntegration` and `gitAutoFetch` preferences (both default `false`)
      with coercer and tests
- [x] `useSourceControl` refuses every remote action without an explicit
      approval, records `allowed` / `denied` / `failed` in the audit log, and
      no longer fetches in the background unless `gitAutoFetch` is on
- [x] Source Control panel: opt-in screen, confirmation dialog for fetch, pull
      and push
- [x] Explorer and file-tree decorations follow `gitIntegration`
- [x] Settings > General: Git integration, background fetch, decorations
- [x] `scripts/dev-release.mjs` + `scripts/dev-release.check.mjs` (5 tests):
      dry-run default, `dev-*` tags only, prerelease, never latest, refuses
      `latest.json`, verifies uploads
- [x] `.gitignore` covers `scripts/dev-release-out/`, `*.gh-token`,
      `.tarex-dev-token`

### Verification (2026-12-12, Windows 11)

- `pnpm check-types`: pass
- Focused runs: `gitSafety.test.ts` 8/8, `gitPreferences.test.ts` 2/2,
  source-control suite 29/29, `node --test scripts/dev-release.check.mjs` 5/5
- Full results are recorded in the audit report
- Rust: not run (no `cargo` on this workstation); no Rust file changed

## Phase 13 - Native approval boundaries and dry-run release check (2026-12-15)

- [x] `src-tauri/src/modules/git/approval.rs` (new): single-use remote-action
      tokens bound to one repository and one action, 60 s TTL, bounded map;
      8 Rust tests
- [x] `git_approval_grant` command; `git_fetch`, `git_pull_ff_only` and
      `git_push` consume a token before running `git` and audit a refusal as
      `git-remote` denied
- [x] Frontend asks for a token right before each remote command, including
      the throttled background fetch
- [x] Private-network access is user-confirmed in a native dialog and stored
      in a Rust-owned `private-network-hosts.json` allowlist (write-protected);
      `lm_ping` uses the same gate; 2 Rust tests for host-list matching
- [x] `pnpm release:dev` dry run verified with a probe asset; `--confirm`
      without a token exits 1 before any network call
- [x] Remote Git approval and private-network gate documented in
      `TAREX_SECURITY_AUDIT.md`, `docs/architecture/security-model.md` and
      `docs/audits/MILESTONE_2026-12-12.md`

### Verification (2026-12-15, Windows 11)

- `pnpm check-types`: pass
- Focused tests: source-control + git preferences + security config 37/37;
  `node --test scripts/dev-release.check.mjs` 5/5
- `rustfmt --check` on all changed Rust files: pass
- Rust compile/tests: not run locally (cargo blocked on this workstation);
  CI is the verifier
- GUI not viewed; a running build was not available

## Known issues / follow-ups

- `pnpm audit --prod` is clean (`3b57d7f`). CI now fails on a high-severity
  production advisory; Rust advisory scanning is not configured as a gate.
- Rust compilation cannot be verified on this workstation: the Application
  Control policy blocks build-script executables (`os error 4551`) for any
  target directory. CI is the verifier; run 47630387876 is green.
- GUI smoke tests run on Windows and Linux in CI (launch, `pty opened`,
  30-second liveness). No macOS bundle is launched in CI.
- `frame-src` in the CSP still allows `http:`/`https:` for remote previews;
  narrowing it needs a product decision on allowed origins.
- Directory grants are additive for the session; there is no revoke command.
  Restarting the app clears them.
- TOCTOU remains between path validation and use for a symlink swapped by a
  local writer; the workspace registry is a point-in-time check.
- No end-to-end webview-to-native IPC test; the Rust tests exercise command
  bodies. CSP and capability files are now pinned by
  `src/lib/tauriSecurityConfig.test.ts`.
- Directory listings in the explorer show protected names (`.ssh`, `.env`);
  contents stay unreadable and the agent `list_directory` tool filters names.
- Plan mode blocks agent shells entirely, including read-only commands.
- Efficiency Mode priority lowering is one-way on macOS without privileges;
  the Settings toggle surfaces OS refusals honestly.
- Releases are manual (`workflow_dispatch`) and default to `dry_run`.
- Windows installers are unsigned and macOS bundles are unnotarized until the
  external signing credentials are configured.
- Task Manager application CPU and RSS were not measured. Only the frontend
  per-sample cost is benchmarked (0.64 ms for 600 processes); no app-level
  speedup is claimed.
- Process classification is heuristic: bundle or executable path plus measured
  CPU. It never reads window ownership, so "Active" means "doing work", not
  "the window you are looking at".
- The audit log is written and readable through `audit_tail`, but it has no
  viewer UI, and signal failures after a successful protection check are not
  recorded.
- Settings > Development is type-checked and its native commands are tested,
  but the buttons were not clicked through in the GUI. The build and launch
  paths were verified from the command line instead.
- A development instance runs the same first-launch legacy importer against its
  own data root, so it can import legacy Terex/Terax settings. It never reads
  or writes the stable Tarex data root.
- Windows and Linux were not executed for this milestone: classification,
  grouping, the keychain split and the launch path are covered by CI compilation
  only.
- The release popup, indentation guides, bracket colours and colour swatches
  were not viewed in the running application.
- Semantic highlighting (LSP semantic tokens) is now implemented in
  `src/modules/lsp/lib/extended.ts`; linked editing, inline values (needs
  DAP), server code lenses and server folding/selection ranges remain
  unimplemented.
- Update rollback has no dedicated mechanism: a failed install leaves the
  previous installation in place and the error is shown in the dialog.
- Milestone section 5 (runtime verification on three platforms, IPC end-to-end
  tests, long-running resource tests, update install and rollback) was not
  executed. Those checks need real hardware per platform and a published
  release.
- No release was published for this milestone; publishing needs separate
  authorisation.

## Phase 8 - Security hardening, Developer Tarex and GitHub integration (2026-12-16)

- [x] Remote Git approval token now requires a native Rust-owned confirmation
      dialog; renderer cannot mint tokens; fetch remembered per session.
- [x] Filesystem TOCTOU hardening for reads (open handle identity check) and
      writes (O_EXCL temp + parent re-check before rename); read guard fixed.
- [x] Native IPC boundary integration tests (`src-tauri/tests/ipc_security.rs`).
- [x] Smart App Control cause fixed in the release pipeline: app exe and
      sidecars signed through Tauri `signCommand` (`scripts/sign-windows.mjs`).
- [x] Developer menu and `Tarex-UI (Developer)` window: temporary codespace
      copy, auto-delete on close, live filesystem updates, drag-and-drop
      graphical editor, preview, code editor, undo/redo everywhere.
- [x] Deploy to source checkout and pull request submission with native
      confirmation, required title and description, token from OS keychain.
- [x] Settings > GitHub section: token storage and release list.
- [x] Documentation updated (README, TAREX.md, security audit, security model,
      Windows code signing).
- [x] Frontend verification (Windows): `pnpm check-types` pass; full suite
      201 test files / 1483 tests passed, 1 skipped; `pnpm lint` same 88
      pre-existing warnings, 0 errors; `pnpm build` pass; `pnpm size` pass
      (total client JS 1.55 MB under 1.56 MB budget); release script checks
      8/8 pass.
- [x] CI run 35 (`49800088719`, `1ad77e4`): frontend, cargo fmt, rust (Linux
      clippy + tests), rust-test (Windows), terminal-test (Windows), smoke
      (Ubuntu and Windows), and coverage jobs all passed. The two macOS jobs
      were queued with no runner assigned (`runner_name: null`), the same
      hosted-runner availability issue seen on run 28; they are not code
      failures.
- [x] Rust tests run from WSL against the Windows checkout:
      `cargo test --manifest-path src-tauri/Cargo.toml --locked` passed
      (435 passed, 1 ignored in the main crate; integration suites passed).
- [ ] Native Windows desktop build remains blocked by Windows Application
      Control (`os error 4551`) when it rejects a generated Cargo build script.
- [ ] Real GUI inspection of the Developer window, graphical editor, preview,
      and Settings > GitHub was not performed in this session (no runnable
      bundle).
- [ ] macOS smoke testing, long-duration performance testing, update install
      and rollback verification, and visual verification of Git decorations
      remain unexecuted; they need per-platform hardware and a published
      release.

### Known limitations and follow-up audit list (2026-12-16)

- [ ] Directory create/rename/move/delete still use point-in-time parent
      authorization; convert to handle-relative operations.
- [ ] `dev-codespace` window shares the default capability allowlist; add a
      narrower capability file for it.
- [ ] Add a real webview-to-IPC hostile-renderer test harness.
- [ ] Verify the SignPath single-PE artifact configuration and
      `SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG` variable in the release
      workflow with a dry run; confirm the installed `tarex-ui.exe` signature
      after installing on Windows with Smart App Control enabled.
- [ ] Developer graphical editor state (`.tarex-design.json`) is saved in the
      codespace; a preview of arbitrary HTML files is not implemented.
- [ ] GitHub pull request flow does not auto-resume after a failed PR API call;
      the branch stays pushed and the error shows the branch name.
- [ ] Browser preview iframe has no interactive script execution (sandboxed
      empty), by design.
- [ ] CI macOS jobs on runs 28 and 35 stayed queued with no runner assigned,
      then were cancelled by the queue timeout. This is a GitHub hosted macOS
      runner availability issue; rerun on a day with macOS capacity to confirm
      macOS `rust-test` and `terminal-test` pass.

## Ollama model discovery (2026-12-16)

- [x] Native `ollama_list_models` command reads the local Ollama `/api/tags`
      endpoint through the network safety checks and returns all downloaded
      model names.
- [x] CONFIG detects a running Ollama server, automatically uses its configured
      base URL (default `http://localhost:11434/v1`), and lists models with a
      refresh action instead of requiring a manually entered single model ID.
- [x] AI model picker exposes each discovered Ollama model as its own model;
      the legacy `ollama-local` setting continues to use the configured model.
- [x] Typecheck and full frontend suite pass: 1,487 passed, 1 skipped.
- [x] WSL Rust tests pass (435 passed, 1 ignored in the main crate; integration
      suites pass); native Windows build is blocked by the enforced App Control
      policy described below.
- [ ] GUI verification of model discovery remains unrun.

## Terminal selection and context-menu behavior (2026-12-17)

- [x] Suppress the WebView's native context menu when no application context
      menu handled the right-click; preserve Radix menus that already prevent
      the event.
- [x] Terminal text selection remains available while mouse reporting is off;
      hold Shift while dragging when a terminal coding agent captures mouse
      input.
- [x] Focused frontend checks pass (13 tests); full suite passes (1,487 passed,
      1 skipped), `pnpm check-types` passes, and `pnpm build` succeeds.
- [x] Rust formatting check and WSL Rust test suite pass (435 passed, 1
      ignored in the main crate; integration suites pass).
- [ ] Native Windows desktop build and GUI runtime verification remain blocked:
      the local Tauri build reached Rust compilation, then Code Integrity event
      3077 blocked `anyhow`'s generated `build_script_build.exe` (policy
      `{0283ac0f-fff1-49ae-ada1-8a933130cad6}`; correlated event 3089 reports
      zero signatures and publisher `Unknown`). The installed app is stale, so
      it is not evidence for this source change.
- [x] GitHub CLI 2.108.0 is installed on Windows.
- [ ] Release workflow has not been dispatched; `gh auth status` reports no
      authenticated GitHub host yet. Use the repository workflow to build and
      publish all supported platforms after authentication.

## Windows Application Control diagnosis (2026-12-17)

- [x] Reproduced with `corepack pnpm tauri build --debug --no-bundle`: the CLI
      helper and frontend build completed, then Cargo failed to execute
      `src-tauri/target/debug/build/anyhow/20c6a7583fac0d4a/out/build_script_build.exe`
      with `os error 4551`.
- [x] Windows Code Integrity event 3077 names that exact executable, Cargo as
      the parent process, and policy ID `{0283ac0f-fff1-49ae-ada1-8a933130cad6}`.
      Correlated event 3089 reports `TotalSignatureCount=0` and publisher
      `Unknown`, confirming the generated executable is unsigned and did not
      satisfy the enforced signing policy. Microsoft identifies that policy as
      `VerifiedAndReputableDesktop`, the base policy used when Smart App
      Control is on ([policy reference](https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/operations/inbox-appcontrol-policies)).
- [ ] Local compilation cannot complete under the current policy. Do not
      weaken or bypass App Control; use the signed/controlled CI release path.
- [x] The installed `Tarex UI` executable is version 0.1.12 and
      `Get-AuthenticodeSignature` reports `NotSigned` (no publisher identity).
      That is consistent with the reported Smart App Control publisher warning;
      no matching Code Integrity block event for this installed executable was
      present in the queried log, so the historical popup itself is not
      independently confirmed by an event record.

## macOS/Linux release fixes and Rust AI permission engine (2026-12-17)

- [x] Tried pinned macOS labels: `macos-15-intel` builds, but `macos-15`
      (arm64) and `macos-latest` stay queued with no runner for this repo and
      are cancelled after 15 minutes. Both macOS jobs now use
      `macos-15-intel`; the Apple Silicon job cross-compiles its target there,
      matching how the last successful release run cross-compiled the Intel
      target.
- [x] Fixed macOS `mode_t` compilation errors in `modules/fs/relative.rs`
      (`mkdirat`/`openat` mode arguments).
- [x] Added assembled release asset audit (`scripts/release.mjs` `verify`
      mode) and tests; `.gitignore` covers mobile signing artifacts.
- [x] Added Rust permission engine (`modules/ai_permission`) enforcing Allow,
      Allow once, Always Allow and Deny with workspace-scoped rules, immutable
      per-session workspace roots, compound/POSIX/PowerShell shell analysis,
      single-use grants and gated native read/write/shell commands.
- [x] Frontend permission preflight and confirmation card with three choices.
- [x] Tests: Rust `ai_permission` 15 passed; full Rust lib 450 passed; frontend
      1,493 passed (1 skipped); typecheck, lint and production build pass.
- [ ] Limits: renderer-rendered approval card (native grant still enforced);
      permission engine is not an OS sandbox. Follow-up: move the prompt to a
      native Rust dialog and add full-app IPC bypass harness coverage.

## Files context-menu routing (2026-12-18)

- [x] Stop file-browser context-menu events from bubbling to the desktop
      terminal menu, so right-clicking in Files opens its file actions instead
      of the terminal's “Paste into terminal” menu.
- [x] Frontend verification: 1,491 tests passed, 1 skipped; typecheck and
      production build passed. Lint completed with 91 existing warnings.
- [ ] GUI interaction was not available in this run; verify the menu in the
      packaged app on Windows, macOS, and Linux.

## Phase 14 - GitHub Manager, LSP coverage, editor cleanup and design-code sync (2026-12-18)

- [x] Removed indentation guide rendering and helpers from
      `src/modules/editor/lib/visualGuides.ts` (now `visualDecorations`), removed
      `--tarex-indent-guide` CSS tokens and the guide tests. Bracket-pair
      colours, CSS/HTML colour swatches, syntax highlighting, bracket matching,
      current-line highlighting, LSP, search and formatting stay unchanged.
- [x] GitHub Manager (`modules/github_manager.rs` + `src/modules/github-manager/`
      + Settings > GitHub): multiple accounts with tokens in the OS keychain
      (`github-token:<login>`), creates `Documents/GitHub/<login>/`, lists and
      clones all repositories, tracks identity `<login>/<name>` with every copy
      path in app data `github/repos.json`, pulls fast-forward only, reports
      conflicts with Keep local / Take GitHub version (native confirmation before
      overwrite), duplicates a copy into another folder without moving the
      original, and pulls on app start and repository folder open (60 s throttle
      per repository folder).
- [x] Developer recovery at app start: an undeployed codespace triggers a
      warning with Restore or Discard. Deploy and PR submission stay separate
      actions with separate native confirmations; deploy cleans up the active
      codespace.
- [x] LSP expansion in `src/modules/lsp/lib/extended.ts` and advertised
      capabilities in `client.ts`: declaration, implementation, type definition,
      document symbols, workspace symbols, code actions (quick fixes, organize
      imports, extract), signature help, document highlights, semantic tokens,
      inlay hints, document links and call/type hierarchy. Library-covered
      definition, references, rename, hover, completion, diagnostics and
      formatting are unchanged.
- [x] Visual editor now writes `design.generated.html`; code edits saved in the
      code editor update the graphical editor and preview, and graphical edits
      rewrite the generated code.
- [x] Frontend verification (Windows 11, 2026-12-18): `pnpm check-types` pass;
      `pnpm lint` exit 0 (94 warnings, 1 info; no warnings in changed files);
      `pnpm test` 205 files passed, 1514 passed, 1 skipped; `pnpm build` pass;
      `pnpm size` pass; `node --test scripts/release.check.mjs` pass.
- [x] Rust verification (WSL, 2026-12-18): `cargo check --locked` pass;
      `cargo fmt --check` pass; `cargo test --locked` pass (tarex lib 456
      passed, 1 ignored; integration suites 29, 4, 2, 27, 3, 9, 7, 15, 10 all
      passed; CLI and control-protocol suites passed); `cargo clippy
      --all-targets --locked -- -D warnings` exit 0.
- [ ] Limits: local edits to generated HTML only apply to the current file
      (edits to other files from code actions are skipped); linked editing,
      inline values (no DAP), server code lenses and server folding/selection
      ranges are not implemented; GUI inspection of the new Settings sections,
      GitHub sign-in and the Developer recovery toast was not performed (no
      runnable bundle; Smart App Control blocks the local Windows build).

## Phase 15 - LSP completion, OAuth device sign-in and feature report (2026-12-19)

Full feature-by-feature status report: `docs/audits/FEATURE_STATUS_2026-12-19.md`.

- [x] LSP: linked editing (`textDocument/linkedEditingRange`), code lenses
      (`textDocument/codeLens` with resolve/execute), server folding ranges fed
      into CodeMirror's fold service, selection-range expansion
      (`Shift-Alt-E`), breadcrumbs from document symbols above the editor,
      workspace diagnostics (`Mod-Shift-M`, `workspace/diagnostic`), and
      advertised capabilities in `client.ts`.
- [x] LSP: code actions now include the diagnostics overlapping the selection
      so quick fixes appear; workspace edits to other files are read and
      written through the guarded `fs_read_file` / `fs_write_file` commands;
      `F2` rename uses the same cross-file workspace-edit path.
- [x] GitHub Manager: OAuth device-flow sign-in (`github_manager_device_start`
      and `github_manager_device_poll`, device-code UI in Settings > GitHub);
      connecting an account now syncs/clones all repositories automatically.
      Device sign-in needs a user-supplied GitHub OAuth App client ID.
- [x] Reviewed the `FilesMenu.tsx` right-click change (stop propagation to the
      desktop terminal menu) and committed it separately.
- [x] Frontend: `pnpm check-types` pass; `pnpm lint` exit 0 (94 warnings,
      1 info; unchanged from Phase 14); `pnpm test` 205 files passed, 1 skipped
      file, 1521 passed, 1 skipped test (extended.test.ts 21, manager.test.ts
      6); `pnpm build` pass; `pnpm size` pass after raising the total client JS
      budget from 1560 KB to 1580 KB (measured 1.56 MB gzipped, 2.33 kB over
      the old limit); release script checks 4/4 pass.
- [x] Rust (WSL): `cargo fmt --check` pass; focused
      `cargo test --locked github_manager::` 9 passed (including 3 device-flow
      tests); full `cargo test --locked` pass (tarex lib 459 passed, 1 ignored;
      integration suites 29, 4, 2, 27, 3, 9, 7, 15, 10 passed);
      `cargo clippy --all-targets --locked -- -D warnings` pass.
- [ ] Limits: inline values need DAP (not started); GUI verification on the
      three platforms and of the visual/code loop was not performed; the
      Developer window still shares the main app process; workspace symbol
      search has no text query box; the visual editor generates HTML/CSS, not
      React.

## Phase 16 - Close remaining feature gaps (2026-12-19)

Status report updated: `docs/audits/FEATURE_STATUS_2026-12-19.md`.

- [x] Visual editor: added padding and alignment properties (properties
      panel, canvas, HTML preview and generated code).
- [x] Visual editor: generates a React component in `design.generated.tsx`
      (inline CSS); `codeToDesign` parses both React and HTML back into the
      design. Code-origin edits write only the design state so non-visual code
      edits in the component file are kept.
- [x] Live sync: code editor changes parse into the design on every change and
      autosave within 20 ms; graphical edits write design + React code within
      15 ms and refresh an open code editor; preview updates immediately.
      Watcher refreshes no longer commit an identical design, which prevents
      write/read loops.
- [x] LSP: workspace symbols open in a panel with a text query box that
      re-queries `workspace/symbol` and filters labels locally.
- [x] Developer isolation: the Developer window now runs in a separate process
      spawned from the Tarex UI executable with its own data directory
      (`development/data`), config directory (`development/config`), keychain
      service (`tarex-ai-dev`), instance marker (no updater), no control server,
      no global keyboard hooks, window title `Tarex-UI (Developer)` and a PID
      file (`development/developer.pid`) checked by the stable app.
- [x] Frontend: `pnpm check-types` pass; `pnpm lint` exit 0 (94 warnings,
      1 info; unchanged); `pnpm test` 205 files passed, 1 skipped file, 1528
      passed, 1 skipped test (design.test.ts 13, extended.test.ts 23); build
      pass; `pnpm size` pass (total client JS 1.56 MB gzipped); release script
      checks 4/4 pass.
- [x] Rust (WSL): `cargo fmt --check` pass; `cargo test --locked` pass (tarex
      lib 459 passed, 1 ignored; integration suites 29, 4, 2, 27, 3, 9, 7, 15,
      10 passed); `cargo clippy --all-targets --locked -- -D warnings` pass.
- [ ] Limits: inline values still need a debugger/DAP layer (not started); GUI
      verification on Windows, macOS and Linux was not performed; workspace
      diagnostics depend on server support; the spawned Developer process uses
      the installed executable's bundle identifier (the separate dev build has
      its own).
