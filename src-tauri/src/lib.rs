pub mod modules;

#[cfg(target_os = "macos")]
use modules::app_menu;
use modules::{
    agent, control, fs, git, history, lsp, net, pty, secrets, shell, vibrancy, workspace,
};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
#[cfg(target_os = "macos")]
use tauri::{PhysicalPosition, WindowEvent};
use tauri_plugin_window_state::StateFlags;

/// Drained on first read so HMR / re-mounts can't replay the launch dir.
#[derive(Default)]
struct LaunchDir(Mutex<Option<String>>);

/// Drained on first read so HMR / re-mounts can't replay the launch files.
#[derive(Default)]
struct LaunchFiles(Mutex<Vec<String>>);

#[tauri::command]
fn get_launch_dir(state: State<'_, LaunchDir>) -> Option<String> {
    state.0.lock().expect("LaunchDir mutex poisoned").take()
}

#[tauri::command]
fn get_launch_files(state: State<'_, LaunchFiles>) -> Vec<String> {
    std::mem::take(&mut *state.0.lock().expect("LaunchFiles mutex poisoned"))
}

enum LaunchEntry {
    Dir(PathBuf),
    File(PathBuf),
}

#[derive(Default, Debug, PartialEq)]
struct LaunchTarget {
    dir: Option<String>,
    files: Vec<String>,
}

/// First dir arg (else the first file's parent) becomes the workspace; every
/// file arg is opened. Kept free of fs/env access so it stays unit-testable.
fn resolve_launch_target(entries: Vec<LaunchEntry>) -> LaunchTarget {
    let mut dir = None;
    let mut files = Vec::new();
    for entry in entries {
        match entry {
            LaunchEntry::Dir(path) => {
                if dir.is_none() {
                    dir = Some(fs::to_canon(&path));
                }
            }
            LaunchEntry::File(path) => {
                if dir.is_none() {
                    dir = path.parent().map(fs::to_canon);
                }
                files.push(fs::to_canon(&path));
            }
        }
    }
    LaunchTarget { dir, files }
}

fn parse_launch_target() -> LaunchTarget {
    let entries = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .filter_map(|arg| std::fs::canonicalize(arg).ok())
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            Some(if meta.is_dir() {
                LaunchEntry::Dir(path)
            } else {
                LaunchEntry::File(path)
            })
        })
        .collect();
    resolve_launch_target(entries)
}

const fn settings_always_on_top(is_macos: bool) -> bool {
    !is_macos
}

#[tauri::command]
async fn open_settings_window(app: tauri::AppHandle, tab: Option<String>) -> Result<(), String> {
    let url_path = match tab.as_deref() {
        Some(t) if !t.is_empty() => format!("settings.html?tab={}", t),
        _ => "settings.html".to_string(),
    };

    if let Some(window) = app.get_webview_window("settings") {
        #[cfg(not(target_os = "macos"))]
        let _ = window.set_always_on_top(true);
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(t) = tab.as_deref().filter(|s| !s.is_empty()) {
            // emit() serializes via JSON — no string-escape footgun, unlike
            // eval() with format!(). Frontend listens via Tauri event API.
            let _ = window.emit("tarex:settings-tab", t);
        }
        return Ok(());
    }

    let builder = WebviewWindowBuilder::new(&app, "settings", WebviewUrl::App(url_path.into()))
        .title("Settings")
        .inner_size(900.0, 700.0)
        .min_inner_size(820.0, 620.0)
        .resizable(true)
        .visible(false)
        .always_on_top(settings_always_on_top(cfg!(target_os = "macos")));

    // A normal-level child stays above Tarex but recedes with the app on macOS.
    // Never combine the macOS parent with always_on_top; that breaks WebView
    // compositing and can hide Settings behind the main window (#33, #957).
    let builder = if let Some(main) = app.get_webview_window("main") {
        builder.parent(&main).map_err(|e| e.to_string())?
    } else {
        builder
    };

    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true);

    // On Linux/Windows we render our own titlebar, so drop native chrome
    // and make the window transparent.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let builder = builder.decorations(false).transparent(true);

    let window = builder.build().map_err(|e| e.to_string())?;

    // Some Linux compositors (GNOME/Mutter with CSD-by-default) ignore the
    // builder-time decorations flag — re-assert it after realize.
    #[cfg(target_os = "linux")]
    {
        let _ = window.set_decorations(false);
    }

    #[cfg(target_os = "macos")]
    if let Some(main) = app.get_webview_window("main") {
        if let (Ok(main_pos), Ok(main_size), Ok(settings_size)) = (
            main.outer_position(),
            main.outer_size(),
            window.outer_size(),
        ) {
            let x = main_pos.x
                + ((main_size.width as i32).saturating_sub(settings_size.width as i32)) / 2;
            let y = main_pos.y
                + ((main_size.height as i32).saturating_sub(settings_size.height as i32)) / 2;
            let _ = window.set_position(PhysicalPosition::new(x, y));
        } else {
            let _ = window.center();
        }
    }

    Ok(())
}

