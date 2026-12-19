import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { openExternalUrl } from "@/lib/external-link";
import {
  type ConflictStrategy,
  connectGithubAccount,
  describeConflict,
  duplicateGithubRepo,
  type GitHubDeviceStart,
  type GithubAccount,
  type GithubRepo,
  listGithubAccounts,
  listGithubIdentities,
  listGithubRepos,
  pollGithubDeviceLogin,
  type PullResult,
  type RepoIdentity,
  removeGithubAccount,
  resolveGithubConflict,
  startGithubDeviceLogin,
  type SyncReport,
  summarizeSync,
  syncGithubAccount,
} from "@/modules/github-manager";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { SectionHeader } from "../components/SectionHeader";
import { SettingRow } from "../components/SettingRow";

type GithubRelease = {
  tagName: string;
  name: string;
  prerelease: boolean;
  draft: boolean;
  htmlUrl: string;
  publishedAt: string | null;
  body: string | null;
};

const TOKEN_ACCOUNT = "github-token";
const KEYCHAIN_SERVICE = "tarex-ai";

export function GitHubSection() {
  const [owner, setOwner] = useState("Kishir298");
  const [repo, setRepo] = useState("tarex-ui");
  const [token, setToken] = useState("");
  const [loading, setLoading] = useState(false);
  const [releases, setReleases] = useState<GithubRelease[]>([]);
  const [error, setError] = useState<string | null>(null);

  const [accounts, setAccounts] = useState<GithubAccount[]>([]);
  const [accountToken, setAccountToken] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [reposByAccount, setReposByAccount] = useState<Record<string, GithubRepo[]>>({});
  const [identities, setIdentities] = useState<RepoIdentity[]>([]);
  const [conflicts, setConflicts] = useState<Record<string, PullResult>>({});
  const [duplicateParent, setDuplicateParent] = useState<Record<string, string>>({});
  const [oauthClientId, setOauthClientId] = useState(() => {
    try {
      return window.localStorage.getItem("tarex-github-oauth-client-id") ?? "";
    } catch {
      return "";
    }
  });
  const [deviceLogin, setDeviceLogin] = useState<GitHubDeviceStart | null>(null);
  const deviceRunRef = useRef(0);

  useEffect(
    () => () => {
      deviceRunRef.current += 1;
    },
    [],
  );

  const loadManager = useCallback(async () => {
    try {
      const [nextAccounts, nextIdentities] = await Promise.all([
        listGithubAccounts(),
        listGithubIdentities(),
      ]);
      setAccounts(nextAccounts);
      setIdentities(nextIdentities);
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  useEffect(() => {
    void loadManager();
  }, [loadManager]);

  useEffect(() => {
    void invoke<string | null>("secrets_get", {
      service: KEYCHAIN_SERVICE,
      account: TOKEN_ACCOUNT,
    })
      .then((value) => {
        if (value) setToken(value);
      })
      .catch(() => {});
  }, []);

  const saveToken = useCallback(async () => {
    try {
      await invoke("secrets_set", {
        service: KEYCHAIN_SERVICE,
        account: TOKEN_ACCOUNT,
        password: token.trim(),
      });
      toast.success(
        token.trim()
          ? "GitHub token saved to the OS keychain"
          : "GitHub token removed",
      );
    } catch (cause) {
      toast.error(String(cause));
    }
  }, [token]);

  const connectAccount = useCallback(async () => {
    setConnecting(true);
    setError(null);
    try {
      const account = await connectGithubAccount(accountToken.trim());
      setAccountToken("");
      toast.success(`Connected GitHub account ${account.login}`);
      await loadManager();
      // Clone every repository into Documents/GitHub/<username> right away.
      try {
        const report = await syncGithubAccount(account.login);
        toast.success(`GitHub sync for ${account.login}: ${summarizeSync(report)}`);
      } catch (cause) {
        setError(`Connected ${account.login}, but cloning repositories failed: ${String(cause)}`);
      }
    } catch (cause) {
      setError(String(cause));
    } finally {
      setConnecting(false);
    }
  }, [accountToken, loadManager]);

  const startDeviceLogin = useCallback(async () => {
    const clientId = oauthClientId.trim();
    if (!clientId) {
      setError("Enter a GitHub OAuth app client ID first.");
      return;
    }
    setConnecting(true);
    setError(null);
    try {
      try {
        window.localStorage.setItem("tarex-github-oauth-client-id", clientId);
      } catch {
        // Storage may be unavailable; the ID is only a convenience value.
      }
      const started = await startGithubDeviceLogin(clientId);
      setDeviceLogin(started);
      setConnecting(false);
      const run = ++deviceRunRef.current;
      let intervalMs = Math.max(5, started.interval) * 1000;
      const expiresAt = Date.now() + started.expiresIn * 1000;
      const poll = async (): Promise<void> => {
        if (deviceRunRef.current !== run) return;
        if (Date.now() >= expiresAt) {
          setDeviceLogin(null);
          setError("GitHub sign-in code expired. Start sign-in again.");
          return;
        }
        await new Promise((resolve) => setTimeout(resolve, intervalMs));
        if (deviceRunRef.current !== run) return;
        try {
          const result = await pollGithubDeviceLogin(
            clientId,
            started.deviceCode,
          );
          if (result.status === "pending") {
            await poll();
            return;
          }
          if (result.status === "slowDown") {
            intervalMs += 5000;
            await poll();
            return;
          }
          if (result.status === "authorized") {
            const account = await connectGithubAccount(result.token);
            setDeviceLogin(null);
            toast.success(`Signed in as ${account.login}`);
            await loadManager();
            try {
              const report = await invoke<SyncReport>(
                "github_manager_sync_account",
                { login: account.login },
              );
              toast.success(
                `GitHub sync for ${account.login}: ${summarizeSync(report)}`,
              );
            } catch (cause) {
              setError(
                `Signed in as ${account.login}, but cloning repositories failed: ${String(cause)}`,
              );
            }
            return;
          }
          setDeviceLogin(null);
          setError(
            result.status === "expired"
              ? "GitHub sign-in code expired. Start sign-in again."
              : result.status === "denied"
                ? "GitHub sign-in was denied."
                : result.status === "failed"
                  ? result.message
                  : "GitHub sign-in did not complete.",
          );
        } catch (cause) {
          setDeviceLogin(null);
          setError(String(cause));
        }
      };
      void poll();
    } catch (cause) {
      setConnecting(false);
      setError(String(cause));
    }
  }, [loadManager, oauthClientId]);

  const cancelDeviceLogin = useCallback(() => {
    deviceRunRef.current += 1;
    setDeviceLogin(null);
  }, []);

  const syncAccount = useCallback(
    async (login: string) => {
      setLoading(true);
      setError(null);
      try {
        const report = await syncGithubAccount(login);
        toast.success(`GitHub sync for ${login}: ${summarizeSync(report)}`);
        for (const issue of report.conflicts) {
          setConflicts((current) => ({
            ...current,
            [issue.path]: {
              path: issue.path,
              identity: issue.repo,
              pulled: false,
              updated: false,
              localChanges: issue.localChanges,
              conflict: true,
              message: issue.message,
            },
          }));
        }
        await loadManager();
        const repos = await listGithubRepos(login);
        setReposByAccount((current) => ({ ...current, [login]: repos }));
      } catch (cause) {
        setError(String(cause));
      } finally {
        setLoading(false);
      }
    },
    [loadManager],
  );

  const showRepos = useCallback(async (login: string) => {
    setError(null);
    try {
      const repos = await listGithubRepos(login);
      setReposByAccount((current) => ({ ...current, [login]: repos }));
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  const disconnect = useCallback(
    async (login: string) => {
      try {
        await removeGithubAccount(login);
        toast.success(`Removed GitHub account ${login}. Local clones stay on disk.`);
        await loadManager();
      } catch (cause) {
        setError(String(cause));
      }
    },
    [loadManager],
  );

  const resolveConflict = useCallback(
    async (path: string, strategy: ConflictStrategy) => {
      setError(null);
      try {
        const result = await resolveGithubConflict(path, strategy);
        toast.success(describeConflict(result));
        setConflicts((current) => {
          const next = { ...current };
          delete next[path];
          return next;
        });
        await loadManager();
      } catch (cause) {
        setError(String(cause));
      }
    },
    [loadManager],
  );

  const duplicateCopy = useCallback(
    async (sourcePath: string) => {
      const parent = (duplicateParent[sourcePath] ?? "").trim();
      if (!parent) {
        setError("Enter a destination folder for the duplicate copy.");
        return;
      }
      setError(null);
      try {
        const copy = await duplicateGithubRepo(sourcePath, parent);
        toast.success(`Duplicated ${copy.identity} to ${copy.path}. The original stays in place.`);
        setDuplicateParent((current) => ({ ...current, [sourcePath]: "" }));
        await loadManager();
      } catch (cause) {
        setError(String(cause));
      }
    },
    [duplicateParent, loadManager],
  );

  const loadReleases = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await invoke<GithubRelease[]>("github_list_releases", {
        owner: owner.trim(),
        repo: repo.trim(),
        token: token.trim() || null,
      });
      setReleases(list);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setLoading(false);
    }
  }, [owner, repo, token]);

  return (
    <div className="flex flex-col gap-4">
      <SectionHeader
        title="GitHub"
        description="Connect GitHub accounts to clone every repository into Documents/GitHub/<username>, pull updates, and submit pull requests. Tokens are stored in the operating system keychain, never in settings files."
      />

      <SettingRow
        title="GitHub accounts"
        description="Each account gets its own folder under Documents/GitHub named after its GitHub username. All repositories are cloned into that folder. Sign in with a GitHub OAuth app client ID, or paste a token with repo scope."
      >
        <div className="flex flex-col items-end gap-2">
          <div className="flex items-center gap-2">
            <Input
              type="password"
              value={accountToken}
              onChange={(event) => setAccountToken(event.target.value)}
              placeholder="ghp_... (repo scope)"
              className="h-8 w-[260px] font-mono text-[11px]"
              aria-label="GitHub account access token"
            />
            <Button
              size="sm"
              disabled={connecting || !accountToken.trim()}
              onClick={() => void connectAccount()}
            >
              {connecting ? "Connecting..." : "Connect account"}
            </Button>
          </div>
          <div className="flex items-center gap-2">
            <Input
              value={oauthClientId}
              onChange={(event) => setOauthClientId(event.target.value)}
              placeholder="OAuth app client ID (device sign-in)"
              className="h-8 w-[260px] font-mono text-[11px]"
              aria-label="GitHub OAuth client ID"
            />
            <Button
              size="sm"
              variant="secondary"
              disabled={connecting || !oauthClientId.trim() || deviceLogin !== null}
              onClick={() => void startDeviceLogin()}
            >
              {deviceLogin ? "Waiting for approval..." : "Sign in with GitHub"}
            </Button>
            {deviceLogin ? (
              <Button size="sm" variant="secondary" onClick={cancelDeviceLogin}>
                Cancel
              </Button>
            ) : null}
          </div>
          {deviceLogin ? (
            <div className="flex items-center gap-1 text-[11px] text-muted-foreground">
              <span>Enter code</span>
              <strong className="font-mono text-foreground">
                {deviceLogin.userCode}
              </strong>
              <span>at</span>
              <button
                type="button"
                className="text-primary underline"
                onClick={() => void openExternalUrl(deviceLogin.verificationUri)}
              >
                {deviceLogin.verificationUri}
              </button>
            </div>
          ) : null}
        </div>
      </SettingRow>

      {accounts.length > 0 ? (
        <div className="flex flex-col gap-2">
          {accounts.map((account) => (
            <div
              key={account.login}
              className="flex flex-col gap-2 rounded-lg border border-border/60 bg-card/60 p-2"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="min-w-0">
                  <div className="truncate font-mono text-[11px]">{account.login}</div>
                  <div className="truncate text-[10px] text-muted-foreground">
                    {account.folder} · {account.repoCount} tracked repositories
                  </div>
                </div>
                <div className="flex shrink-0 items-center gap-1">
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={loading}
                    onClick={() => void syncAccount(account.login)}
                  >
                    Clone / pull all
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => void showRepos(account.login)}
                  >
                    Repositories
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => void disconnect(account.login)}
                  >
                    Remove
                  </Button>
                </div>
              </div>
              {reposByAccount[account.login] && reposByAccount[account.login].length > 0 ? (
                <div className="flex max-h-48 flex-col gap-1 overflow-auto">
                  {reposByAccount[account.login].map((item) => (
                    <div
                      key={item.fullName}
                      className="flex items-center justify-between rounded px-2 py-1 text-[11px] hover:bg-accent"
                    >
                      <span className="truncate font-mono">
                        {item.name}
                        {item.private ? " · private" : ""}
                      </span>
                      <span className="shrink-0 text-muted-foreground">
                        {item.cloned ? "cloned" : "not cloned"}
                      </span>
                    </div>
                  ))}
                </div>
              ) : null}
            </div>
          ))}
        </div>
      ) : (
        <p className="text-[11px] text-muted-foreground">
          No GitHub accounts connected yet.
        </p>
      )}

      {identities.length > 0 ? (
        <div className="flex flex-col gap-2">
          <div className="text-[11px] font-medium">Tracked repositories</div>
          {identities.map((identity) => (
            <div
              key={identity.identity}
              className="flex flex-col gap-1 rounded-lg border border-border/60 bg-card/60 p-2"
            >
              <div className="font-mono text-[11px]">{identity.identity}</div>
              {identity.paths.map((copy) => (
                <div key={copy.path} className="flex flex-col gap-1">
                  <div className="flex items-center justify-between gap-2 text-[10.5px]">
                    <span className="truncate font-mono text-muted-foreground">
                      {copy.path} {copy.exists ? "" : "(missing)"}
                    </span>
                    <div className="flex shrink-0 items-center gap-1">
                      <Input
                        value={duplicateParent[copy.path] ?? ""}
                        onChange={(event) =>
                          setDuplicateParent((current) => ({
                            ...current,
                            [copy.path]: event.target.value,
                          }))
                        }
                        placeholder="Destination folder"
                        className="h-7 w-[180px] font-mono text-[10.5px]"
                        aria-label="Duplicate destination folder"
                      />
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void duplicateCopy(copy.path)}
                      >
                        Duplicate copy
                      </Button>
                    </div>
                  </div>
                  {conflicts[copy.path] ? (
                    <div className="flex flex-wrap items-center gap-2 rounded bg-amber-500/10 p-2 text-[10.5px]">
                      <span>{describeConflict(conflicts[copy.path])}</span>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void resolveConflict(copy.path, "keep_local")}
                      >
                        Keep local
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void resolveConflict(copy.path, "take_remote")}
                      >
                        Take GitHub version
                      </Button>
                    </div>
                  ) : null}
                </div>
              ))}
            </div>
          ))}
        </div>
      ) : null}

      <SettingRow
        title="Pull request token"
        description="Used for pull request creation and higher API rate limits. It needs repository read and write access for the target repository."
      >
        <div className="flex items-center gap-2">
          <Input
            type="password"
            value={token}
            onChange={(event) => setToken(event.target.value)}
            placeholder="ghp_..."
            className="h-8 w-[260px] font-mono text-[11px]"
            aria-label="GitHub access token"
          />
          <Button size="sm" disabled={false} onClick={() => void saveToken()}>
            Save token
          </Button>
        </div>
      </SettingRow>

      <SettingRow
        title="Releases"
        description="View published Tarex UI and development releases."
      >
        <div className="flex flex-wrap items-center gap-2">
          <Input
            value={owner}
            onChange={(event) => setOwner(event.target.value)}
            placeholder="owner"
            className="h-8 w-[120px] font-mono text-[11px]"
            aria-label="GitHub owner"
          />
          <span className="text-muted-foreground">/</span>
          <Input
            value={repo}
            onChange={(event) => setRepo(event.target.value)}
            placeholder="repo"
            className="h-8 w-[150px] font-mono text-[11px]"
            aria-label="GitHub repository"
          />
          <Button size="sm" variant="secondary" disabled={loading} onClick={() => void loadReleases()}>
            {loading ? "Loading..." : "Load releases"}
          </Button>
        </div>
      </SettingRow>

      {error ? (
        <p className="text-[11px] text-red-400">{error}</p>
      ) : null}

      {releases.length > 0 ? (
        <div className="flex max-h-64 flex-col gap-1 overflow-auto rounded-lg border border-border/60 bg-card/60 p-2">
          {releases.map((release) => (
            <a
              key={release.tagName}
              href={release.htmlUrl}
              target="_blank"
              rel="noreferrer"
              className="flex items-center justify-between rounded px-2 py-1 text-[11px] hover:bg-accent"
            >
              <span className="truncate font-mono">{release.tagName}</span>
              <span className="text-muted-foreground">
                {release.draft
                  ? "draft"
                  : release.prerelease
                    ? "pre-release"
                    : "stable"}
              </span>
            </a>
          ))}
        </div>
      ) : null}

      <p className="text-[10.5px] leading-relaxed text-muted-foreground">
        Tarex pulls tracked repositories when the app opens and when a
        repository folder opens. Pulls only fast-forward and never overwrite
        local changes; conflicting copies show a decision instead. Duplicating
        a repository copies it to a new folder and keeps the original in place.
      </p>
    </div>
  );
}
