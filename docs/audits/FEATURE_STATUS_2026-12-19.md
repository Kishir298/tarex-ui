# Tarex Feature Status Report

Date: 2026-12-19
Repository: `Kishir298/tarex-ui` (branch `main`)

Status labels:

- **Done** — implemented and covered by tests or pure helpers.
- **In progress** — partly implemented, or implemented with a known limit.
- **Not started** — no implementation yet.

The GUI was not viewed in this session. The local Windows build is blocked by
Smart App Control (`os error 4551`), so every "Done" item below is verified by
type checks, lint, unit tests, and (for Rust) WSL tests, not by clicking the
running app.

## 1. Tarex GitHub Manager

| Feature | Status | Notes |
| --- | --- | --- |
| Connect a GitHub account | Done | Token connect validates `/user` and stores the token in the OS keychain as `github-token:<login>`. OAuth device-flow sign-in is now available for a GitHub OAuth App client ID. The client ID is kept in local storage; it is not a secret. |
| List all user repositories | Done | Paginated `/user/repos` with owner, collaborator, and organization-member affiliations. |
| Create `Documents/GitHub` | Done | Created when an account connects; falls back to `home/Documents` if the OS returns no Documents folder. |
| Create `Documents/GitHub/<username>` per account | Done | One folder per connected account; multiple accounts each get their own folder. |
| Clone all repositories into the account folder | Done | Connecting an account now triggers a sync that clones every repository. "Clone / pull all" repeats it. Existing non-Git folders are reported as errors, not overwritten. |
| Auto-pull when Tarex UI opens | Done | `autoSyncOnOpen` pulls all tracked copies once after launch and shows success or conflict toasts. |
| Auto-pull when a repository folder opens | Done | `autoPullFolder` runs when the workspace folder changes, throttled to one pull per minute per repository folder. |
| Repository identity tracking (`<login>/<name>`) | Done | Registry in app data `github/repos.json` maps each identity to every known path. |
| Duplicate instead of move | Done | `github_manager_duplicate_repo` copies the folder and registers the new path; the original stays in place. |
| GitHub is the source of truth; no local pushes | Done | Manager only fetches and fast-forward pulls. Duplicated copies are independent working copies; nothing is pushed back by the manager. The separate pull-request action is explicit and confirmed. |
| Conflict detection | Done | Local changes, diverged history, detached HEAD, and failed fast-forward are reported as conflicts, never silently overwritten. |
| Conflict resolution tools | Done | Keep local (no change) or Take GitHub version (native confirmation, then fetch + reset + clean only that copy). |
| Settings UI for accounts, repositories, copies, conflicts | Done | Settings > GitHub shows accounts, per-account repository list, tracked copies, conflict buttons, duplication input, PR token, and releases. |

Remaining limits for this system:

- Device sign-in needs a registered GitHub OAuth App client ID supplied by the
  user.
- Repository sync runs in the Settings window or at app start; an account
  connected outside the Settings UI is not synced until the next app start.
- GUI verification of connect, clone, pull, and conflict dialogs was not
  performed.

## 2. Tarex Developer

