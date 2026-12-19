# Security model

This guide elaborates on `TAREX.md`. If anything here conflicts with `TAREX.md`, `TAREX.md` wins.

Tarex runs shells, reads and writes files, and sends data to AI providers. The security model is defense-in-depth: no single guard is enough, so every boundary validates input before acting on it.

## Boundaries

The main trust boundaries are:

1. **IPC boundary** - commands registered in `src-tauri/src/lib.rs`, gated by `src-tauri/capabilities/default.json`.
2. **File-system boundary** - every renderer-supplied path is authorized in Rust (`ensure_authorized_path` / `ensure_writable_path` in `src-tauri/src/modules/workspace.rs`), not only by the frontend deny-list in `src/modules/ai/lib/security.ts`. PTY spawn goes through the workspace authorization registry.
3. **Network boundary** - AI HTTP proxy in `src-tauri/src/modules/net.rs` with SSRF and DNS-rebinding defenses.
4. **Secret-storage boundary** - keys live in the OS keychain, never on disk or in `localStorage`.
5. **Terminal escape-sequence boundary** - OSC sequences are parsed and acted on, but never blindly trusted to mutate state.

The frontend checks are a usability layer. The Rust checks are the ones that
hold when the renderer is hostile, so a new command must not rely on the
TypeScript side alone.

## Secret-path deny-list

`src/modules/ai/lib/security.ts` refuses reads and writes of obvious secret paths. This applies **on both read and write** and must never be bypassed.

Blocked categories include:

- Files: `.env*`, `*.pem`, `*.key`, `*.p12`, `id_rsa*`, `known_hosts`, `credentials`, `service-account*.json`, and similar.
- Directories: `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.kube`, `~/.config/gh`, `~/.git`, system dirs (`/etc`, `/proc`, `/sys`), and Windows credential stores.
- System write prefixes: `/etc/`, `/var/db/`, `/usr/bin/`, `/windows/`, `/program files/`, etc.

The comparison surface normalizes paths: backslashes to forward slashes, strips Windows drive letters, strips NTFS alternate data streams, strips trailing dots/spaces, lowercases, and collapses duplicate slashes. Protected directories are matched as exact path or descendant, not raw substring.

`checkReadableCanonical` and `checkWritableCanonical` also canonicalize the path and re-check the resolved form so a symlink at an innocent path pointing into `~/.ssh` is caught.

The same rules are re-applied natively by `ensure_authorized_path` /
`ensure_writable_path` in `src-tauri/src/modules/workspace.rs`: renderer-supplied
paths are canonicalized, checked against `src-tauri/src/modules/fs/protect.rs`,
and required to resolve inside an authorized root. The rules also apply to
**search results**: `fs_grep`, `fs_glob`, `fs_search` and `fs_list_files` skip
any candidate that fails `readable_violation`, so a workspace `.env` or
`secrets.json` cannot reach model context through a query. File open/save no
longer accept a path from the renderer at all: `dialog_open_files` /
`dialog_save_as` run the native picker in Rust
(`src-tauri/src/modules/dialog.rs`), and `open_path` refuses executable
payloads (`.app`, `.appex`, extensionless binaries, and known executable
extensions) before handing anything to the OS opener.

## Workspace authorization registry

`WorkspaceRegistry` (`src-tauri/src/modules/workspace.rs:20`) tracks directories that PTY spawn, git commands, and AI tools are allowed to operate in.

- `workspace_authorize` adds a directory. It is the one grant the renderer can
  still request, because folder views must select a project without a dialog;
  it accepts only an existing directory and refuses protected locations.
- `authorize_spawn_cwd` rejects a spawn cwd outside an authorized root.
- `authorize_user_spawn_cwd` registers the user's chosen cwd as a new root instead of rejecting it.
- The registry is bootstrapped with the launch directory only. Home is
  deliberately not granted: a blanket home grant would make every workspace
  check a no-op under `$HOME`.

This is the allow side of the file-system boundary. Any new feature that spawns a shell or mutates files outside the current workspace must interact with this registry.

The registry also owns an **asset grant hook**. When the frontend registers a
granted asset path, Rust replays it as a `Fn(&Path)` callback so every
`asset:` load passes through the same authorization instead of trusting the
asset-protocol scope. `tauri.conf.json` therefore scopes `assetProtocol` to
`$RESOURCE/**` rather than `**`.

