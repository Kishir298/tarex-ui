import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

export type GithubAccount = {
  login: string;
  folder: string;
  repoCount: number;
};

export type GithubRepo = {
  account: string;
  name: string;
  fullName: string;
  cloneUrl: string;
  defaultBranch: string;
  private: boolean;
  localPath: string;
  cloned: boolean;
};

export type SyncIssue = {
  repo: string;
  path: string;
  message: string;
  localChanges: string[];
};

export type SyncReport = {
  account: string;
  cloned: string[];
  updated: string[];
  upToDate: string[];
  conflicts: SyncIssue[];
  errors: string[];
};

export type PullResult = {
  path: string;
  identity: string | null;
  pulled: boolean;
  updated: boolean;
  localChanges: string[];
  conflict: boolean;
  message: string;
};

export type RepoCopy = {
  identity: string;
  source: string;
  path: string;
};

export type IdentityPath = {
  path: string;
  exists: boolean;
};

export type RepoIdentity = {
  identity: string;
  account: string;
  name: string;
  paths: IdentityPath[];
};

export type ConflictStrategy = "keep_local" | "take_remote";

export type GitHubDeviceStart = {
  deviceCode: string;
  userCode: string;
  verificationUri: string;
  expiresIn: number;
  interval: number;
};

export type GitHubDevicePoll =
  | { status: "pending" | "slowDown" | "expired" | "denied" }
  | { status: "authorized"; token: string }
  | { status: "failed"; message: string };

/** One-line summary for the Settings window. Pure. */
export function summarizeSync(report: SyncReport): string {
  const parts = [
    `${report.cloned.length} cloned`,
    `${report.updated.length} updated`,
    `${report.upToDate.length} up to date`,
  ];
  if (report.conflicts.length > 0) parts.push(`${report.conflicts.length} conflict(s)`);
  if (report.errors.length > 0) parts.push(`${report.errors.length} error(s)`);
  return parts.join(", ");
}

/** Short conflict description listing the changed files. Pure. */
export function describeConflict(result: PullResult): string {
  if (!result.conflict) return result.message;
  const files = result.localChanges.slice(0, 3).join(", ");
  if (result.localChanges.length > 0) {
    return `${result.message} Changed: ${files}${result.localChanges.length > 3 ? " and more" : ""}.`;
  }
  return result.message;
}

export async function listGithubAccounts(): Promise<GithubAccount[]> {
  return invoke<GithubAccount[]>("github_manager_accounts");
}

export async function connectGithubAccount(token: string): Promise<GithubAccount> {
  return invoke<GithubAccount>("github_manager_connect", { token });
}

export async function startGithubDeviceLogin(
  clientId: string,
): Promise<GitHubDeviceStart> {
  return invoke<GitHubDeviceStart>("github_manager_device_start", { clientId });
}

export async function pollGithubDeviceLogin(
  clientId: string,
  deviceCode: string,
): Promise<GitHubDevicePoll> {
  return invoke<GitHubDevicePoll>("github_manager_device_poll", {
    clientId,
    deviceCode,
  });
}

export async function removeGithubAccount(login: string): Promise<void> {
  await invoke("github_manager_remove_account", { login });
}

export async function listGithubRepos(login: string): Promise<GithubRepo[]> {
  return invoke<GithubRepo[]>("github_manager_list_repos", { login });
}

export async function syncGithubAccount(login: string): Promise<SyncReport> {
  return invoke<SyncReport>("github_manager_sync_account", { login });
}

export async function pullGithubPath(path: string): Promise<PullResult | null> {
  return invoke<PullResult | null>("github_manager_pull_path", { path });
}

export async function syncAllGithubRepos(): Promise<PullResult[]> {
  return invoke<PullResult[]>("github_manager_sync_all");
}

export async function resolveGithubConflict(
  path: string,
  strategy: ConflictStrategy,
): Promise<PullResult> {
  return invoke<PullResult>("github_manager_resolve_conflict", { path, strategy });
}

export async function duplicateGithubRepo(
  sourcePath: string,
  destinationParent: string,
): Promise<RepoCopy> {
  return invoke<RepoCopy>("github_manager_duplicate_repo", {
    sourcePath,
    destinationParent,
  });
}

export async function listGithubIdentities(): Promise<RepoIdentity[]> {
  return invoke<RepoIdentity[]>("github_manager_identities");
}

// Pulls the same repository folder at most once per minute so terminal `cd`
// updates do not spam fetch/pull.
const PULL_THROTTLE_MS = 60_000;
const lastPulled = new Map<string, number>();

function pullKey(path: string): string {
  const normalized = path.replace(/\\/g, "/").replace(/\/+$/, "");
  // Repository root: the user may open a subfolder inside a clone.
  const marker = "/GitHub/";
  const index = normalized.indexOf(marker);
  if (index >= 0) {
    const rest = normalized.slice(index + marker.length).split("/");
    if (rest.length >= 2) return `${rest[0]}/${rest[1]}`;
  }
  return normalized;
}

/** Returns true when this folder should be pulled now. Pure apart from the map. */
export function shouldPullNow(path: string, now = Date.now()): boolean {
  const key = pullKey(path);
  const previous = lastPulled.get(key);
  if (previous !== undefined && now - previous < PULL_THROTTLE_MS) return false;
  lastPulled.set(key, now);
  return true;
}

export function resetPullThrottle(): void {
  lastPulled.clear();
}

/** Auto-pull when a repository folder opens. Never throws to the caller. */
export async function autoPullFolder(path: string | null): Promise<void> {
  if (!path) return;
  if (!shouldPullNow(path)) return;
  try {
    const result = await pullGithubPath(path);
    if (!result) return;
    if (result.conflict) {
      toast.warning("GitHub update needs your decision", {
        description: describeConflict(result),
      });
    } else if (result.updated) {
      toast.success("Pulled updates from GitHub", {
        description: result.identity ?? result.path,
      });
    }
  } catch (error) {
    console.error("[github-manager] auto-pull failed", error);
  }
}

/** Pull all tracked repositories when Tarex UI opens. Never throws. */
export async function autoSyncOnOpen(): Promise<void> {
  try {
    const results = await syncAllGithubRepos();
    const conflicts = results.filter((result) => result.conflict);
    const updated = results.filter((result) => result.updated);
    if (conflicts.length > 0) {
      toast.warning(
        `${conflicts.length} GitHub ${conflicts.length === 1 ? "copy needs" : "copies need"} a conflict decision`,
        { description: conflicts.map(describeConflict).slice(0, 3).join(" ") },
      );
    } else if (updated.length > 0) {
      toast.success(
        `Pulled updates for ${updated.length} GitHub ${updated.length === 1 ? "repository" : "repositories"}`,
      );
    }
  } catch (error) {
    console.error("[github-manager] sync on open failed", error);
  }
}
