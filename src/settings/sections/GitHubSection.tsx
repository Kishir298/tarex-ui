import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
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
        description="Connect Tarex UI to GitHub for releases and pull requests. The token is stored in the operating system keychain, never in settings files."
      />

      <SettingRow
        title="Access token"
        description="Required for pull request creation and higher API rate limits. It needs repository read and write access for the target repository."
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
        The Developer menu creates a temporary codespace copy of the source
        tree in a separate window titled "Tarex-UI (Developer)". Submit a pull
        request from that window after entering a title and description. The
        command-line development release tool remains available with
        pnpm release:dev.
      </p>
    </div>
  );
}