## Renderer capability surface

`src-tauri/capabilities/default.json` is deliberately narrow. Notable entries:

- **No `opener:allow-open-path`.** Local paths cannot be opened from the
  renderer. `opener:default` remains, which allows opening `http:`, `https:`,
  `mailto:` and `tel:` URLs in the system browser and revealing a path in the
  file manager. The set is exactly `allow-open-url` +
  `allow-reveal-item-in-dir` + `allow-default-urls` (`tauri-plugin-opener`
  2.7.0, `permissions/default.toml`), and `allow-default-urls` scopes URLs
  to `mailto:*`, `tel:*`, `http://*` and `https://*` — no `file:` and no
  `javascript:`. `revealItemInDir` is genuinely used, not a dead capability:
  `src/modules/explorer/lib/contextActions.ts:19`,
  `src/modules/desktop/FilesMenu.tsx:73`, and
  `src/modules/editor/ImagePreview.tsx:46`.
- **`frame-src` stays `http:`/`https:` by necessity.** The CSP in
  `src-tauri/tauri.conf.json` cannot narrow frames to a fixed host list
  because the preview address bar accepts arbitrary user-entered origins:
  `normalizeUrl` (`src/modules/preview/PreviewAddressBar.tsx:236`) turns any
  domain-shaped input into `https://<input>`, and the iframe loads it
  (`src/modules/preview/PreviewPane.tsx:157`). The containment is the
  sandbox instead: `PreviewPane.tsx:166` grants scripts/same-origin/forms/
  popups/downloads but omits `allow-top-navigation` and
  `allow-top-navigation-by-user-activation`, so a hostile frame cannot
  navigate the parent webview (`src/modules/preview/PreviewPane.test.ts`
  asserts this).
- **LSP spawns** go through `src-tauri/src/modules/lsp/policy.rs`: a preset
  allowlist of known servers with bounded argument templates. A custom server
  requires a native confirmation, and the answer is stored in a file the
  renderer cannot write.
- **AI plan mode** is enforced at the native boundary by
  `src-tauri/src/modules/ai_session.rs`. Writes under plan mode require a
  session token minted by `ai_session_create`; user and editor writes do not.
- **Remote Git actions need a native approval token.** `git_fetch`,
  `git_pull_ff_only` and `git_push` consume a single-use token minted by
  `git_approval_grant` and bound to one repository and one action (60 s TTL,
  `src-tauri/src/modules/git/approval.rs`). `git_approval_grant` shows a native
  confirmation dialog owned by Rust and only mints a token after the user
  answers it; the renderer cannot mint its own token. A direct IPC call without
  a fresh token is refused and audited as `git-remote` denied. Only the
  read-only fetch is remembered for the session after its first confirmation.
  Git integration and background fetch are opt-in preferences, both off by
  default.
- **Filesystem TOCTOU checks.** `fs_read_file` opens the file first, then
  re-canonicalizes the path and compares the open handle identity with the path
  (device/inode on Unix). `fs_write_file` writes a new temp file in the target
  parent and re-checks the parent canonical path and authorization immediately
  before the atomic rename. A symlink swap between the pre-check and use fails
  the post-check instead of reaching the new target.
- **Developer codespace.** The Developer menu copies the Tarex source tree into
  an isolated codespace under the app data directory, skipping `.git`,
  `node_modules`, build output, secrets and symlinks. The Developer window runs
  in a separate process spawned from the Tarex UI executable with its own data
  directory, config directory, keychain service, instance marker (no updater)
  and no control server. Deploy back to the source checkout and pull request
  submission both require a native confirmation dialog. Closing the Developer
  window keeps the codespace for recovery. The `dev-codespace` window uses its
  own narrow capability file and is a developer tool, not a sandbox against a
  hostile webview.
- **Secrets** are allowlisted by service and account in
  `src-tauri/src/modules/secrets.rs`.
- **Legacy import** strips command-bearing settings into a Rust-owned
  quarantine file (`src-tauri/src/modules/shared_storage.rs`) that is applied
  or discarded through an explicit review prompt, never silently.

## AI tool approval flow

The native Rust permission engine (`src-tauri/src/modules/ai_permission/`) is the authority for every AI agent tool call. The renderer preflight only decides when to ask the user; it cannot mint grants.

