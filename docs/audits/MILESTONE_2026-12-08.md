# Milestone audit — 2026-12-08

Scope: editor syntax highlighting, Task Manager classification/grouping and
resource use, security remediation follow-up, and the Tarex development
workspace. This audit was performed on `main` at `dfa80bd` before any code
change, on macOS (darwin) with Node 22 and the local Rust toolchain.

## Method

1. Read `AGENTS.md`, `README.md`, `TAREX.md`, `TAREX_PROGRESS.md`,
   `TAREX_AUDIT.md`, `TAREX_SECURITY_AUDIT.md`, `audit-results/*`.
2. Inspected the editor, Task Manager, process-control, workspace, secret and
   agent-session code paths named in the milestone.
3. Ran the documented baseline commands and recorded their real output.
4. Checked each milestone claim against the code before planning work, so
   nothing already implemented is rebuilt.

## Baseline evidence

| Command | Result |
| --- | --- |
| `pnpm check-types` | pass (no output) |
| `pnpm lint` | exit 0, 629 files checked, 88 warnings + 1 info (pre-existing) |
| `pnpm test` | 196 files, 1415 tests passed, 0 failed, 42.99 s |
| `cargo check --locked` | pass, 21.44 s |
| `cargo test --locked` | 479 passed, 0 failed, 1 ignored |
| `git status` | clean, `main` at `dfa80bd` |

`cargo fmt --all --check` was not re-run for this audit. CI enforces it, and
the last green run recorded in `TAREX_PROGRESS.md` passed.

## Implementation status by milestone phase

### Phase 2 — editor syntax highlighting

Status: implemented, with two real weaknesses.

- `src/modules/editor/lib/languageDefinitions.ts` registers 45 language
  definitions, including every language the milestone requires: TypeScript,
  JavaScript, Python, Rust, C, C++, HTML, CSS, JSON, Markdown, YAML (plus
  React/TSX, Svelte, Vue, SQL dialects, Shell, TOML, XML and others).
- `languageResolver.ts` resolves by exact filename, extension and
  name-prefix, negative-caches misses, and preloads chunks.
- `EditorPane.tsx` reconfigures `languageCompartment` when the file, the
  manual language override, or the large-file `syntaxEnabled` gate changes.
- Themes (`cmThemes.ts`, `themes.ts`) are `createTheme` extensions, which
  embed `syntaxHighlighting(...)`. That is what paints tokens.
- LSP semantic tokens are opt-in through `lspCompartment` and are a separate
  extension, so a missing server cannot disable the grammar.
- Files above 4 MB drop syntax highlighting, above 10 MB the editor offers
  "Open anyway", and the hard cap is 50 MB, which bounds CPU cost.

Weaknesses confirmed by inspection:

1. No `defaultHighlightStyle` fallback is installed. Every token colour comes
   from the active theme's `HighlightStyle`. A tag a theme does not map (or a
   custom user theme that omits it) renders in the plain foreground colour.
2. No test asserts that the required language set actually produces token
   classes. The only syntax assertions cover Svelte and Dotenv, so a future
   regression in a required language would pass CI.

### Phase 3 — Task Manager process classification and grouping

Status: not implemented.

- `src-tauri/src/modules/system_monitor.rs` already reports `parent`, `exe`,
  `name`, `cpu`, `memory`, `gpu`, `status`, `started` and `run_time` per
  process. No new native metadata is required for classification or grouping.
- `SystemMonitor.tsx` renders a flat, sortable table with a text filter. There
  is no All/Active/Background classification, no expandable groups, no
  aggregate row, and no group termination.
- `model.ts` exposes only `processMatches` and `sortProcesses`.

### Phase 4 — Task Manager CPU and memory use

Status: partially implemented, targets not met.

- `useSystemMonitor` stops sampling while the window is hidden and calls
  `system_monitor_close` on unmount, so a closed panel already costs nothing.
- Measured defect: the process list polls every 2500 ms regardless of which
  Task Manager view is visible, including overview/cpu/memory, where the
  process table is not on screen. The milestone target is 1 s while the
  process view is active, 3 s while it is not, and no polling when closed.
- Measured defect: `ProcessRow` is not memoized and `visible.map` allocates a
  fresh closure per row per sample, so every sample re-renders every row.