| Feature | Status | Notes |
| --- | --- | --- |
| Developer button in the top menu | Done | Runs the codespace start and opens the Developer window. |
| Duplicate the Tarex source tree into a codespace | Done | Copies regular files only; skips `.git`, `node_modules`, build output, `.secrets`, generated release folders, and symlinks. |
| Codespace opens in a new window titled `Tarex-UI (Developer)` | Done | Separate Tauri window with label `dev-codespace` and its own narrow capability file. |
| Codespace files open beside the graphical editor | Done | Developer window shows the file tree, graphical editor, preview, code editor, and PR form together. |
| Live updates between codespace files and tools | Done | Code editor changes parse into the design on every keystroke and autosave within 20 ms. Graphical edits write the design and React code within 15 ms and update the preview immediately. A filesystem watcher refreshes files changed by other windows or tools. |
| Temporary environment that auto-deletes on close | In progress | The revised requirement replaced auto-delete with recovery. Closing now keeps the environment and prompts when changes are undeployed. Explicit delete, successful deploy, successful PR, or discard removes the active codespace. |
| Warning before closing with undeployed changes | Done | Close dialog and startup toast offer recovery actions. |
| Preserve development environment separately | Done | Copies the active codespace to `development/preserved/`; restore or delete from the Developer window. |
| Recovery after an unexpected crash | Done | The next app start checks for an existing codespace and shows a warning with Restore or Discard. The codespace is never deleted at startup. |
| Automatic cleanup after deploy, PR, or explicit discard | Done | Deploy, PR completion, and discard remove only the active codespace; preserved copies stay. |
| Deploy to the Tarex source checkout | Done | Native confirmation first; deploy conflicts require Keep source files or Take codespace files. The installed app is not modified until it is rebuilt. |
| Submit a pull request to `Kishir298/Tarex-Ui` | Done | Requires title and description, confirms in a native dialog, commits, pushes a `tarex-dev/...` branch, and opens the PR. A failed API call resumes the pushed branch. |
| Deployment and PR are separate permissions | Done | Separate commands and separate confirmations. |
| Saving locally does not commit or submit a PR | Done | File save is local only; no git command runs on save. |
| Undo/redo in graphical editor, code editor, and preview | Done | Graphical editor and preview use the design history. The code editor uses CodeMirror's own history, so undo in one does not undo actions in the other. |
| Stable application protection | Done | No development command writes the installed app; deploy writes only the configured source checkout after confirmation. |
| Developer application isolation | Done | The Developer window runs in its own process spawned from the Tarex UI executable with `TAREX_DEV_WINDOW=1`, its own data directory (`development/data`), config directory (`development/config`), keychain service (`tarex-ai-dev`), instance marker (no updater), no control server, no global keyboard hooks, window title `Tarex-UI (Developer)` and a PID file for open-state checks. The built dev instance in `dev_workspace.rs` also carries its own bundle identifier (`io.github.kishir298.tarex-ui.dev`), product name and build target. The spawned process still uses the installed executable's bundle identifier; the separate dev build provides a different one. |
| Graphical editor structure (palette, canvas, properties, code, preview) | Done | Palette: heading, text, button, input, image, container. Canvas supports drag from palette, drag to move, select, delete. Properties: label, X, Y, width, height, background, colour, font size. |
| Visual-code consistency (React and CSS) | Done | The graphical editor generates a React component with inline CSS in `design.generated.tsx`, and `codeToDesign` parses both that file and the preview HTML back into the design. Property coverage includes padding and alignment. Code-origin edits write only the design state, so non-visual code edits in `design.generated.tsx` survive. In-memory updates are immediate; disk writes settle within 15–20 ms. |

Remaining limits for this system:

- File writes are debounced 15–20 ms; in-memory canvas, code and preview
  updates are immediate.
- GUI verification of the Developer window, separate process, undo/redo, and
  preview was not performed.
- The spawned Developer process uses the installed executable's bundle
  identifier; only the separate dev build has its own identifier.

## 3. Visual editor properties and sync

| Requirement | Status | Notes |
| --- | --- | --- |
| Drag-and-drop components | Done | Palette buttons are draggable; canvas elements are draggable. |
| Properties panel (Width, Height, Colour, Padding, Alignment) | Done | Label, X, Y, width, height, background, colour, font size, padding and alignment (left/center/right) exist in the graphical editor, the HTML preview and the generated React component. |
| Shared underlying project state | Done | The design document is the single state for canvas, preview, and generated code. |
| Code editor edits update the graphical editor | Done | Every change to `design.generated.tsx` is parsed into the design immediately and autosaved within 20 ms, so the canvas and preview update without Ctrl+S. Other code files are not parsed into designs. |
| Graphical edits update code and preview in real time | Done | Preview updates immediately; the React component and design state are written within 15 ms and an open code editor is refreshed in the same update. |
| Independent undo/redo per editor | Done | CodeMirror history and design history are separate; clicking undo in the code editor does not undo graphical edits and vice versa. |
| Preview auto-updates | Done | Preview is rendered from the current design state and the current HTML file content. |

## 4. Remove indentation guide lines