- `ai_session_create(workspace_root)` issues a fresh agent session token bound to one canonical workspace root. The binding is immutable for the life of the token.
- Every gated call sends the session token, tool, arguments and cwd to `ai_permission_check`. Rust first evaluates the native plan-mode gate, then the request safety and shell analyzer:
  - Operations contained in the session workspace with no risky semantics return `allow` and run without a dialog.
  - Requests that leave the workspace (absolute paths, `..`, symlinks, redirection, `cd`, chained or compound commands, environment expansion, globs) or use dynamic or malformed shell syntax return `ask` with a pending request id.
  - Catastrophic operations (`rm -rf /`, `rm -rf ~`, sudo, `mkfs`, raw disk writes, piping downloads to a shell, sensitive credentials such as `.env` or `~/.ssh`) return `deny`.
- The UI renders exactly three choices for `ask`: **Allow once**, **Always Allow**, **Deny**. `ai_permission_resolve` records the choice in Rust; a pending request can only be resolved by the session that created it. Allow once creates a single-use grant; Always Allow persists a rule scoped to the exact workspace, tool and normalized operation key (never outside that scope, never overriding deny); Deny records a refusal.
- Native agent commands (`ai_read_file`, `ai_read_dir`, `ai_write_file`, `ai_create_file`, `ai_create_dir`, `ai_shell_session_run`, `ai_shell_bg_spawn`) re-evaluate the request and require either an auto-allow result or a matching unconsumed grant. A missing, forged, expired or cross-session approval id is refused.
- Shell analysis (`ai_permission/shell.rs`) splits compound commands (`&&`, `||`, `;`, newlines, pipes), evaluates every part recursively for nested shells (`sh -c`, `bash -c`, `pwsh -Command`, `Invoke-Expression`), resolves paths against cwd and environment, follows symlinks, and treats PowerShell and POSIX syntax. Malformed, unterminated or dynamic syntax cannot auto-execute.
- Rules persist in `tarex-ai-permissions.json` in the app data directory, which is write-protected in `fs::protect`.

Limitations:

- This is a permission and analysis boundary, not an OS sandbox. A user-approved command still runs with the user's normal privileges; an obfuscated command that the analyzer cannot parse is sent to the user for approval instead of being auto-run.
- The approval card is rendered by the webview. Native authorization is still enforced on the Rust side, so a compromised renderer cannot execute a gated operation without a matching grant, but a compromised renderer could mislead the user about the prompt text. Hardening the dialog into a native Rust window is a follow-up.

Auto-send after approval uses `lastAssistantMessageIsCompleteWithApprovalResponses`.

## SSRF and DNS rebinding defense

`src-tauri/src/modules/net.rs` proxies AI provider requests and local-model pings. Before connecting:

1. Resolve the hostname once (`resolve_and_classify`).
2. Classify every resolved IP as public, private, loopback, or blocked metadata.
3. Block cloud metadata endpoints (`169.254.169.254`, `metadata.google.internal`, AWS IPv6 metadata, etc.).
4. Pin reqwest to the resolved IPs so a second DNS lookup cannot return a different address (DNS rebinding).

Local LLM endpoints are reachable only when the caller passes
`allow_private_network` (`ai_http_request` / `ai_http_stream`, defaulted to
`false`), which the frontend sets for the agent's local proxy
(`src/modules/ai/lib/agent.ts:31`). That flag is not enough on its own: when
a request resolves to a loopback or private address, Rust asks the user in a
native confirmation dialog the first time that host is used and remembers the
answer in a Rust-owned `private-network-hosts.json` allowlist (write-protected
in `fs::protect`). `lm_ping` goes through the same confirmation gate; it does
not hardcode the opt-in. A denied answer is recorded in the audit log as
`net-private-host`. Cloud metadata hosts and link-local addresses stay blocked
regardless of that flag, and every redirect hop is re-validated against the
same scheme, userinfo and metadata rules as the original URL.

## Secret storage

API keys are stored via `secrets_*` commands (`src-tauri/src/modules/secrets.rs`):

- macOS: Keychain via `keyring`
- Windows: Credential Manager via `keyring`
- Linux: a JSON file in the app's local data dir with mode `0600` (atomic write to `.tmp` then rename)

