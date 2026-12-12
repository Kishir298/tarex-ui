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
