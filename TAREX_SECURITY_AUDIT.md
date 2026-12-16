# Tarex UI — Security Audit and Remediation

Date: 2026-11-11 (merged and re-audited 2026-12-04)
Status: remediation merged into `main` via `tarex-ui/audit-2026-12`; see Residual risks.

## Threat model

Tarex is a local desktop terminal, editor, and AI agent. The primary untrusted inputs are:

- Model output and prompt-injected content that drives agent tools.
- Project files, repository names, terminal output, and web content shown in the UI.
- Renderer content if a remote URL or crafted asset ever enters the webview.
- Legacy Terex data imported on first launch.

The security boundary must not rely on UI text or prompt instructions. Native commands must enforce path, process, secret, and command constraints.

## Findings and fixes

### Critical / High

1. **Unrestricted filesystem reads and writes**
   - Finding: `fs_read_file`, `fs_write_file`, `fs_stat`, and `fs_canonicalize` resolve paths without checking `WorkspaceRegistry`.
   - Impact: a compromised renderer or prompt-injected tool can read/write outside the active workspace.
   - Fix: require a `PathAccess` guard for all filesystem commands. Agent tools use an explicit workspace-only scope. UI paths are authorized by native pickers, workspace roots, or explicit user confirmation.
   - Status: **fixed** — every `fs_*` command now resolves through `ensure_authorized_path` (full reconstructed path, sensitive rules before the workspace check).

2. **Home directory automatically authorized**
   - Finding: `bootstrap_registry` authorizes the home directory on every launch.
   - Impact: the workspace boundary is effectively the entire home directory.
   - Fix: remove automatic home authorization. Authorize only the launch workspace and explicitly selected paths.
   - Status: **fixed** — `bootstrap_registry` no longer grants home; Home is granted only by the explicit workspace picker on boot.

3. **Renderer can authorize arbitrary paths**
   - Finding: `workspace_authorize(path)` trusts any renderer-supplied path.
   - Impact: an XSS or compromised renderer can expand its own access.
   - Fix: add native folder/file picker commands that return one-time authorization tokens; `workspace_authorize` only accepts a path proven to come from a native picker or an explicit user confirmation flow.
   - Status: **partially fixed**: file open/save now requires native `dialog_open_files` / `dialog_save_as`, which mint picked-path grants in Rust. `workspace_authorize` still exists because folder views need to select a project without a dialog; as of 2026-12-04 it accepts only an existing directory and refuses protected locations, so it can no longer widen access to a single file or to `~/.ssh`, `/etc`, `/proc`. A compromised renderer can still grant a normal directory outside the current workspace; see Residual risks.

4. **Arbitrary LSP process execution**
   - Finding: `lsp_spawn` accepts command, args, env, and root from the renderer.
   - Impact: arbitrary local code execution.
   - Fix: allowlist known LSP commands and arguments; restrict environment keys; require the root to be an authorized workspace; reject shells and interpreter `-e` forms.
   - Status: **fixed** — preset allowlist of 18 known servers, validated command/args/env bounds, registered custom servers persisted Rust-side, and a native confirm dialog before any custom server runs.

5. **Arbitrary copy source/destination**
   - Finding: `fs_save_copy` copies any readable source to any absolute destination.
   - Impact: exfiltration of sensitive files through a user-visible save dialog.
   - Fix: source must be authorized; destination must come from a native save dialog. Never follow symlinks outside the authorized source.
   - Status: **fixed** — `fs_save_copy` authorizes the source and requires the destination to be a Rust-minted writable grant from `dialog_save_as`.

6. **Unscoped secret access**
   - Finding: `secrets_get`, `secrets_set`, `secrets_delete`, and `secrets_get_all` accept arbitrary service/account names.
   - Impact: a compromised renderer can read other applications' keychain entries.
   - Fix: restrict service to `tarex-ai` and accounts to a known provider/endpoint allowlist. Add explicit legacy credential import command for the old `terax-ai` service.
   - Status: **fixed** — service fixed to `tarex-ai`, accounts limited to a provider allowlist plus `compat-*-api-key`; legacy `terax-ai` values stay behind an explicit import prompt.

