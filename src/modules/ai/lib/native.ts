import { invoke } from "@tauri-apps/api/core";
import { currentWorkspaceEnv } from "@/modules/workspace";

export type ReadResult =
  | { kind: "text"; content: string; size: number }
  | { kind: "binary"; size: number }
  | { kind: "toolarge"; size: number; limit: number };

export type DirEntry = {
  name: string;
  kind: "file" | "dir" | "symlink";
  size: number;
  mtime: number;
  gitignored: boolean;
};

export type CommandOutput = {
  stdout: string;
  stderr: string;
  exit_code: number | null;
  timed_out: boolean;
  truncated: boolean;
};

export type GrepHit = {
  path: string;
  rel: string;
  line: number;
  text: string;
};

export type GrepResponse = {
  hits: GrepHit[];
  truncated: boolean;
  files_scanned: number;
};

export type GlobHit = { path: string; rel: string };
export type GlobResponse = { hits: GlobHit[]; truncated: boolean };

export type GitRepoInfo = {
  repoRoot: string;
  branch: string;
  upstream: string | null;
  isDetached: boolean;
};

export type GitChangedFile = {
  path: string;
  originalPath: string | null;
  indexStatus: string;
  worktreeStatus: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
  statusLabel: string;
};

export type GitStatusSnapshot = {
  repoRoot: string;
  branch: string;
  upstream: string | null;
  ahead: number;
  behind: number;
  isDetached: boolean;
  truncated: boolean;
  changedFiles: GitChangedFile[];
};

export type GitDiffResult = {
  diffText: string;
  truncated: boolean;
};

export type GitDiffContentResult = {
  originalContent: string;
  modifiedContent: string;
  isBinary: boolean;
  fallbackPatch: string;
  truncated: boolean;
};

export type GitCommitResult = {
  commitSha: string;
  summary: string;
};

export type GitPushResult = {
  remote: string | null;
  branch: string | null;
  pushed: boolean;
};

export type GitLogEntry = {
  sha: string;
  shortSha: string;
  author: string;
  authorEmail: string;
  timestampSecs: number;
  parents: string[];
  subject: string;
  filesChanged: number;
  insertions: number;
  deletions: number;
};

export type GitCommitFileChange = {
  path: string;
  originalPath: string | null;
  status: string;
  statusLabel: string;
  added: number;
  removed: number;
  isBinary: boolean;
};

export type GitPanelSnapshot = {
  repo: GitRepoInfo | null;
  status: GitStatusSnapshot | null;
};

export type GitDiscardEntry = {
  path: string;
  untracked: boolean;
};

export type GitBranchEntry = {
  name: string;
  kind: "local" | "worktree";
  worktreePath: string | null;
  isHead: boolean;
  isDetached: boolean;
};

export type GitBranchListResult = {
  branches: GitBranchEntry[];
};

