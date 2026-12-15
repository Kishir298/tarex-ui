# Milestone audit: security, development workspace, decorations and updates

Date: 2026-12-12
Platform verified locally: Windows 11 (frontend only)
Base commit: `e7aece8`

## Scope

The milestone asked for five workstreams:

1. Security hardening (filesystem isolation, TOCTOU, IPC, command permissions,
   AI approvals, secrets, SSRF, audit log, signed updates and rollback,
   regression tests).
2. An isolated local development workspace.
3. VS Code-style file and folder decorations, plus editor colour features.
4. Automatic new-release notifications with dismiss and postpone.
5. Full runtime verification, then a release.

## What already existed before this change

- Security: 14 findings remediated and documented in `TAREX_SECURITY_AUDIT.md`
  (path guard, picker-only grants, LSP allowlist, secret allowlist, SSRF,
  CSP, native plan mode, audit trail, protected-path search filtering). The
  residual risks there are unchanged.
- Development workspace: `src-tauri/src/modules/dev_workspace.rs` prepares,
  builds, launches and resets an instance with its own identifier, data root,
  keychain service and target directory. It has no publish or git command, and
  its generated config has an empty updater channel.
- Decorations: `useGitStatus` derives decorations from the shared source
  control snapshot; `gitStatusColor.ts` maps codes to tints; folder status is
  bubbled up; ignored files never appear because `git status` runs without
  `--ignored`.
- Updates: a manual and background check existed, but it downloaded
  automatically and showed a toast.

## Changes in this pass

### Automatic release notifications

- `src/modules/updater/updatePolicy.ts` (new, pure): version parsing and
  comparison, stable-only check, and the dismiss/postpone decision. A
  pre-release tag never counts as a stable update, and an unparsable version
  never triggers a popup.
- `src/modules/updater/useUpdater.ts`: a check now only reports availability.
  Downloading starts on explicit request. Closing the popup postpones for 24
  hours; "Skip this version" suppresses that version permanently. Both are
  stored in `localStorage` with tolerant parsing.
- `src/modules/updater/UpdaterDialog.tsx`: shows the new version and its
  release notes, with **Update now**, **Remind me later** and **Skip this
  version**. Signature and signed-version verification still happen in the
  native download step before installation is offered.
- `src-tauri/src/lib.rs`: `updater_supported` returns false for a development
  instance (`TAREX_DEV_INSTANCE`), so a dev build is never offered a stable
  update. The platform rule is now a pure function with tests.
- Tests: `src/modules/updater/updatePolicy.test.ts` (14 cases) and two Rust
  tests in `updater_config_tests`.

### Editor colour features

- `src/modules/editor/lib/visualGuides.ts` (new): indentation guides,
  bracket-pair colourisation and CSS/HTML colour swatches, all built on
  CodeMirror decorations. Brackets inside strings, comments, regular
  expressions and templates are skipped. Colour swatches only appear for
  CSS-like languages and are capped at 300 per viewport.
- Tokens `--tarex-indent-guide` and `--tarex-bracket-0..3` added for light and
  dark themes in `src/styles/globals.css`.
- Tests: `src/modules/editor/lib/visualGuides.test.ts` (8 cases) for bracket
  depth, indentation columns, guide counts and colour-literal parsing.

### Decorations regression tests

- `src/modules/explorer/lib/gitStatusUtils.test.ts` gained folder bubbling,
  priority, staged/unstaged separation, non-git folder and ignored-file cases
  (now 18 cases).

## Verification

Run on Windows 11, Node 24.22.1, pnpm 11.9.0.

| Check | Result |
| --- | --- |
| `pnpm install --frozen-lockfile` | pass |
| `pnpm check-types` | pass |
| `pnpm lint` | exit 0, 88 warnings + 1 info (same as baseline) |
| `pnpm test` | 199 files, 1469 passed, 1 skipped (baseline 1441 passed) |
| `pnpm build` | pass |
| `pnpm size` | pass: startup 249.76 kB, total 1.54 MB of 1.56 MB |
| `node --test scripts/release.check.mjs` | 3/3 pass |
| `cargo check`, `cargo test`, `cargo clippy` | not run: `cargo` is not installed on this workstation |

## Second pass: Git boundary and Development Tarex releases

This pass closed the two gaps the first pass named in the workstreams but did
not implement: Git was always on, remote Git actions had no approval step, and
nothing in the repository published a Development Tarex build.

### Git is opt-in and remote actions need approval

- `gitIntegration` and `gitAutoFetch` are new preferences, both default `false`.
  A fresh install makes no Git call at all: the Source Control panel shows an
  enable screen, the file explorer has no decorations, and the hook stops
  refreshing.
- `src/modules/source-control/gitSafety.ts` (new, pure): action labels, the
  approval copy, the rule that only a throttled background fetch may run
  without a fresh confirmation, and the audit detail line. 8 tests in
  `gitSafety.test.ts`.