7. **Plan mode enforced only by prompt**
   - Finding: plan mode adds prompt text; native writes/spawns are not blocked.
   - Impact: a model can ignore the prompt and mutate the workspace.
   - Fix: store plan mode state natively. Reject mutating agent commands and process spawns while plan mode is active unless a user-approved diff is applied.
   - Status: **fixed** — plan mode and an agent session token live in Rust; `ai_write_file` / `ai_create_file` / `ai_create_dir` refuse writes without a live token and refuse them outright while plan mode is on. `ai_shell_session_open` / `ai_shell_session_run` / `ai_shell_bg_spawn` apply the same gate, so a plan cannot mutate through a shell instead of a write tool.

### Medium

8. **Broad opener capability**
   - Finding: `opener:allow-open-path` allows `**`.
   - Impact: opening arbitrary paths/executables from renderer content.
   - Fix: remove the broad permission. Add a native `open_path` command that validates the path against authorized files and known safe operations, or use opener URL-only permissions.
   - Status: **fixed** — `opener:allow-open-path` (scope `**`) removed; a Rust `open_path` command authorizes through the path registry and refuses payloads the OS would execute.

9. **Broad asset protocol scope**
   - Finding: asset protocol scope is `**`.
   - Impact: renderer can load arbitrary local files as images/media.
   - Fix: add a custom asset protocol or validate paths against the path registry; restrict scope to app cache/assets where possible.
   - Status: **fixed** — the asset protocol scope is `$RESOURCE/**`, and every path authorization is mirrored into it by a registry hook, so previews reach exactly what `fs_*` allows.

10. **CSP too broad**
    - Finding: `connect-src` allows all `https:` and localhost; `frame-src` allows `http:`/`https:`.
    - Impact: increased exfiltration and framing surface.
    - Fix: keep only required provider endpoints and local preview origins; use an allowlist for frames and document preview needs.
    - Status: **fixed** — `connect-src` narrowed from `https:` to `api.groq.com` and `api.openai.com` (plus `ipc:` and localhost). Residual: `frame-src` still allows `http:`/`https:` — see Residual risks.

11. **SSRF edge cases in local proxy**
    - Finding: audit identified IPv4-mapped IPv6 and metadata/link-local gaps.
    - Impact: local proxy could reach unintended local services.
    - Fix: normalize IPs, block IPv4-mapped IPv6, loopback, link-local, unique-local, unspecified, and cloud metadata ranges. Resolve DNS and re-check before connect. Add tests.
    - Status: **fixed** — link-local/cloud-metadata, loopback, RFC1918, CGNAT, benchmarking, IETF, IPv4-mapped/compatible IPv6, `fe80::/10`, `fc00::/7` and `fd00:ec2::/48` are all classified; redirects are followed manually with per-hop revalidation and header stripping.

12. **Legacy import risks**
    - Finding: automatic import can carry command-bearing settings and stale process state.
    - Impact: imported commands or suspended PIDs could be activated unexpectedly.
    - Fix: import only known non-secret files; skip `suspended-processes.json`, `secrets.json`, and window state; reject symlinks; validate JSON; flag imported LSP/formatter/agent commands for review; subject them to new allowlists.
    - Status: **fixed** — the import allowlists files, rejects symlinks, validates JSON, skips `suspended-processes.json`/`secrets.json`/window state, and now holds `terminalShell`, `editorCustomFormatCommand`, `agentLaunchCommands` and `lspCustomServers` in a quarantine file that only a user review can activate.

### Low

13. **Verbose diagnostics**
    - Finding: process paths/names can be logged in debug output.
    - Fix: keep logs user-local and avoid logging secrets, full environment, or credential values.
    - Status: **fixed** — release builds log only to the app log directory, full LSP command lines/spawn records are `debug`-level, and the crate logs no secrets, environment dumps, or credential values (`TAREX_LOG=debug|trace` opts back in locally).