Service constant: `tarex-ai`. Keys never touch disk outside the keychain/Linux secrets file, never go in `localStorage`, and never appear in logs.

## OSC trust gating

The terminal parses OSC sequences from the PTY byte stream:

- **OSC 7** updates the tab cwd.
- **OSC 133 A/B/C/D** marks prompt/command boundaries.
- **OSC 777** is used by the agent detector to signal coding-agent state transitions.

The agent detector (`src-tauri/src/modules/pty/agent_detect.rs`) is armed by `OSC 133;C;<cmd>` or by a self-armed marker and emits `tarex:agent-signal` events. It is driven **only by OSC sequences**, never by raw output, so a repainting TUI never flaps.

## Security audit trail

`src-tauri/src/modules/audit.rs` appends JSONL to `audit.log` in the app data
directory and rotates it to `audit.1.log` at 4 MB. It records:

- `tool-approval` allowed/denied, written by the chat approval card through
  `audit_record`, naming the tool and approval id but never its arguments.
- `agent-gate` denials: an inactive agent session token, or a mutation blocked
  by native plan mode.
- `agent-permission` checks, approvals, denials and refusals (workspace-scoped,
  no raw arguments or file contents).
- `process-control` allowed/denied for end task, force kill, suspend and resume,
  including the protection reason for a refusal.
- `dev-workspace` prepare, build, launch and reset.

Every detail passes `redact` first: values behind `api_key`, `token`, `secret`,
`password`, `authorization`, `cookie` and `private_key` keys, `Bearer` schemes,
provider key prefixes (`sk-`, `ghp_`, `xoxb-`, `AKIA`, ...), and long opaque
tokens are replaced with `[redacted]`, then the line is truncated. File contents
are never recorded. `audit_tail` reads at most 200 entries and skips malformed
lines; it never writes. A missing data directory disables recording instead of
failing the user action.

## Development instance isolation

`src-tauri/src/modules/dev_workspace.rs` builds and launches a separate Tarex
instance, and `dev_codespace.rs` spawns the Developer window as a separate
process with the same environment overrides. Isolation is structural, not a UI
toggle:

- The dev build config (`development/tauri.dev.conf.json`) sets identifier
  `io.github.kishir298.tarex-ui.dev`, product name `Tarex UI Development`, no
  updater artifacts and an empty updater endpoint list, so a development build
  can neither receive nor publish the stable update channel.
- `CARGO_TARGET_DIR` points at `development/target`, so the stable build output
  is never overwritten.
- The launcher sets `TAREX_DATA_DIR=development/data`,
  `TAREX_CONFIG_DIR=development/config`, `TAREX_DEV_ROOT=development` and
  `TAREX_SECRET_SERVICE=tarex-ai-dev`. `secrets.rs` maps the renderer's
  `tarex-ai` service to `tarex-ai-dev` only when that environment variable is
  set, so development credentials never read or overwrite stable entries.
  `TAREX_DEV_ROOT` keeps the Developer process pointed at the same codespace
  root even though its data directory is different.
- `dev_workspace_reset` refuses any path that is not the `development`
  directory directly under the app data root.
- There is no publish command: committing, tagging and releasing remain manual,
  authorized actions outside this module.

## Invariants

- The deny-list in `security.ts` applies on both read and write. Never bypass it.
- Every path that arrives from the renderer must pass `ensure_authorized_path`
  (reads) or `ensure_writable_path` (writes) in Rust before it is used.
- New file-system-touching commands must respect the workspace authorization registry.
- New network-facing commands must go through the `net.rs` proxy or reimplement the same classification and DNS pinning.
- New plugin APIs must be added to `src-tauri/capabilities/default.json`.
- Never re-add `opener:allow-open-path`, a `**` asset scope, or a `https:`
  entry in `connect-src`.
- Keys, tokens, and credentials stay in the keychain / Linux secrets file.
- Anything that spawns a process from a renderer-supplied value goes through
  an allowlist or a native confirmation, not a frontend check alone.

## See also

- [`TAREX.md`](../../TAREX.md) - the architecture source of truth
- [`docs/README.md`](../README.md) - index of contributor guides
- [Two-process model](two-process-model.md) - IPC boundary and command catalog
- [AI subsystem](ai-subsystem.md) - tools, approval flow, and provider handling
