import { describe, expect, it } from "vitest";
import type { GitChangedFile, GitStatusSnapshot } from "@/modules/ai/lib/native";
import {
  bubbleUpDirectoryStatuses,
  buildGitStatusMap,
  lookupGitStatus,
  repoRelativePath,
  statusCodeForFile,
} from "./gitStatusUtils";

function file(overrides: Partial<GitChangedFile>): GitChangedFile {
  return {
    path: "a.ts",
    originalPath: null,
    indexStatus: " ",
    worktreeStatus: " ",
    staged: false,
    unstaged: false,
    untracked: false,
    statusLabel: "",
    ...overrides,
  };
}

function snapshot(changedFiles: GitChangedFile[]): GitStatusSnapshot {
  return {
    repoRoot: "/repo",
    branch: "main",
    upstream: null,
    ahead: 0,
    behind: 0,
    isDetached: false,
    truncated: false,
    changedFiles,
  };
}

describe("statusCodeForFile", () => {
  it("maps untracked", () => {
    expect(statusCodeForFile(file({ untracked: true }))).toBe("U");
    expect(statusCodeForFile(file({ worktreeStatus: "U" }))).toBe("U");
  });

  it("prefers worktree status when unstaged, index when staged", () => {
    expect(
      statusCodeForFile(file({ unstaged: true, worktreeStatus: "M" })),
    ).toBe("M");
    expect(statusCodeForFile(file({ staged: true, indexStatus: "A" }))).toBe(
      "A",
    );
  });

  it("normalizes rename/copy to R", () => {
    expect(statusCodeForFile(file({ staged: true, indexStatus: "R" }))).toBe(
      "R",
    );
    expect(statusCodeForFile(file({ staged: true, indexStatus: "C" }))).toBe(
      "R",
    );
  });
});

describe("buildGitStatusMap", () => {
  it("keys by normalized repo-relative path", () => {
    const map = buildGitStatusMap(
      snapshot([
        file({ path: "src/a.ts", unstaged: true, worktreeStatus: "M" }),
        file({ path: "b.ts", untracked: true }),
      ]),
    );
    expect(map.get("src/a.ts")).toBe("M");
    expect(map.get("b.ts")).toBe("U");
  });
});

describe("repoRelativePath", () => {
  it("returns relative path for files under the root", () => {
    expect(repoRelativePath("/repo/src/a.ts", ["/repo"])).toBe("src/a.ts");
  });

  it("returns empty string for the root itself", () => {
    expect(repoRelativePath("/repo", ["/repo"])).toBe("");
  });

  it("returns null when outside every root", () => {
    expect(repoRelativePath("/other/a.ts", ["/repo"])).toBeNull();
  });

  it("normalizes backslashes and trailing slashes", () => {
    expect(repoRelativePath("C:\\repo\\src\\a.ts", ["C:/repo/"])).toBe(
      "src/a.ts",
    );
  });

  it("matches through a symlinked alias root", () => {
    expect(
      repoRelativePath("/tmp/proj/a.ts", ["/private/tmp/proj", "/tmp/proj"]),
    ).toBe("a.ts");
  });
});

describe("lookupGitStatus", () => {
  const map = buildGitStatusMap(
    snapshot([file({ path: "src/a.ts", unstaged: true, worktreeStatus: "M" })]),
  );

  it("resolves an absolute path against the repo root", () => {
    expect(lookupGitStatus(map, "/repo", "/repo/src/a.ts")).toBe("M");
  });

  it("returns null for unchanged and out-of-repo paths", () => {
    expect(lookupGitStatus(map, "/repo", "/repo/src/b.ts")).toBeNull();
    expect(lookupGitStatus(map, "/repo", "/elsewhere/a.ts")).toBeNull();
  });

  it("returns null in a folder that is not a git repository", () => {
    expect(lookupGitStatus(new Map(), "/repo", "/repo/a.ts")).toBeNull();
  });

  it("never decorates ignored files, which git status does not report", () => {
    const withIgnored = buildGitStatusMap(
      snapshot([file({ path: "src/a.ts", unstaged: true, worktreeStatus: "M" })]),
    );
    expect(lookupGitStatus(withIgnored, "/repo", "/repo/node_modules/x.js")).toBe(
      null,
    );
    expect(lookupGitStatus(withIgnored, "/repo", "/repo/.env")).toBeNull();
  });

  it("keeps staged and unstaged files apart by code", () => {
    const mixed = buildGitStatusMap(
      snapshot([
        file({ path: "staged.ts", staged: true, indexStatus: "A" }),
        file({ path: "unstaged.ts", unstaged: true, worktreeStatus: "M" }),
        file({ path: "removed.ts", unstaged: true, worktreeStatus: "D" }),
      ]),
    );
    expect(mixed.get("staged.ts")).toBe("A");
    expect(mixed.get("unstaged.ts")).toBe("M");
    expect(mixed.get("removed.ts")).toBe("D");
  });

  it("resolves through a symlinked alias root", () => {
    expect(
      lookupGitStatus(map, "/private/repo", "/repo/src/a.ts", ["/repo"]),
    ).toBe("M");
  });
});

describe("bubbleUpDirectoryStatuses", () => {
  it("marks every ancestor folder of a changed file", () => {
    const map = buildGitStatusMap(
      snapshot([file({ path: "src/app/a.ts", unstaged: true, worktreeStatus: "M" })]),
    );
    bubbleUpDirectoryStatuses(map);
    expect(map.get("src")).toBe("M");
    expect(map.get("src/app")).toBe("M");
  });

  it("keeps the highest-priority status for a shared folder", () => {
    const map = buildGitStatusMap(
      snapshot([
        file({ path: "pkg/deleted.ts", unstaged: true, worktreeStatus: "D" }),
        file({ path: "pkg/modified.ts", unstaged: true, worktreeStatus: "M" }),
      ]),
    );
    bubbleUpDirectoryStatuses(map);
    expect(map.get("pkg")).toBe("M");
  });

  it("leaves the repo root itself undecorated", () => {
    const map = buildGitStatusMap(
      snapshot([file({ path: "a.ts", untracked: true })]),
    );
    bubbleUpDirectoryStatuses(map);
    expect(map.has("")).toBe(false);
  });
});