- The native snapshot is interval-cached (`PROCESS_INTERVAL = 1 s`), so
  duplicate enumeration is already avoided.

### Phase 1 — security

Status: the 14 findings in `TAREX_SECURITY_AUDIT.md` are recorded as fixed,
with regression tests, and `src/lib/tauriSecurityConfig.test.ts` pins the CSP
and capability files. Re-read of the fixes found no reopened boundary.

Confirmed gap against this milestone's requirements:

- **No audit log exists.** `grep -ril audit src-tauri/src` matches nothing, and
  there is no record of approved or denied privileged actions. The milestone
  requires sensitive operations, approvals and denials to be recorded without
  logging secrets.

Residual risks carried forward from the previous audit (unchanged, documented
in `TAREX_SECURITY_AUDIT.md`): session-additive directory grants with no
revoke command, a point-in-time workspace check with a residual TOCTOU window,
`frame-src` still allowing remote preview origins, and no end-to-end
webview-to-native IPC test.

### Phase 5 — development workspace

Status: not implemented.

- `grep -rn "TAREX_DATA_DIR|dev_instance|TAREX_DEV"` matches nothing.
- App data comes from Tauri's `io.github.kishir298.tarex-ui` identifier, the
  keychain service is the constant `tarex-ai` in `secrets.rs`, and builds use
  the repository's single `src-tauri/target`. A development build would
  therefore share settings, sessions, credentials and build output with the
  installed stable app.

### Phase 6 — regression and release

Status: baseline is green; release assets and CI are unchanged by this
milestone. Windows and Linux behaviour cannot be executed on this machine and
will be reported as unverified, not as passing.

## Post-implementation results

### Root cause found for the lost syntax highlighting

The editor was not missing a language mode. Two copies of `@lezer/highlight`
were installed: `@lezer/javascript@1.5.4` resolved `1.2.5`, while
`@codemirror/language`, the root import used by `cmThemes.ts`, and the
`@uiw` theme packages used `1.2.3`. Tag matching in `@lezer/highlight` is by
object identity, so every JavaScript and TypeScript grammar tag was invisible to
the active theme and those files rendered uncoloured. Parsing a TypeScript
sample with `classHighlighter` returned zero token classes before the fix and
the full token set after it. `pnpm-workspace.yaml` now pins one instance and the
regression test covers all required languages.

### Fixes

| # | Fix |
| --- | --- |
| 1 | Process polling is split from the summary timer and follows the visible view (1 s / 3 s / 6 s efficiency / stopped when closed). |
| 2 | Process rows are memoized by value and handlers are hoisted. |
| 3 | All/Active/Background classification, grouped rows, aggregate usage, expandable members, protected counts, group end task. |
| 4 | Redacted JSONL audit trail for tool approvals, agent gate denials, process control and development workspace actions. |
| 5 | Isolated development instance with its own identifier, data root, keychain service and build target, driven from Settings. |
| 6 | `defaultHighlightStyle` fallback installed. |
| 7 | Highlighting regression test for 11 languages. |

### Verification (2026-12-08, macOS)

| Command | Result |
| --- | --- |
| `pnpm check-types` | pass |
| `pnpm lint` | exit 0, 88 warnings + 1 info (unchanged from baseline) |
| `pnpm test` | 197 files, 1441 passed, 0 failed |
| `cargo check --locked` | pass |
| `cargo test --locked` | 491 passed, 0 failed, 1 ignored (baseline 479) |
| `cargo clippy --all-targets --locked -- -D warnings` | pass |
| `cargo fmt --check` | pass |
| `pnpm build` | pass |
| `pnpm size` | pass |
| `node --test scripts/release.check.mjs` | 3/3 |

### Performance evidence

`src/modules/system/model.bench.ts`, 600 processes, mean per sample:
flat sort 0.0999 ms, filter + group + sort 0.6392 ms. At the 1 s target the
grouped table spends about 0.6 ms per second on grouping, under 0.1% of one
core. Application CPU and RSS were not measured: that requires the GUI build
running under a sampling tool, which this session did not do. No app-level
speedup is claimed.

### Limitations carried forward

- The development workspace build path was exercised for real: the dev config
  was merged by `tauri build --config`, compiled into a separate target
  directory, and the resulting binary was launched with `TAREX_DATA_DIR` and
  `TAREX_SECRET_SERVICE`, creating its own data root while stable stayed
  untouched. The Settings buttons themselves were not clicked through in the
  GUI, so the UI wiring is type-checked but not visually verified.