| Requirement | Status | Notes |
| --- | --- | --- |
| Remove indentation guide rendering and helpers | Done | Guide plugin, helpers, CSS tokens, and guide tests were removed. |
| Keep syntax highlighting | Done | Highlighting tests cover 11 languages. |
| Keep bracket-pair colourisation | Done | Still in `visualDecorations`. |
| Keep matching bracket highlighting | Done | CodeMirror bracket matching remains enabled. |
| Keep current-line highlighting | Done | CodeMirror active-line highlighting remains enabled. |
| Keep CSS/HTML colour swatches | Done | Still in `visualDecorations`. |
| Keep LSP functionality | Done | LSP extensions remain attached. |
| No replacement background pattern or vertical lines | Done | No replacement rendering was added. |
| Light and dark theme check | In progress | Theme tokens were not changed and tests pass; the running app in light and dark themes was not viewed. |
| Frontend tests, typecheck, lint, build | Done | Recorded in the verification section. |

## 5. LSP maximisation (5 tiers)

### Tier 1 — Code intelligence

| Feature | Status | Notes |
| --- | --- | --- |
| Autocomplete | Done | Provided by the existing language-server library integration. |
| Signature Help | Done | `Ctrl+Alt+Space` shows the active signature and documentation. |
| Hover | Done | Existing hover tooltip with syntax-highlighted code blocks. |
| Go to Definition | Done | `F12` or Ctrl/Cmd-click. |
| Go to Declaration | Done | `Ctrl-F12`. |
| Go to Implementation | Done | `Ctrl-Shift-F12`. |
| Find References | Done | `Shift-F12`. |
| Call Hierarchy | Done | `Alt-F11` prepares the symbol and lists incoming and outgoing calls. |
| Type Hierarchy | Done | `Alt-F10` lists supertypes and subtypes. |
| Document Symbols | Done | `Mod-Shift-O`. |
| Workspace Symbols | Done | `Mod-Shift-T`; opens a panel with a text query box that re-queries `workspace/symbol` as you type and filters labels locally. |

### Tier 2 — Diagnostics and code quality

| Feature | Status | Notes |
| --- | --- | --- |
| Real-time diagnostics | Done | Existing publish-diagnostics pipeline with lint gutter and diagnostics counts. |
| Quick Fixes | Done | Code-action requests now include the diagnostics overlapping the selection, so server quick fixes appear. |
| Code Actions | Done | `Mod-.` opens a chooser; `Mod-Shift-.` extracts; `Shift-Alt-O` organizes imports. Edits to other workspace files are now applied through guarded file commands. |
| Code Lenses | Done | Server code lenses render as clickable actions above their target line and execute through `workspace/executeCommand` (or `codeLens/resolve`). |
| Semantic Tokens | Done | `textDocument/semanticTokens/full` tokens are decoded and styled with server legend classes. |

### Tier 3 — Editing and refactoring

| Feature | Status | Notes |
| --- | --- | --- |
| Rename Symbol | Done | `F2` prompt sends `textDocument/rename` and applies the workspace edit to the current file and other workspace files. |
| Extract Method | Done | Server code actions filtered to `refactor.extract` (`Mod-Shift-.`). |
| Extract Variable | Done | Same extract flow; depends on the server offering the action. |
| Organise Imports | Done | `Shift-Alt-O` requests `source.organizeImports`. |
| Formatting | Done | Existing save-format flow and `Shift-Alt-F`. |
| Folding Ranges | Done | Server `textDocument/foldingRange` ranges feed CodeMirror's fold service; native folding remains the fallback. |
| Selection Ranges | Done | `Shift-Alt-E` expands the selection to the next server-provided range. |

### Tier 4 — Navigation and project understanding

| Feature | Status | Notes |
| --- | --- | --- |
| Document links | Done | Server links are stored; Ctrl/Cmd-click opens the local target file. |
| File references and connections between files | Done | Find References plus document links cover imports and linked files. |
| Workspace-wide symbol search | Done | Workspace symbols panel with a free-text query box. |
| Semantic relationships | Done | Call hierarchy and type hierarchy cover calls and inheritance; document links cover module links. |
| Breadcrumb information | Done | The editor shows the document-symbol trail for the cursor line above the code. |
| Document highlights | Done | Highlights follow the cursor and distinguish read/write kinds. |
| Linked editing | Done | Linked ranges from `textDocument/linkedEditingRange` are kept in sync while one range is edited. |

### Tier 5 — Advanced capabilities