14. **Sensitive files exposed through search results**
    - Finding: the native deny-list gated direct reads and writes, but `fs_grep`, `fs_glob`, `fs_search` and `fs_list_files` returned paths and content from an authorized workspace root without applying it. A project `secrets.json`, `*.pem` or `.env` was reachable through an agent search even though opening it was refused.
    - Impact: credential material could enter model context through search, which is exactly the path the AI tools use.
    - Fix: every search and listing surface applies `fs::protect::readable_violation` to each candidate before returning it.
    - Status: **fixed** (2026-12-04): regression tests in `src-tauri/tests/fs_sensitive_paths.rs` cover grep content, glob paths, fuzzy search and the file listing.

## Verification

Run on macOS on 2026-11-21 against `tarex-ui/security-remediation-2026-11`:

| Check | Result |
| --- | --- |
| `cargo test --locked` | **468 passed**, 0 failed, 1 ignored |
| `cargo clippy --all-targets --locked -- -D warnings` | pass |
| `cargo fmt --all --check` | pass (after a dedicated repo-wide rustfmt commit) |
| `pnpm check-types` | pass |
| `pnpm lint` | exit 0, 88 warnings + 1 info (pre-existing baseline, none added) |
| `pnpm test` | **1392 passed**, 0 failed (194 files) |
| `pnpm build` | pass |
| `node --test scripts/release.check.mjs` | 3/3 |

Re-verified on Windows on 2026-12-04, after merging that branch into `main`
and adding the search-result filtering:

| Check | Result |
| --- | --- |
| `pnpm install --frozen-lockfile` | pass |
| `pnpm check-types` | pass |
| `pnpm lint` | exit 0, 88 warnings + 1 info (unchanged from baseline) |
| `pnpm test` | **1404 passed**, 1 skipped (194 files) |
| `pnpm build` | pass |
| `pnpm size` | pass (all budgets) |
| `cargo fmt --all --check` | pass |
| `cargo test` / `clippy` / `cargo check` | **not run locally**: this workstation's Application Control policy blocks every Rust build-script executable (`os error 4551`). Verification comes from the CI `rust`, `rust-test` and `rustfmt` jobs. |

Test coverage added by this remediation: path/symlink escapes, sensitive-path
and picked-path rules, Rust-owned file protection, LSP preset allowlist and
request validation, secrets service/account allowlist, plan-mode and
session-token rejection, SSRF range classification and per-hop redirect
validation, legacy-import quarantine, and log target/level configuration.

One transient frontend failure was observed on a single run and did not
reproduce in three consecutive full runs; it matches the pre-existing flaky
`languageResolver.test.ts` recorded in `TAREX_PROGRESS.md`.

Cross-platform proof (Linux/Windows compile and test) comes from CI on the
pushed branch rather than this macOS session.

## 2026-12-16 hardening pass

### Findings and fixes

15. **Renderer could mint its own Git approval token.** `git_approval_grant`
    accepted `repoRoot` and `action` from the renderer and returned a token
    without any user interaction. A compromised webview could call it and then
    run `git_fetch`, `git_pull_ff_only` or `git_push`, bypassing the intended
    human-approval boundary.
    - Fix: `git_approval_grant` is now async and shows a native confirmation
      dialog owned by Rust before minting any token. The in-app remote dialog
      was removed so the native prompt is the single approval step. A declined
      prompt is audited as `git-remote` denied. Only the read-only `fetch` is
      remembered per repository for the process lifetime; push and pull always
      ask again.
    - Status: **fixed** (`src-tauri/src/modules/git/commands.rs`,
      `src-tauri/src/modules/git/approval.rs`,
      `src/modules/source-control/useSourceControlPanel.ts`,
      `src/modules/source-control/SourceControlPanel.tsx`).

16. **Filesystem TOCTOU window between validation and use.** The workspace
    check canonicalized a path and returned it, then commands reopened the path
    or wrote to it later. A local writer could swap a component to a symlink in
    between.
    - Fix: `fs_read_file` opens the file first, re-canonicalizes the path,
      re-authorizes the resolved path, and compares the open handle identity
      with the path (device/inode on Unix; creation time, write time and size on
      Windows). `fs_write_file` writes a new O_EXCL temp file in the target
      parent and re-checks the parent canonical path and authorization
      immediately before the atomic rename; a symlink at the target name is
      replaced, never written through.
    - Also fixed: `fs_read_file` used the write-tier guard, which blocked reads
      of system directories that the read tier allows. It now uses
      `ensure_authorized_path`.
    - Status: **fixed** for file reads and writes; directory rename/move/delete
      still authorize by canonical parent and remain point-in-time. See
      Residual risks (`src-tauri/src/modules/fs/file.rs`).