- Windows and Linux classification, grouping, keychain split and launch paths
  compile in CI only; they were not executed here.
- Grouping is heuristic: bundle or executable identity plus measured CPU. It is
  deterministic and unit-tested, but it cannot see window ownership, so "active"
  means measured work, not "the window you are looking at".
- The audit log has no viewer UI; `audit_tail` is the read path.

## Follow-up audit list (next session)

1. Measure Task Manager application CPU and RSS before/after with the GUI build
   under `ps`/Activity Monitor, including a 30 minute run with 500+ processes,
   and record the numbers here instead of only the pure-function benchmark.
2. Click through Settings > Development in the running app: prepare a source,
   build, launch, confirm the dev window uses its own data root and keychain
   service, then reset and confirm stable is untouched.
3. Run the Windows and Linux jobs (classification, grouping, keychain split,
   launch path) and record real results rather than CI compilation only.
4. Decide whether the audit log needs a viewer and a retention policy; wire
   signal failures after a successful protection check if the trail must cover
   every failed attempt.
5. Re-check group identity against a real Windows and Linux machine: Electron
   helpers, sandboxed apps and snap/flatpak paths, where the executable path may
   differ per helper.
6. Confirm the dev instance's first-launch legacy importer is the desired
   behaviour, or skip it for `TAREX_DEV_INSTANCE=1`.

## Confirmed defects to fix

| # | Severity | Defect |
| --- | --- | --- |
| 1 | Medium | Task Manager process polling ignores the active view (2500 ms everywhere) |
| 2 | Medium | Process rows re-render and reallocate handlers on every sample |
| 3 | Medium | No All/Active/Background classification, grouping, aggregate usage or group termination |
| 4 | Medium | No audit trail for approvals, denials and process actions |
| 5 | High (feature) | No isolated development instance: separate identity, data, keychain, build output |
| 6 | Low | No fallback highlight style, so tokens a theme omits lose colour |
| 7 | Low | No regression test for highlighting across the required language set |

## Recommended approach

- Keep the functional core pure and testable: classification, grouping and
  interval selection belong in `src/modules/system/model.ts` with tests, and
  the React component stays thin.
- Reuse the existing `parent`/`exe`/`status` metadata. Never group by display
  name alone: group identity is the canonical executable path, with the
  enclosing application bundle on macOS.
- Enforce every privileged action natively. Group termination reuses
  `control_process` per PID, so the existing protection policy (self,
  ancestors, PID 1, critical system processes, PID-reuse mismatch) still
  applies to each member.
- For the development workspace, keep stable untouched: a separate bundle
  identifier, a separate data directory selected by `TAREX_DATA_DIR`, a
  separate keychain service in development mode, and a build target directory
  under the development root.

## Files expected to change

- `src/modules/system/model.ts`, `model.test.ts`, `useSystemMonitor.ts`,
  `SystemMonitor.tsx`, `src/styles/system-monitor.css`
- `src/modules/editor/lib/extensions.ts`, plus a highlighting regression test
- `src-tauri/src/modules/audit.rs` (new), `mod.rs`, `lib.rs`,
  `process_control.rs`, `ai_session.rs`, `secrets.rs`, `shared_storage.rs`
- `src-tauri/src/modules/dev_workspace.rs` (new)
- `src/settings/sections/DevelopmentSection.tsx` (new),
  `src/settings/SettingsApp.tsx`
- `TAREX.md`, `TAREX_PROGRESS.md`, `docs/architecture/system-task-manager.md`,
  `docs/architecture/security-model.md`, `docs/audits/UPSTREAM_SYNC_AUDIT.md`

## Testing requirements

- Pure-function tests for classification, grouping, aggregation, interval
  selection and the protected-process filter.
- A highlighting test that asserts token classes for every required language.
- Rust tests for audit redaction and bounded reads, and for development
  workspace path isolation.
- Full frontend and Rust suites, typecheck, lint, production build, and the
  release check script before the milestone is called complete.
- App-level CPU and memory before/after cannot be measured without running the
  GUI build; the milestone will report what was measured (pure-function cost
  and IPC sample counts) and label app-level figures as unmeasured.
