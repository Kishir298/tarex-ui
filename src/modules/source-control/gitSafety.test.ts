import { describe, expect, it } from "vitest";
import {
  automaticRemoteActionAllowed,
  isGitRemoteAction,
  remoteActionApprovalCopy,
  remoteActionAuditDetail,
  remoteActionLabel,
  requiresRemoteApproval,
} from "./gitSafety";

describe("gitSafety", () => {
  it("recognises only the three remote actions", () => {
    expect(isGitRemoteAction("fetch")).toBe(true);
    expect(isGitRemoteAction("pull")).toBe(true);
    expect(isGitRemoteAction("push")).toBe(true);
    expect(isGitRemoteAction("stage")).toBe(false);
    expect(isGitRemoteAction("commit")).toBe(false);
    expect(isGitRemoteAction(null)).toBe(false);
    expect(isGitRemoteAction(undefined)).toBe(false);
  });

  it("labels each action", () => {
    expect(remoteActionLabel("fetch")).toBe("Fetch");
    expect(remoteActionLabel("pull")).toBe("Pull");
    expect(remoteActionLabel("push")).toBe("Push");
  });

  it("never allows a background fetch unless the user enabled it", () => {
    expect(automaticRemoteActionAllowed("fetch", false)).toBe(false);
    expect(automaticRemoteActionAllowed("fetch", true)).toBe(true);
  });

  it("never allows pull or push to run automatically", () => {
    expect(automaticRemoteActionAllowed("pull", true)).toBe(false);
    expect(automaticRemoteActionAllowed("push", true)).toBe(false);
  });

  it("requires approval for every remote action", () => {
    expect(requiresRemoteApproval("fetch")).toBe(true);
    expect(requiresRemoteApproval("pull")).toBe(true);
    expect(requiresRemoteApproval("push")).toBe(true);
  });

  it("names the branch and upstream in the confirmation", () => {
    const copy = remoteActionApprovalCopy({
      action: "push",
      repoRoot: "/work/tarex",
      upstream: "origin/main",
      branch: "main",
    });
    expect(copy.title).toBe("Push from the remote?");
    expect(copy.confirmLabel).toBe("Push");
    expect(copy.description).toContain("main");
    expect(copy.description).toContain("origin/main");
  });

  it("falls back to plain wording without upstream or branch", () => {
    const fetchCopy = remoteActionApprovalCopy({
      action: "fetch",
      repoRoot: "/work/tarex",
      upstream: null,
      branch: null,
    });
    expect(fetchCopy.description).toContain("the configured remote");

    const pullCopy = remoteActionApprovalCopy({
      action: "pull",
      repoRoot: "/work/tarex",
      upstream: null,
      branch: null,
    });
    expect(pullCopy.description).toContain("the configured remote");
    expect(pullCopy.description).toContain("detached HEAD");
  });

  it("records the action, repository and upstream in the audit line", () => {
    expect(
      remoteActionAuditDetail({
        action: "pull",
        repoRoot: "/work/tarex",
        upstream: "origin/main",
        branch: "main",
      }),
    ).toBe("git pull repo=/work/tarex branch=main upstream=origin/main");

    expect(
      remoteActionAuditDetail({
        action: "fetch",
        repoRoot: "/work/tarex",
        upstream: null,
        branch: null,
      }),
    ).toBe("git fetch repo=/work/tarex branch=detached upstream=no-upstream");
  });
});