17. **No end-to-end IPC security tests.** The Rust unit tests covered command
    bodies, but no integration test pinned the boundary guards together.
    - Fix: added `src-tauri/tests/ipc_security.rs`, covering workspace escapes,
      sensitive names inside an authorized workspace, symlink escapes, Rust-owned
      files, single-use repo/action-bound Git tokens and fetch-only session
      memory.
    - Status: **partially fixed**. These are native-boundary integration tests,
      not a real webview-to-IPC test with a hostile renderer. See Residual risks.

18. **Smart App Control blocked the installed Windows app (publisher
    confusion).** Only the NSIS/MSI installers were Authenticode-signed by the
    release workflow; the `tarex-ui.exe` app binary and the `tarex-cli.exe`
    sidecar inside them stayed unsigned. Windows Smart App Control blocks an
    unsigned app executable even when the installer is signed.
    - Fix: the release workflow now sets Tauri `bundle.windows.signCommand`
      when SignPath is configured. `scripts/sign-windows.mjs` submits each PE
      file to SignPath (`SubmitWithArtifact`), waits for completion and writes
      the signed bytes back before packaging. A new single-PE artifact
      configuration lives at
      `.github/signpath/windows-single-pe-artifact-configuration.xml` and is
      selected by the new
      `SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG` repository variable.
    - Status: **fixed in the release pipeline**. Local unsigned builds are still
      blocked by Smart App Control by design; the variable and SignPath project
      configuration must be set by the maintainer.

### New concerns noted during this pass

- The Developer window (`dev-codespace`) uses the default capability set,
  including updater, process restart, store and notification permissions. It is
  a developer tool opened by the user, not a sandbox against a hostile webview.
- The GitHub token is stored in the OS keychain as `github-token` and read by
  the renderer for the pull request form. Like provider API keys, a compromised
  renderer can read it through `secrets_get`.
- `github_submit_pr` takes the token as an IPC argument and injects it into Git
  through process environment variables (not command-line arguments), so it is
  not visible in the process table or the audit log.
- Pull request submission refuses a dirty source checkout and requires the
  authorized Tarex source checkout, a non-empty title and description, and a
  native confirmation before committing or pushing.
- Development codespace copies skip `.git`, `node_modules`, build output,
  `.secrets`, generated release folders and symlinks in both directions.

## Residual risks

- **The renderer is still a trusted UI surface.** These changes stop a
  prompt-injected model tool or remote content from bypassing native
  constraints; they do not (and cannot) stop a fully compromised webview,
  which can already drive the PTY. The path registry, session tokens,
  native confirmation dialogs and plan-mode gate are defense in depth, not a
  boundary against a hostile renderer.
- **Directory mutations still have a point-in-time TOCTOU window.** File reads
  verify the open handle after opening and file writes re-check the parent
  before the atomic rename, but create, rename, move and delete still authorize
  by the canonical parent once and then act. Closing that fully needs
  handle-relative (`openat`-style) operations.
- **Windows handle identity is weaker than Unix.** Unix compares device and
  inode; Windows compares creation time, last write time and size because the
  standard library does not expose the file index on every supported toolchain.
- **No real webview end-to-end IPC security test.** `ipc_security.rs` calls the
  native guards directly; it does not drive a hostile webview through Tauri IPC.
  That needs a dedicated test harness and real platform webviews.
- **Developer window capability scope.** The `dev-codespace` window shares the
  default capability allowlist in
  `src-tauri/capabilities/default.json`. A narrower capability file for that
  window would reduce plugin access if the codespace view is ever treated as
  less trusted than the main window.
- **macOS CI cancellation on run 28 was external.** Both `macos-latest` jobs
  were marked cancelled after 15 minutes with no steps started and no logs
  (`BlobNotFound`); the push run was retried by later commits and a fresh run
  is used for verification.