export const native = {
  workspaceCurrentDir: () => invoke<string>("workspace_current_dir"),
  workspaceAuthorize: (path: string) =>
    invoke<string>("workspace_authorize", {
      path,
      workspace: currentWorkspaceEnv(),
    }),
  readFile: (path: string) =>
    invoke<ReadResult>("fs_read_file", {
      path,
      workspace: currentWorkspaceEnv(),
    }),
  writeFile: (path: string, content: string) =>
    invoke<void>("fs_write_file", {
      path,
      content,
      workspace: currentWorkspaceEnv(),
    }),
  // Agent write surface. These require a live session token and are refused
  // while plan mode is on — see src-tauri/src/modules/ai_session.rs. The
  // user-facing editor keeps using writeFile above.
  aiSessionCreate: (workspaceRoot?: string | null) =>
    invoke<string>("ai_session_create", { workspaceRoot: workspaceRoot ?? null }),
  aiSetPlanMode: (active: boolean) =>
    invoke<boolean>("ai_session_set_plan_mode", { active }),
  aiPlanMode: () => invoke<boolean>("ai_session_plan_mode"),
  aiPermissionCheck: (params: {
    session: string;
    tool: string;
    command?: string | null;
    path?: string | null;
    cwd?: string | null;
  }) =>
    invoke<{
      decision: "allow" | "ask" | "deny";
      reason?: string | null;
      requestId?: string | null;
    }>("ai_permission_check", {
      session: params.session,
      tool: params.tool,
      command: params.command ?? null,
      path: params.path ?? null,
      cwd: params.cwd ?? null,
    }),
  aiPermissionResolve: (params: {
    session: string;
    requestId: string;
    choice: "allow_once" | "always_allow" | "deny";
  }) =>
    invoke<{
      decision: "allow" | "deny";
      approvalId?: string | null;
      reason?: string | null;
    }>("ai_permission_resolve", {
      session: params.session,
      requestId: params.requestId,
      choice: params.choice,
    }),
  aiPermissionRules: (session: string) =>
    invoke<Array<{ tool: string; key: string }>>("ai_permission_rules", {
      session,
    }),
  aiReadFile: (
    path: string,
    session: string,
    approvalId?: string | null,
    force?: boolean,
  ) =>
    invoke<ReadResult>("ai_read_file", {
      path,
      workspace: currentWorkspaceEnv(),
      force: force ?? null,
      session,
      approvalId: approvalId ?? null,
    }),
  aiReadDir: (path: string, session: string, approvalId?: string | null) =>
    invoke<DirEntry[]>("ai_read_dir", {
      path,
      showHidden: false,
      gitDecorations: null,
      workspace: currentWorkspaceEnv(),
      session,
      approvalId: approvalId ?? null,
    }),
  aiWriteFile: (
    path: string,
    content: string,
    session: string,
    approvalId?: string | null,
  ) =>
    invoke<number>("ai_write_file", {
      path,
      content,
      session,
      approvalId: approvalId ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  aiCreateFile: (
    path: string,
    session: string,
    approvalId?: string | null,
  ) =>
    invoke<void>("ai_create_file", {
      path,
      session,
      approvalId: approvalId ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  aiCreateDir: (
    path: string,
    session: string,
    approvalId?: string | null,
  ) =>
    invoke<void>("ai_create_dir", {
      path,
      session,
      approvalId: approvalId ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  // Agent shell surface. Same native plan-mode gate as the write commands,
  // so a plan cannot mutate through a shell instead of a write tool. The
  // user-facing `shell_*` commands above stay unauthenticated for the UI.
  aiShellSessionOpen: (cwd: string | null | undefined, session: string) =>
    invoke<number>("ai_shell_session_open", {
      cwd: cwd ?? null,
      session,
      workspace: currentWorkspaceEnv(),
    }),
  aiShellSessionRun: (
    id: number,
    command: string,
    cwd: string | null | undefined,
    timeoutSecs: number | undefined,
    session: string,
    approvalId?: string | null,
  ) =>
    invoke<{
      stdout: string;
      stderr: string;
      exit_code: number | null;
      timed_out: boolean;
      truncated: boolean;
      cwd_after: string;
    }>("ai_shell_session_run", {
      request: {
        id,
        command,
        cwd: cwd ?? null,
        timeoutSecs: timeoutSecs ?? null,
        approvalId: approvalId ?? null,
      },
      session,
      workspace: currentWorkspaceEnv(),
    }),
  aiShellBgSpawn: (
    command: string,
    cwd: string | null | undefined,
    session: string,
    approvalId?: string | null,
  ) =>
    invoke<number>("ai_shell_bg_spawn", {
      command,
      cwd: cwd ?? null,
      session,
      approvalId: approvalId ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  canonicalize: (path: string) =>
    invoke<string>("fs_canonicalize", {
      path,
      workspace: currentWorkspaceEnv(),
    }),
  createFile: (path: string) =>
    invoke<void>("fs_create_file", { path, workspace: currentWorkspaceEnv() }),
  createDir: (path: string) =>
    invoke<void>("fs_create_dir", { path, workspace: currentWorkspaceEnv() }),
  // AI tooling never sees dot-prefixed entries regardless of the user's
  // explorer preference — keeps .git / .env / .ssh out of agent context.
  readDir: (path: string) =>
    invoke<DirEntry[]>("fs_read_dir", {
      path,
      showHidden: false,
      workspace: currentWorkspaceEnv(),
    }),
  grep: (params: {
    pattern: string;
    root: string;
    glob?: string[];
    caseInsensitive?: boolean;
    maxResults?: number;
  }) =>
    invoke<GrepResponse>("fs_grep", {
      pattern: params.pattern,
      root: params.root,
      glob: params.glob ?? null,
      caseInsensitive: params.caseInsensitive ?? null,
      maxResults: params.maxResults ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  glob: (params: { pattern: string; root: string; maxResults?: number }) =>
    invoke<GlobResponse>("fs_glob", {
      pattern: params.pattern,
      root: params.root,
      maxResults: params.maxResults ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  runCommand: (
    command: string,
    cwd?: string | null,
    timeoutSecs?: number,
  ) =>
    invoke<CommandOutput>("shell_run_command", {
      command,
      cwd: cwd ?? null,
      timeoutSecs: timeoutSecs ?? null,
      workspace: currentWorkspaceEnv(),
    }),

  shellSessionOpen: (cwd?: string | null) =>
    invoke<number>("shell_session_open", {
      cwd: cwd ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  shellSessionRun: (
    id: number,
    command: string,
    cwd?: string | null,
    timeoutSecs?: number,
  ) =>
    invoke<{
      stdout: string;
      stderr: string;
      exit_code: number | null;
      timed_out: boolean;
      truncated: boolean;
      cwd_after: string;
    }>("shell_session_run", {
      id,
      command,
      cwd: cwd ?? null,
      timeoutSecs: timeoutSecs ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  shellSessionClose: (id: number) =>
    invoke<void>("shell_session_close", { id }),
  shellBgSpawn: (command: string, cwd?: string | null) =>
    invoke<number>("shell_bg_spawn", {
      command,
      cwd: cwd ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  shellBgLogs: (handle: number, sinceOffset?: number, maxBytes?: number) =>
    invoke<{
      bytes: string;
      next_offset: number;
      dropped: number;
      exited: boolean;
      exit_code: number | null;
    }>("shell_bg_logs", {
      handle,
      sinceOffset: sinceOffset ?? null,
      maxBytes: maxBytes ?? null,
    }),
  shellBgKill: (handle: number) => invoke<void>("shell_bg_kill", { handle }),
  shellBgList: () =>
    invoke<
      {
        handle: number;
        command: string;
        cwd: string | null;
        started_at_ms: number;
        exited: boolean;
        exit_code: number | null;
      }[]
    >("shell_bg_list"),
  gitResolveRepo: (cwd: string) =>
    invoke<GitRepoInfo | null>("git_resolve_repo", {
      cwd,
      workspace: currentWorkspaceEnv(),
    }),
  gitPanelSnapshot: (cwd: string) =>
    invoke<GitPanelSnapshot>("git_panel_snapshot", {
      cwd,
      workspace: currentWorkspaceEnv(),
    }),
  gitStatus: (repoRoot: string) =>
    invoke<GitStatusSnapshot>("git_status", {
      repoRoot,
      workspace: currentWorkspaceEnv(),
    }),
  gitDiff: (repoRoot: string, path: string | null, staged: boolean) =>
    invoke<GitDiffResult>("git_diff", {
      repoRoot,
      path,
      staged,
      workspace: currentWorkspaceEnv(),
    }),
  gitDiffContent: (
    repoRoot: string,
    path: string,
    staged: boolean,
    originalPath?: string | null,
  ) =>
    invoke<GitDiffContentResult>("git_diff_content", {
      repoRoot,
      path,
      staged,
      originalPath: originalPath ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  gitStage: (repoRoot: string, paths: string[]) =>
    invoke<void>("git_stage", {
      repoRoot,
      paths,
      workspace: currentWorkspaceEnv(),
    }),
  gitUnstage: (repoRoot: string, paths: string[]) =>
    invoke<void>("git_unstage", {
      repoRoot,
      paths,
      workspace: currentWorkspaceEnv(),
    }),
  gitDiscard: (repoRoot: string, entries: GitDiscardEntry[]) =>
    invoke<void>("git_discard", {
      repoRoot,
      entries,
      workspace: currentWorkspaceEnv(),
    }),
  gitCommit: (repoRoot: string, message: string) =>
    invoke<GitCommitResult>("git_commit", {
      repoRoot,
      message,
      workspace: currentWorkspaceEnv(),
    }),
  gitApprovalGrant: (repoRoot: string, action: "fetch" | "pull" | "push") =>
    invoke<string>("git_approval_grant", { repoRoot, action }),
  gitFetch: (repoRoot: string, approval: string) =>
    invoke<void>("git_fetch", {
      repoRoot,
      approval,
      workspace: currentWorkspaceEnv(),
    }),
  gitPullFfOnly: (repoRoot: string, approval: string) =>
    invoke<void>("git_pull_ff_only", {
      repoRoot,
      approval,
      workspace: currentWorkspaceEnv(),
    }),
  gitPush: (repoRoot: string, approval: string) =>
    invoke<GitPushResult>("git_push", {
      repoRoot,
      approval,
      workspace: currentWorkspaceEnv(),
    }),
  gitLog: (repoRoot: string, options?: { limit?: number; beforeSha?: string }) =>
    invoke<GitLogEntry[]>("git_log", {
      repoRoot,
      limit: options?.limit ?? null,
      beforeSha: options?.beforeSha ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  gitShowCommit: (repoRoot: string, sha: string) =>
    invoke<GitDiffResult>("git_show_commit", {
      repoRoot,
      sha,
      workspace: currentWorkspaceEnv(),
    }),
  gitCommitFiles: (repoRoot: string, sha: string) =>
    invoke<GitCommitFileChange[]>("git_commit_files", {
      repoRoot,
      sha,
      workspace: currentWorkspaceEnv(),
    }),
  gitCommitFileDiff: (
    repoRoot: string,
    sha: string,
    path: string,
    originalPath?: string | null,
  ) =>
    invoke<GitDiffContentResult>("git_commit_file_diff", {
      repoRoot,
      sha,
      path,
      originalPath: originalPath ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  gitRemoteUrl: (repoRoot: string, name?: string) =>
    invoke<string | null>("git_remote_url", {
      repoRoot,
      name: name ?? null,
      workspace: currentWorkspaceEnv(),
    }),
  gitListBranches: (repoRoot: string) =>
    invoke<GitBranchListResult>("git_list_branches", {
      repoRoot,
      workspace: currentWorkspaceEnv(),
    }),
  gitCheckoutBranch: (repoRoot: string, branch: string) =>
    invoke<void>("git_checkout_branch", {
      repoRoot,
      branch,
      workspace: currentWorkspaceEnv(),
    }),
};