| Feature | Status | Notes |
| --- | --- | --- |
| Inlay hints | Done | Viewport-based `textDocument/inlayHint` widgets. |
| Inline values (DAP integration) | Not started | There is no debugger or DAP integration in the repository. |
| Document diagnostics | Done | Per-file diagnostics from the language server. |
| Workspace diagnostics | Done | `Mod-Shift-M` requests `workspace/diagnostic` and lists results; servers without `diagnosticProvider` show a notice instead. |
| Semantic highlighting with server token classifications | Done | Uses the server legend and semantic token classes. |

## 6. Revised requirements and three-system split

| Requirement | Status | Notes |
| --- | --- | --- |
| 1. Repository identity tracking | Done | Identities use `<login>/<name>`, with every copy tracked in `github/repos.json`. |
| 2. Conflict management | Done | Manager pulls only fast-forward and reports conflicts with explicit resolutions. Deploy conflicts are also detected against a file-hash baseline. |
| 3. Development environment recovery | Done | Startup warning with Restore/Discard; close warning; preserved copies. |
| 4. Visual-code consistency | Done | Canvas, generated React component and preview share one design state. In-memory updates are immediate; disk writes settle within 15–20 ms. |
| 5. Stable application protection | Done | No development command writes the installed app; native confirmations gate deploy and PR actions. |
| GitHub Manager split | Done | `modules/github_manager.rs` and `src/modules/github-manager/`. |
| Developer split | Done | `modules/dev_codespace.rs`, `dev_workspace.rs`, `github.rs`, and `src/modules/developer/`. |
| Visual Editor split | Done | `src/modules/developer/design.ts`, `GraphicalEditor.tsx`, and the Developer workbench. |

## 7. Previous follow-up to-do list — current state

| Follow-up item | Status | Notes |
| --- | --- | --- |
| Package and run the app on Windows, macOS, and Linux; verify GitHub flows, recovery toast, and Settings GUI | Not started | Blocked locally by Smart App Control; needs signed CI builds and real hardware. |
| GitHub OAuth device-flow sign-in | Done | Added `github_manager_device_start` and `github_manager_device_poll` with device-code UI in Settings > GitHub. Requires an OAuth App client ID. |
| Remaining LSP gaps (linked editing, code lenses, server folding/selection ranges, breadcrumbs, workspace diagnostics) | Done | All five are implemented. Inline values still need DAP integration (not started). |
| Cross-file code-action edits | Done | Foreign workspace edits are read and written through the guarded fs commands. Cross-file rename uses the same path. |
| GUI verification of the visual/code loop | Not started | Requires a runnable build and manual interaction. |
| Isolated dev window runtime | Done | The Developer window runs in a separate process with its own data directory, config directory, keychain service, instance marker (no updater), no control server and a PID file for open-state checks. |
| Review and commit `FilesMenu.tsx` context-menu fix | Done | The change stops the file browser's right-click event from reaching the desktop terminal menu. It is committed on its own. |

## 8. Verification for this pass

- Frontend typecheck: pass (`pnpm check-types`).
- Frontend lint: exit 0, 94 warnings and 1 info (unchanged from Phase 14).
- Frontend tests: 205 files passed, 1 skipped file; 1528 passed, 1 skipped test
  (`design.test.ts` 13/13, `extended.test.ts` 23/23).
- Frontend build: pass.
- Size check: pass (total client JS 1.56 MB gzipped, budget 1580 KB).
- Release script checks: 4/4 pass.
- Rust (WSL): `cargo fmt --check` pass; `cargo test --locked` pass (tarex lib
  459 passed, 1 ignored; integration suites 29, 4, 2, 27, 3, 9, 7, 15, 10
  passed); `cargo clippy --all-targets --locked -- -D warnings` pass.
- GUI and the separate Developer process were not run on any platform.

## 9. Remaining limitations

- GUI verification on Windows, macOS, and Linux is not done, including the new
  separate Developer process, live code/design sync, padding/alignment and the
  workspace symbol query box.
- GitHub device sign-in requires a user-supplied OAuth App client ID.
- Workspace diagnostics depend on server support.
- Inline values need a debugger/DAP layer that does not exist yet.
- The spawned Developer process uses the installed executable's bundle
  identifier; the separate dev build in `dev_workspace.rs` has its own.
- `FilesMenu.tsx` was committed from a reviewed working-tree change; the app
  was not run to verify the menu interaction visually.