- **Private-network access is user-confirmed (closed 2026-12-15).**
  `ai_http_request`, `ai_http_stream` and `lm_ping` still accept private and
  loopback destinations for local model servers, but the renderer's
  `allow_private_network` flag is no longer sufficient on its own: when a
  request resolves to a loopback or private address, Rust shows a native
  confirmation dialog (`src-tauri/src/modules/net.rs`). The accepted host
  is stored in a Rust-owned `private-network-hosts.json` allowlist (write-
  protected in `fs::protect`) so the same host does not ask again. `lm_ping`
  goes through the same gate instead of hardcoding the opt-in. A denied
  prompt is recorded in the audit log as `net-private-host`. Cloud-metadata
  hosts and link-local addresses stay blocked regardless
  (`IpKind::BlockedMetadata`), DNS-rebinding pinning still applies, and
  every redirect hop is re-validated and re-confirmed when it reaches a
  new private host. The renderer can still trigger the dialog; it cannot
  reach a new private destination without the user's answer.
- **Plan mode blocks agent shell execution entirely.** `bash_run` and
  `bash_background` are refused at the native boundary while plan mode is on,
  because a shell can write files as easily as a write tool. Read-only
  investigation in a plan goes through `read_file`, `grep`, `glob` and
  `list_directory`. The app's own process management uses the separate
  `shell_*` commands and is unaffected.
- **`opener:default` lets the renderer open `http:`, `https:`, `mailto:`
  or `tel:` URLs only — no other schemes.** The permission set is
  `allow-open-url` + `allow-reveal-item-in-dir` + `allow-default-urls`
  (`tauri-plugin-opener` 2.7.0, `permissions/default.toml`), and
  `allow-default-urls` scopes URLs to `mailto:*`, `tel:*`, `http://*` and
  `https://*` — in particular **no `file:` and no `javascript:`**. It also
  reveals a path in the file manager; `revealItemInDir` is genuinely used
  and must not be removed as a dead capability — the three call sites are
  `src/modules/explorer/lib/contextActions.ts:19`,
  `src/modules/desktop/FilesMenu.tsx:73`, and
  `src/modules/editor/ImagePreview.tsx:46`. Opening local *paths* was
  removed from the capability; only URL opening and reveal remain. Worst
  case is driving the user's browser to a hostile page, not code execution.
- **`frame-src` still allows `http:` and `https:`, and cannot be safely
  narrowed to a fixed host list.** `connect-src` is now an allowlist of the
  two provider endpoints plus localhost, but the preview address bar
  normalizes user-entered input into arbitrary origins:
  `normalizeUrl` in `src/modules/preview/PreviewAddressBar.tsx:236` accepts
  any domain-shaped string and returns `https://<input>` (and any raw
  `http:`/`https:` URL unchanged), and the preview iframe loads that URL
  directly (`src/modules/preview/PreviewPane.tsx:157`). Any fixed origin
  allowlist would break the preview feature, so `frame-src` stays open.
  What contains a hostile frame is the sandbox, not the CSP: the iframe
  (`PreviewPane.tsx:166`) is sandboxed with
  `allow-scripts allow-same-origin allow-forms allow-popups
  allow-popups-to-escape-sandbox allow-downloads` and omits
  `allow-top-navigation` and `allow-top-navigation-by-user-activation`, so
  it cannot navigate the parent webview (asserted by
  `src/modules/preview/PreviewPane.test.ts`).
- **An accepted custom formatter runs without per-run confirmation.** That is
  the point of the review: the user saw and applied it. Declining it at the
  quarantine prompt leaves it inert.
- **Asset-protocol grants are additive for the session.** Revocation would
  require clearing the registry; restarting the app clears them.
- Hardware details may require platform commands; these are fixed-argument,
  read-only, and never accept model/user input.
- **Directory listings still reveal protected names.** The explorer and
  `list_directory` show that `~/.ssh` exists (names only); contents remain
  unreadable. Hiding names as well would break ordinary dotfile browsing, so
  the boundary is content, not existence.
- **The workspace path-guard tests now run on every platform.** The
  Windows-only helpers stay `#[cfg(windows)]`, while the shared guard suite is
  compiled everywhere. CI runs the suite on Linux, Windows and macOS.
- Legacy API key import is explicit and user-confirmed; keys are never logged
  and never leave the OS keychain.