- `useSourceControl.runRemoteAction` now requires `approval: "confirmed"` for
  fetch, pull and push. Without it the call returns
  `blocked: "approval-required"` and nothing runs. The background fetch path
  returns the same block unless `gitAutoFetch` is on, and it can only fetch.
- Every confirmed action is written to the audit log as `git-remote`
  (`allowed`, then `failed` if the command throws); cancelling the dialog
  records `denied`.
- The panel renders an `AlertDialog` with the upstream and branch before the
  action, and both the panel buttons and the footer Push button go through it.
- Decorations in `FileExplorer`, `useFileTree` and the App wiring check
  `gitIntegration` before using Git status.

### Development Tarex releases

- `scripts/dev-release.mjs` (`pnpm release:dev`) creates a GitHub release for a
  Development Tarex build and uploads its assets, then verifies the uploaded
  names and sizes. It is a dry run unless `--confirm` is passed.
- Isolation is enforced by construction: the tag must match `dev-*`, the
  release is always a prerelease, `make_latest` is `false`, and an asset named
  `latest.json` is refused, so no Stable Tarex install can be offered this
  build. The updater channel in a development build is already empty.
- The token comes from `TAREX_DEV_GITHUB_TOKEN` or `GITHUB_TOKEN` and is never
  printed. `scripts/dev-release.check.mjs` covers tag rules, argument parsing,
  empty files, manifest refusal, checksums and upload verification (5 tests).
- No workflow was added: publishing a development build needs the maintainer's
  own authorisation, so the tool stays a local command.

### Regression tests added in this pass

| Area | Tests |
| --- | --- |
| Remote action policy | `gitSafety.test.ts` 8 |
| Git preferences | `gitPreferences.test.ts` 2 |
| Development release planning | `scripts/dev-release.check.mjs` 5 |

## Third pass: native boundaries and dry-run check (2026-12-15)

- Remote Git approvals moved into Rust. `git_approval_grant` mints a
  single-use token bound to one repository, one action (`fetch`, `pull`,
  `push`) and a 60 second TTL. `git_fetch`, `git_pull_ff_only` and `git_push`
  consume the token before running `git`; a missing, reused, expired or
  mismatched token is refused and recorded in the audit log as `git-remote`
  denied. Eight Rust tests cover the token rules. The renderer requests a
  token right before each command (including the throttled background fetch)
  and passes it to the command.
- Private-network access became user-confirmed. When a request through
  `ai_http_request`, `ai_http_stream` or `lm_ping` resolves to a loopback or
  private address, Rust shows a native confirmation dialog and stores the
  accepted host in a Rust-owned `private-network-hosts.json` allowlist
  (write-protected in `fs::protect`). `lm_ping` uses the same gate instead of
  hardcoding the opt-in. Two Rust tests cover the host-list matching.
- `pnpm release:dev` was executed as a dry run with a probe asset: it printed
  the plan (tag, prerelease, never latest, size, sha256) and created nothing.
  With `--confirm` and no token it exited 1 before any network call.

## Outstanding limitations

- The Rust change (`updater_supported`) is not compiled locally; CI is the
  verifier.
- No application was launched and no GUI was inspected. The new popup buttons,
  indentation guides, bracket colours and colour swatches are type-checked and
  unit-tested only. Someone must open a CSS/HTML/TS file and the About dialog
  and look at them.
- Semantic highlighting from the language server is not implemented. The LSP
  client does not request semantic tokens.
- Rollback has no dedicated mechanism. A failed install leaves the previous
  installation in place and the error is shown in the updater dialog, but there
  is no signed previous-version package to restore automatically.
- Paragraph 5 of the milestone (installation and launch on Windows, macOS and
  Linux, IPC end-to-end tests, long-running resource tests, update installation
  and rollback) was not executed. Those checks need real hardware per platform.
- No release was published and no tag was created. Publishing needs separate
  authorisation.
- The milestone asked for sub-agents; this environment has no sub-agent tool,
  so the work was done in one session.
- The Git opt-in screen, the approval dialog and the settings switches were not
  viewed in the running application. They are type-checked and their policy is
  unit-tested only.
- The remote Git approval token is minted by the renderer through
  `git_approval_grant`, so a compromised renderer could mint a token itself.
  The token still makes the approval explicit, single-use, action- and
  repository-bound, and audited at the native boundary; a hard boundary
  against a hostile webview would need the confirmation itself in Rust.
- `scripts/dev-release.mjs` was tested against local pure functions and a dry
  run, never against the GitHub API: its network paths (release creation,
  asset upload) were not executed.
- No Development Tarex build was produced or published in this pass.
- Rust was not compiled locally (cargo is blocked on this workstation); CI is
  the verifier for the approval-token and private-host changes.
- TOCTOU between path validation and use remains accepted: closing it needs a
  descriptor-relative filesystem layer (`openat2`/handle-based checks), not a
  point-in-time canonical check.
- `frame-src` stays `http:`/`https:` because the preview address bar accepts
  arbitrary user origins; the iframe sandbox is the containment.