/// A development instance is never offered a stable update, and a Linux build
/// outside an AppImage cannot self-update.
fn updates_enabled(dev_instance: bool, linux_appimage: bool) -> bool {
    !dev_instance && (!cfg!(target_os = "linux") || linux_appimage)
}

fn development_instance() -> bool {
    std::env::var_os("TAREX_DEV_INSTANCE").is_some_and(|value| value != "0")
}

#[tauri::command]
fn updater_supported() -> bool {
    updates_enabled(
        development_instance(),
        std::env::var_os("APPIMAGE").is_some(),
    )
}

/// Logs stay local: the app's own log directory always, stdout only for debug
/// builds where the developer asked for it. Nothing is ever sent anywhere.
/// `TAREX_LOG=debug` opts a user into the verbose detail (process paths,
/// command lines) that is otherwise kept out of the default `info` stream.
fn log_level() -> tauri_plugin_log::log::LevelFilter {
    level_from(std::env::var("TAREX_LOG").ok().as_deref())
}

fn level_from(value: Option<&str>) -> tauri_plugin_log::log::LevelFilter {
    match value {
        Some("debug") => tauri_plugin_log::log::LevelFilter::Debug,
        Some("trace") => tauri_plugin_log::log::LevelFilter::Trace,
        _ => tauri_plugin_log::log::LevelFilter::Info,
    }
}

fn log_targets() -> Vec<tauri_plugin_log::Target> {
    target_kinds_for(cfg!(debug_assertions))
        .into_iter()
        .map(tauri_plugin_log::Target::new)
        .collect()
}

fn target_kinds_for(stdout: bool) -> Vec<tauri_plugin_log::TargetKind> {
    let log_dir = tauri_plugin_log::TargetKind::LogDir { file_name: None };
    if stdout {
        vec![tauri_plugin_log::TargetKind::Stdout, log_dir]
    } else {
        vec![log_dir]
    }
}

#[cfg(test)]
mod updater_config_tests {
    use super::updates_enabled;

    #[test]
    fn a_development_instance_never_receives_stable_updates() {
        assert!(!updates_enabled(true, true));
    }

    #[test]
    fn a_stable_build_uses_the_platform_rule() {
        assert!(updates_enabled(false, true));
        assert_eq!(updates_enabled(false, false), !cfg!(target_os = "linux"));
    }

