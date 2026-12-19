<div align="center">
  <img src="public/tarex-mark.svg" width="144" height="144" alt="Tarex UI" />
  <h1>Tarex UI</h1>
  <p><strong>A native AI terminal and system console.</strong></p>
  <p>
    <a href="https://github.com/Kishir298/tarex-ui/releases/latest">Downloads</a>
    · <a href="https://github.com/Kishir298/tarex-ui/issues">Issues</a>
    · <a href="https://github.com/Kishir298/tarex-ui/actions/workflows/release.yml">Release builds</a>
  </p>
  <p>
    <img src="https://github.com/Kishir298/tarex-ui/actions/workflows/release.yml/badge.svg?branch=main" alt="Release builds" />
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-9856df" alt="Supported platforms" />
    <img src="https://img.shields.io/github/license/Kishir298/tarex-ui" alt="License" />
  </p>
</div>

Tarex UI combines a native Tauri/Rust backend with an eDEX-style desktop layout:
live system monitoring, a three-column file browser, terminal tabs,
a project files/changes rail, and an on-demand Activity panel. The default palette is
deep charcoal, signal teal, and warm amber; the dashboard and terminal follow the selected theme together.

## Download

Installers are published to [Releases](https://github.com/Kishir298/tarex-ui/releases)
by a manually dispatched release workflow (see [Releases](#releases)).

**Current release: [`build-12-1`](https://github.com/Kishir298/tarex-ui/releases/tag/build-12-1)**
— Tarex UI **0.1.12**, published 2026-12-07, built from commit
[`60f0a53`](https://github.com/Kishir298/tarex-ui/commit/60f0a5377c6c6d71d4b90fb2e6eb8feb00369b93)
on `main`. The same version is served to the in-app updater at
`releases/latest/download/latest.json`.

| Platform | Downloads from `build-12-1` |
| --- | --- |
| macOS Apple Silicon | [DMG](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-aarch64-apple-darwin.dmg) · [`.app.tar.gz`](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-aarch64-apple-darwin.app.tar.gz) |
| macOS Intel | [DMG](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-apple-darwin.dmg) · [`.app.tar.gz`](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-apple-darwin.app.tar.gz) |
| Linux x64 | [AppImage](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-unknown-linux-gnu.AppImage) · [DEB](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-unknown-linux-gnu.deb) · [RPM](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-unknown-linux-gnu.rpm) |
| Windows x64 | [EXE](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-pc-windows-msvc.exe) · [MSI](https://github.com/Kishir298/tarex-ui/releases/download/build-12-1/Tarex-UI-x86_64-pc-windows-msvc.msi) |

Each release includes `SHA256SUMS` and signed updater metadata. macOS app bundles
use ad-hoc signing and are not notarized. Windows installers are Authenticode-signed
by the [SignPath Foundation](https://signpath.org/) when the SignPath repository
variables and `SIGNPATH_API_TOKEN` secret are configured; until then they ship
unsigned. As shipped, **`build-12-1` has unsigned Windows installers and an
ad-hoc-signed, non-notarized macOS build**; on first launch macOS reports an
unidentified developer, and Windows SmartScreen may warn. The packaged desktop
app does not require Node.js or pnpm to run.

Verify a download against the published checksums:

```sh
# macOS/Linux, with SHA256SUMS from the release page in the same directory
shasum -a 256 -c SHA256SUMS

# Windows PowerShell
Get-FileHash .\Tarex-UI-x86_64-pc-windows-msvc.msi -Algorithm SHA256
```

The updater archives (`.app.tar.gz`, `.AppImage`, Windows `.exe`/`.msi`) also
carry `.sig` files, and their Ed25519 signatures are bound to the release
version. The DEB and RPM packages are plain downloads with no updater path.

### Automatic Updates

macOS, Windows, and Linux AppImage builds check the stable release channel
automatically while the window is visible, at most every 30 minutes. When a
newer stable release exists, a popup shows the new version and its release
notes. Choose **Update now**, **Remind me later**, or **Skip this version**.
Closing the popup postpones it for 24 hours, and a skipped version is never
offered again. Downloading starts only after **Update now**, and the package
signature and signed version are verified before installation is offered.
Installation waits until edited files are saved and running terminal commands
and drafts are finished. Development instances and pre-release versions are
never offered a stable update. **CONFIG → About → Check for updates** opens the
same updater manually.

DEB/RPM installations use their package manager instead. Existing Terex builds
need one manual installation of Tarex UI 0.1.0 or later.

## Workspace

- **FILES:** native three-column browsing. Single click selects; double click or
  Enter opens a folder, editor, or preview from any column. File controls live
  here, with no duplicate bottom-left explorer. Folder navigation updates an
  idle terminal's directory; terminal `cd` changes update Files. Pending input or
  running commands are preserved; **Sync terminal** retries once the prompt is ready.
- **WORKSPACE:** GPU-rendered Ghostty terminals, persistent tabs, split panes,
  code editing, source control, and web previews.
- **AI:** chat, project context, attachments, voice, and approval-gated
  tools. The panel opens even without a configured provider key; chat and
  autocomplete pickers show built-in models alongside configured
  custom-endpoint models.
- **Files context menu:** opens a terminal in the chosen directory, creates or
  deletes entries, copies paths, and attaches files to the agent.
- **TASKS:** the Task Manager, with a view per subsystem: OVERVIEW, CPU, GPU,
  MEMORY, STORAGE, NETWORK, SENSORS, and PROCESSES. Each view has live numbers,
  60-sample graphs, and per-component detail (per-thread usage, per-adapter GPU
  usage and memory, per-device disk throughput, per-interface network rates, and
  every thermal sensor the OS labels). The process table shows CPU, memory, and
  GPU usage where the OS exposes it. Right-click a process to end it, force kill
  it, or switch on efficiency mode (lowest priority); **+ NEW TASK** starts
  a program with arguments and an optional working directory, without a shell.
  Anything the OS does not report shows Unavailable with the reason. GPU and
  process handles are created when the panel opens and released when it closes.
  It sits beside the workspace on wide windows and takes over on smaller ones.
- **CONFIG:** endpoint settings, themes, editor preferences, shortcuts, and agents.
- **PROJECT:** the active folder's files stay available beside the workspace. Click a file to open it, or switch to Changes to review the current Git branch and file diffs. The file list also works outside Git repositories.
- **ACTIVITY:** live terminal/agent sessions and app-managed background jobs. Sessions needing attention appear first; selecting a row focuses that terminal. Jobs expose bounded output and a Stop action. Git changes, Web preview, and AI agent buttons open their existing workspace views.

Git support is optional. Turn on **Git integration** in CONFIG → General to get the Changes panel, file tints, diffs, staging and commits; it is off on a fresh install. Remote actions (fetch, pull, push) ask for confirmation every time, and background fetching stays off until you enable it. Approvals and refusals are recorded in the local audit log.

Shells and filesystem operations run through Rust. CPU, memory, process, and disk
counters come from native system APIs. Project files use native directory listings
and filesystem notifications. Git changes refresh while that view is visible.

### Background Work

Dashboard samples run every five seconds while visible, with process/disk scans
cached for fifteen seconds. Task Manager sampling runs every two seconds (five
in Efficiency Mode) only while its panel is visible; closing it releases the GPU
and process handles. Dashboard timers and the clock stop when the window is
hidden or occluded. Files and Project listings/watchers pause when their views
are hidden. Terminal input and output retain their independent responsive path.
Right-click opens app actions, while editable fields keep their standard editing
menus. The interface still uses Tauri's system WebView.

Optional **Efficiency Mode** (CONFIG → General) lowers Tarex's own process
priority and slows Tarex's own sampling while it is on. It affects Tarex only —
other apps and the system are never throttled, and normal priority returns on
the next Tarex start when the OS blocks raising it again.

VPN functionality is deferred. Tarex UI provides no VPN controls and reports
no VPN status.

Type shell commands directly in the terminal. The separate composer is for the AI
agent and opens when requested. While a terminal is focused, plain Ctrl+C copies
the selected text and interrupts when nothing is selected; plain Ctrl+V pastes
and Ctrl+X cuts the selection. Ctrl+Shift+C/V keep working, and other plain
readline keys such as Ctrl+R still pass through to the shell. App shortcuts keep
Ctrl+Shift/Cmd; macOS keeps Cmd+C/V/X. Terminal completion displays one ghost
suggestion
at the shell cursor. Right Arrow accepts it, Escape dismisses it, and Tab keeps
the shell's own completion. The editor retains its own multiline AI completion
and Emmet HTML/CSS expansion.

**Terminal** keeps continuous shell output. **Blocks** groups each completed
command and output with a numbered header, exit status, Copy output, and Run again
controls. Blocks tabs have a visible badge. Both use direct terminal input and
the same single ghost suggestion; enabling autocomplete does not change the mode.
Full-screen terminal apps such as OpenCode use the same display in both modes;
the grouping applies to shell commands and their output.

Configure CLI start commands under **CONFIG → Agents → Terminal agents**. Your
default agent and pane count are saved and shared with the launch menu. Editing
a command there updates its saved launcher configuration. AI personas and snippets
remain in the same Agents settings tab.

**Activity** starts closed, leaving the terminal its full height. Open it from the
title bar, the command palette, or Cmd/Ctrl+Shift+J. It sits beside the workspace
on wide windows and uses the workspace area on smaller windows. Closing it
restores the same sessions. Background-job refreshes stop when its view closes
or the window is hidden. Command history remains available through the shell's
Ctrl+R and **COMMANDS → Search command history**.

Clipboard images are written to private temporary PNG files and pasted as paths,
which image-aware TUIs such as OpenCode recognize as attachments.

## AI Setup And Existing Data

Open **CONFIG → Models**, add an **OpenAI Compatible** custom endpoint, and enter
its base URL, model ID, and API key if needed. Local endpoints can be keyless.
Ollama is detected automatically at its local server address; Tarex lists all
downloaded models in CONFIG and the AI model picker, with a refresh control in
CONFIG. Existing provider keys remain available for compatible features such
as voice.

When an existing Tarex profile is found, Tarex UI uses its settings, custom
endpoints, chats, agents, snippets, todos, custom themes, and spaces directly.
The existing keychain entries are reused; credentials are not copied into the
repository. The native app identifier is `io.github.kishir298.tarex-ui`.

Compatibility identifiers, including the `TAREX.md` project-memory filename,
remain supported so existing profiles and integrations continue to work.

## Developer environment and GitHub

The **Developer** button in the top bar copies the Tarex source tree into a
codespace folder and starts the Tarex UI executable as a separate Developer
process with a window titled `Tarex-UI (Developer)`. That process uses its own
data folder, configuration folder and keychain service, and has no updater
channel or control server. The window contains a drag-and-drop graphical editor
with undo/redo, a live preview with undo/redo, a codespace file tree, and a
code editor with undo/redo. The graphical editor edits position, size, label,
background, colour, font size, padding and alignment, and generates a React
component in `design.generated.tsx`. Editing that file updates the graphical
editor and preview immediately, and code edits save automatically. Graphical
edits update the code editor and preview right away. Closing the window keeps
the environment. The next app start warns about undeployed changes and offers
Restore or Discard. The environment can also be preserved as a separate local
copy or deleted explicitly.

**Deploy to app** copies the codespace changes back onto the source checkout
after a native confirmation and deletes the active codespace after a
successful deploy. **Submit pull request** is a separate action: it asks for a
title and description and opens a pull request against `Kishir298/Tarex-Ui`
after its own native confirmation. Saving files never commits or opens a pull
request.

**Settings > GitHub** connects one or more GitHub accounts. Each account gets
its own folder at `Documents/GitHub/<username>` and all of its repositories are
cloned there. Tarex tracks repositories by GitHub identity rather than
filesystem path, pulls tracked copies when the app opens, and pulls a
repository when its folder opens. Pulls only fast-forward and never overwrite
local changes; conflicting copies show a decision instead. Duplicating a
repository copies it to a new folder and keeps the original in place. Account
tokens are stored in the OS keychain and never in settings files. Device
sign-in with GitHub is available when an OAuth App client ID is entered; the
client ID is not a secret. The same section stores the pull request token and
lists recent releases.

Development builds and development releases remain separate from stable
Tarex. `pnpm release:dev` still publishes a `dev-*` prerelease from the
command line.

## Development

Install Node.js 24+, pnpm, stable Rust, and the
[Tauri platform prerequisites](https://tauri.app/start/prerequisites/).

```sh
pnpm install --frozen-lockfile
pnpm tauri dev
```

`pnpm dev` alone serves the frontend at `http://127.0.0.1:1420/`. Native terminal,
filesystem, and keychain access require the Tauri desktop host.

```sh
# Production installers for the current operating system
pnpm tauri build

# macOS debug app bundle
pnpm tauri build --debug --bundles app
```

The macOS debug bundle is `src-tauri/target/debug/bundle/macos/Tarex UI.app`.

### Checks

```sh
pnpm check-types
pnpm lint
pnpm exec vitest run --maxWorkers=4
node --test scripts/release.check.mjs
cargo test --manifest-path src-tauri/Cargo.toml --locked
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --locked -- -D warnings
```

## Releases

`.github/workflows/release.yml` runs only when dispatched manually
(**Actions → Release Tarex UI → Run workflow**); it does not start on a push.
It checks the frontend, builds all four platform targets in parallel,
and publishes one release only after every build succeeds.

No manual tag push is needed. The publishing job creates its own
`build-<run-number>-<attempt>` release tag pointing to the commit the
workflow was run against. It uses GitHub's automatic `GITHUB_TOKEN` and a dedicated `TAURI_SIGNING_PRIVATE_KEY`
repository secret matching the public key in `src-tauri/tauri.conf.json`. Private
signing keys stay outside the repository. CI stamps a newer patch version for each
run, signs the final packages (after AppImage fixes), and validates all target
entries before publishing `latest.json`. macOS and Windows OS-signing identities
are not required for these updater signatures.

Windows installers can additionally be Authenticode-signed through the SignPath
Foundation open-source program. Set the `SIGNPATH_API_TOKEN` secret plus the
`SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`,
and `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG` repository variables to enable it; the
workflow signs the built EXE and MSI before computing updater signatures and
fails if either file does not verify. See
[docs/architecture/windows-code-signing.md](docs/architecture/windows-code-signing.md).

The full signing and release-run process, including the `dry_run` input and
the checks that gate publishing, is documented in
[docs/contributing/release-signing.md](docs/contributing/release-signing.md).

## Credits And License

Tarex UI is derived from [Terex UI](https://github.com/3xecutablefile/terex-ui),
which is itself derived from [Terax](https://github.com/crynta/terax-ai) by
Crynta, and retains its native terminal, editor, and AI foundations. Original
copyright and third-party license notices are preserved. Licensed under
[Apache-2.0](LICENSE).

[Architecture documentation](docs/README.md) describes the inherited subsystems.