    #[test]
    fn updater_requires_signed_versions_from_the_fork_release_channel() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater: tauri_plugin_updater::Config =
            serde_json::from_value(config["plugins"]["updater"].clone()).unwrap();
        assert!(updater.require_signed_version);
        assert!(!updater.pubkey.is_empty());
        assert_eq!(updater.endpoints.len(), 1);
        assert_eq!(
            updater.endpoints[0].as_str(),
            "https://github.com/Kishir298/tarex-ui/releases/latest/download/latest.json"
        );
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("__tarex_notify") {
            if let (Some(agent), Some(event)) = (args.get(2), args.get(3)) {
                agent::emit_conout_marker(agent, event);
            }
            use std::io::Write;
            let mut out = std::io::stdout();
            let _ = out.write_all(b"{}");
            let _ = out.flush();
            std::process::exit(0);
        }
    }

    let launch = parse_launch_target();
    let cli_dir = launch.dir.clone();
    workspace::init_launch_cwd(cli_dir.as_deref());
    let control_state = control::ControlState::default();
    let control_for_setup = control_state.clone();

    let builder = tauri::Builder::default();
    let builder = builder.plugin(tauri_plugin_clipboard_manager::init());
    #[cfg(target_os = "macos")]
    let builder = builder
        .menu(app_menu::build)
        .on_menu_event(app_menu::handle_event);
    builder
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // Skip restoring VISIBLE — frontend calls window.show() after first
        // paint so the user never sees a transparent window-shadow flash on
        // Windows/Linux.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::all() & !StateFlags::VISIBLE)
                .build(),
        )
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log_level())
                .targets(log_targets())
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .setup(move |_app| {
            // Startup signal for the headless launch smoke test: a native line
            // proves the Tauri runtime reached setup even if the webview never
            // loads on a display-less runner.
            log::info!("tarex ui started");
            match modules::shared_storage::data_dir(_app.handle()) {
                Ok(dir) => {
                    modules::audit::init(dir);
                }
                Err(error) => log::warn!("audit log has no data directory: {error}"),
            }
            // The separate Developer process hosts only the Developer window:
            // it skips global keyboard hooks, the control server and the
            // stable window presentation, and keeps its own data, config and
            // keychain through the environment it was started with.
            let dev_window_process = std::env::var_os("TAREX_DEV_WINDOW")
                .is_some_and(|value| !value.is_empty() && value != "0");
            if !dev_window_process {
                modules::keyboard::install(_app.handle());
            }
            if let Err(error) = modules::ai_permission::init_store(_app.handle()) {
                log::warn!("agent permission store unavailable: {error}");
            }
            // Mirror the path registry into the asset protocol scope so media
            // previews resolve exactly the paths fs_* would allow. The static
            // scope in tauri.conf.json no longer grants `**`.
            let registry = _app.state::<workspace::WorkspaceRegistry>();
            let handle = _app.handle().clone();
            registry.set_asset_grant(move |path| {
                let scope = handle.asset_protocol_scope();
                let granted = if path.is_dir() {
                    scope.allow_directory(path, true)
                } else {
                    scope.allow_file(path)
                };
                if let Err(error) = granted {
                    log::warn!("asset scope grant for {} failed: {error}", path.display());
                }
            });
            registry.replay_asset_grants();
            if !dev_window_process {
                #[cfg(target_os = "macos")]
                modules::window_presentation::macos::install(_app.handle());
                if let Err(error) = control::start(_app.handle().clone(), control_for_setup.clone())
                {
                    log::warn!("could not start Tarex UI control server: {error}");
                }
            }
            #[cfg(target_os = "macos")]
            if !dev_window_process {
                if let Some(main) = _app.get_webview_window("main") {
                    let handle = _app.handle().clone();
                    main.on_window_event(move |event| {
                        // CloseRequested can be cancelled by the frontend guard.
                        if matches!(event, WindowEvent::Destroyed) {
                            if let Some(settings) = handle.get_webview_window("settings") {
                                let _ = settings.destroy();
                            }
                        }
                    });
                }
            }
            if dev_window_process {
                let registry = _app.state::<workspace::WorkspaceRegistry>();
                if let Err(error) =
                    modules::dev_codespace::start_developer_window_process(_app.handle(), &registry)
                {
                    return Err(error.into());
                }
            }
            Ok(())
        })
        .manage(pty::PtyState::default())
        .plugin(tauri_plugin_dialog::init())
        .manage(modules::dashboard::DashboardState::default())
        .manage(modules::system_monitor::SystemMonitorState::default())
        .manage(modules::terminal_clipboard::TerminalClipboardState::default())
        .manage(modules::process_control::ProcessControlState::default())
        .manage(modules::dev_workspace::DevWorkspaceState::default())
        .manage(modules::dev_codespace::DevCodespaceState::default())
        .manage(modules::window_presentation::WindowPresentationState::default())
        .manage(control_state)
        .manage(shell::ShellState::default())
        .manage(secrets::SecretsState::default())
        .manage(fs::watch::FsWatchState::default())
        .manage(history::HistoryState::default())
        .manage(lsp::LspState::default())
        .manage(modules::ai_session::AiSessionState::default())
        .manage(modules::ai_permission::PermissionState::default())
        .manage(modules::git::approval::GitApprovalState::default())
        .manage(fs::grep::ContentSearchState::default())
        .manage({
            let registry = workspace::WorkspaceRegistry::default();
            workspace::bootstrap_registry(&registry);
            if let Some(ref launch_dir) = cli_dir {
                let _ = registry.authorize(launch_dir);
            }
            registry
        })
        .manage(LaunchDir(Mutex::new(cli_dir)))
        .manage(LaunchFiles(Mutex::new(launch.files)))
        .invoke_handler(tauri::generate_handler![
            updater_supported,
            modules::audit::audit_record,
            modules::audit::audit_tail,
            modules::dev_workspace::dev_workspace_status,
            modules::dev_workspace::dev_workspace_prepare,
            modules::dev_workspace::dev_workspace_build,
            modules::dev_workspace::dev_workspace_launch,
            modules::dev_workspace::dev_workspace_reset,
            modules::dev_codespace::dev_codespace_start,
            modules::dev_codespace::dev_codespace_status,
            modules::dev_codespace::dev_codespace_open_window,
            modules::dev_codespace::dev_codespace_close,
            modules::dev_codespace::dev_codespace_conflicts,
            modules::dev_codespace::dev_codespace_deploy,
            modules::dev_codespace::dev_codespace_preserve,
            modules::dev_codespace::dev_codespace_restore_preserved,
            modules::dev_codespace::dev_codespace_delete_preserved,
            modules::dev_codespace::dev_codespace_notify_change,
            modules::github::github_repo_info,
            modules::github::github_list_releases,
            modules::github::github_submit_pr,
            modules::github_manager::github_manager_accounts,
            modules::github_manager::github_manager_connect,
            modules::github_manager::github_manager_remove_account,
            modules::github_manager::github_manager_list_repos,
            modules::github_manager::github_manager_sync_account,
            modules::github_manager::github_manager_sync_all,
            modules::github_manager::github_manager_pull_path,
            modules::github_manager::github_manager_resolve_conflict,
            modules::github_manager::github_manager_duplicate_repo,
            modules::github_manager::github_manager_identities,
            modules::github_manager::github_manager_device_start,
            modules::github_manager::github_manager_device_poll,
            modules::terminal_clipboard::terminal_clipboard_read,
            modules::shared_storage::shared_storage_paths,
            modules::shared_storage::imported_commands_read,
            modules::shared_storage::imported_commands_resolve,
            modules::dashboard::dashboard_snapshot,
            modules::system_monitor::system_monitor_summary,
            modules::system_monitor::system_monitor_processes,
            modules::system_monitor::system_monitor_close,
            modules::system_monitor::system_monitor_efficiency,
            modules::system_monitor::system_monitor_start_process,
            modules::keyboard::keyboard_layout,
            modules::dialog::dialog_open_files,
            modules::dialog::dialog_save_as,
            modules::dialog::open_path,
            modules::ai_session::ai_session_create,
            modules::ai_session::ai_session_set_plan_mode,
            modules::ai_session::ai_session_plan_mode,
            modules::ai_session::ai_read_file,
            modules::ai_session::ai_read_dir,
            modules::ai_session::ai_write_file,
            modules::ai_session::ai_shell_session_open,
            modules::ai_session::ai_shell_session_run,
            modules::ai_session::ai_shell_bg_spawn,
            modules::ai_session::ai_create_file,
            modules::ai_session::ai_create_dir,
            modules::ai_permission::ai_permission_check,
            modules::ai_permission::ai_permission_resolve,
            modules::ai_permission::ai_permission_rules,
            modules::process_control::suspended_processes,
            modules::process_control::control_process,
            modules::process_control::efficiency_mode_set,
            pty::pty_open,
            pty::pty_write,
            pty::pty_ack_output,
            pty::pty_diagnostics,
            pty::pty_resize,
            pty::pty_close,
            pty::pty_close_all,
            pty::pty_has_foreground_process,
            pty::pty_has_foreground_job,
            pty::pty_shell_name,
            pty::pty_list_shells,
            fs::tree::list_subdirs,
            fs::tree::fs_read_dir,
            fs::file::fs_read_file,
            fs::file::fs_write_file,
            fs::file::fs_stat,
            fs::file::fs_canonicalize,
            fs::mutate::fs_create_file,
            fs::mutate::fs_create_dir,
            fs::mutate::fs_rename,
            fs::mutate::fs_move,
            fs::mutate::fs_delete,
            fs::mutate::fs_delete_batch,
            fs::mutate::fs_copy,
            fs::mutate::fs_save_copy,
            fs::watch::fs_watch_add,
            fs::watch::fs_watch_remove,
            lsp::lsp_detect,
            lsp::lsp_host_pid,
            lsp::lsp_resolve_root,
            lsp::lsp_spawn,
            lsp::lsp_send,
            lsp::lsp_kill,
            fs::search::fs_search,
            fs::search::fs_list_files,
            fs::grep::fs_grep,
            fs::grep::fs_grep_interactive,
            fs::grep::fs_glob,
            git::commands::git_resolve_repo,
            git::commands::git_panel_snapshot,
            git::commands::git_status,
            git::commands::git_diff,
            git::commands::git_diff_content,
            git::commands::git_stage,
            git::commands::git_unstage,
            git::commands::git_discard,
            git::commands::git_commit,
            git::commands::git_approval_grant,
            git::commands::git_fetch,
            git::commands::git_pull_ff_only,
            git::commands::git_push,
            git::commands::git_log,
            git::commands::git_show_commit,
            git::commands::git_commit_files,
            git::commands::git_commit_file_diff,
            git::commands::git_remote_url,
            git::commands::git_list_branches,
            git::commands::git_checkout_branch,
            shell::shell_run_command,
            shell::shell_session_open,
            shell::shell_session_run,
            shell::shell_session_close,
            shell::shell_bg_spawn,
            shell::shell_bg_logs,
            shell::shell_bg_kill,
            shell::shell_bg_list,
            workspace::wsl_list_distros,
            workspace::wsl_default_distro,
            workspace::wsl_home,
            workspace::workspace_authorize,
            workspace::workspace_current_dir,
            control::control_frontend_ready,
            control::control_respond,
            get_launch_dir,
            get_launch_files,
            open_settings_window,
            agent::agent_enable_hooks,
            agent::agent_hooks_status,
            secrets::secrets_get,
            secrets::secrets_set,
            secrets::secrets_delete,
            secrets::secrets_get_all,
            secrets::legacy_import_credentials,
            net::lm_ping,
            net::ollama_list_models,
            net::ai_http_request,
            net::ai_http_stream,
            history::history_suggest,
            history::history_commands,
            history::history_record,
            history::history_list,
            vibrancy::window_backdrop_kind,
            vibrancy::window_set_backdrop,
            modules::window_presentation::window_presentation_state,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            match event {
                // Servers exit on stdin EOF, but destructors are not guaranteed
                // on process exit; kill explicitly.
                tauri::RunEvent::Exit => {
                    if let Some(state) =
                        app.try_state::<modules::terminal_clipboard::TerminalClipboardState>()
                    {
                        state.cleanup();
                    }
                    // Never leave processes the user suspended in a stopped
                    // state once Tarex is gone.
                    if let Some(state) =
                        app.try_state::<modules::process_control::ProcessControlState>()
                    {
                        state.resume_suspended_on_exit(app);
                    }
                    #[cfg(target_os = "macos")]
                    modules::window_presentation::macos::uninstall();
                    if let Some(state) = app.try_state::<lsp::LspState>() {
                        state.kill_all();
                    }
                    if let Some(state) = app.try_state::<control::ControlState>() {
                        state.shutdown();
                    }
                }
                // macOS delivers "Open With" files here, not as argv (cold and
                // warm start, several at once). Seed the drain-once state and
                // emit; canonicalize so the /tmp -> /private/tmp symlink can't
                // defeat openFileTab's path dedupe against a CLI launch.
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Opened { urls } => {
                    let entries = urls
                        .iter()
                        .filter_map(|u| u.to_file_path().ok())
                        .filter_map(|p| std::fs::canonicalize(p).ok())
                        .filter(|p| p.is_file())
                        .map(LaunchEntry::File)
                        .collect();
                    let target = resolve_launch_target(entries);
                    if target.files.is_empty() {
                        return;
                    }
                    if let Some(dir) = &target.dir {
                        if let Some(registry) = app.try_state::<workspace::WorkspaceRegistry>() {
                            let _ = registry.authorize(dir);
                        }
                        if let Some(state) = app.try_state::<LaunchDir>() {
                            *state.0.lock().expect("LaunchDir mutex poisoned") = Some(dir.clone());
                        }
                    }
                    if let Some(state) = app.try_state::<LaunchFiles>() {
                        *state.0.lock().expect("LaunchFiles mutex poisoned") = target.files.clone();
                    }
                    let _ = app.emit("tarex:open-file", target.files);
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod launch_target_tests {
    use super::{resolve_launch_target, settings_always_on_top, LaunchEntry, LaunchTarget};
    use std::path::PathBuf;

    #[test]
    fn no_entries_resolves_to_empty() {
        assert_eq!(resolve_launch_target(vec![]), LaunchTarget::default());
    }

    #[test]
    fn dir_arg_sets_workspace_and_opens_nothing() {
        let out = resolve_launch_target(vec![LaunchEntry::Dir(PathBuf::from("/home/u/proj"))]);
        assert_eq!(out.dir.as_deref(), Some("/home/u/proj"));
        assert!(out.files.is_empty());
    }

    #[test]
    fn file_arg_opens_file_and_uses_parent_as_workspace() {
        let out = resolve_launch_target(vec![LaunchEntry::File(PathBuf::from(
            "/home/u/proj/main.rs",
        ))]);
        assert_eq!(out.dir.as_deref(), Some("/home/u/proj"));
        assert_eq!(out.files, vec!["/home/u/proj/main.rs".to_string()]);
    }

    #[test]
    fn multiple_files_all_open_and_first_parent_wins() {
        let out = resolve_launch_target(vec![
            LaunchEntry::File(PathBuf::from("/a/one.txt")),
            LaunchEntry::File(PathBuf::from("/b/two.txt")),
        ]);
        assert_eq!(out.dir.as_deref(), Some("/a"));
        assert_eq!(
            out.files,
            vec!["/a/one.txt".to_string(), "/b/two.txt".to_string()]
        );
    }

    #[test]
    fn explicit_dir_takes_precedence_over_file_parent() {
        let out = resolve_launch_target(vec![
            LaunchEntry::Dir(PathBuf::from("/workspace")),
            LaunchEntry::File(PathBuf::from("/other/x.rs")),
        ]);
        assert_eq!(out.dir.as_deref(), Some("/workspace"));
        assert_eq!(out.files, vec!["/other/x.rs".to_string()]);
    }

    #[test]
    fn settings_float_only_outside_macos() {
        assert!(!settings_always_on_top(true));
        assert!(settings_always_on_top(false));
    }
}

#[cfg(test)]
mod log_config_tests {
    use super::*;

    #[test]
    fn default_log_level_is_info_and_only_an_exact_opt_in_lowers_it() {
        assert!(matches!(
            level_from(None),
            tauri_plugin_log::log::LevelFilter::Info
        ));
        assert!(matches!(
            level_from(Some("")),
            tauri_plugin_log::log::LevelFilter::Info
        ));
        assert!(matches!(
            level_from(Some("info")),
            tauri_plugin_log::log::LevelFilter::Info
        ));
        assert!(matches!(
            level_from(Some("DEBUG")),
            tauri_plugin_log::log::LevelFilter::Info
        ));
        assert!(matches!(
            level_from(Some("verbose")),
            tauri_plugin_log::log::LevelFilter::Info
        ));
    }

    #[test]
    fn verbose_detail_needs_an_explicit_request() {
        assert!(matches!(
            level_from(Some("debug")),
            tauri_plugin_log::log::LevelFilter::Debug
        ));
        assert!(matches!(
            level_from(Some("trace")),
            tauri_plugin_log::log::LevelFilter::Trace
        ));
    }

    #[test]
    fn release_builds_write_only_to_the_local_log_directory() {
        let release = target_kinds_for(false);
        assert_eq!(release.len(), 1);
        assert!(matches!(
            release[0],
            tauri_plugin_log::TargetKind::LogDir { .. }
        ));
    }

    #[test]
    fn debug_builds_also_mirror_to_stdout() {
        let debug = target_kinds_for(true);
        assert_eq!(debug.len(), 2);
        assert!(matches!(debug[0], tauri_plugin_log::TargetKind::Stdout));
        assert!(matches!(
            debug[1],
            tauri_plugin_log::TargetKind::LogDir { .. }
        ));
    }
}
