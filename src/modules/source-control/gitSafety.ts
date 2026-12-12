/**
 * Remote Git operations touch the network and can publish local work. They are
 * the only Source Control actions that leave the machine, so the rules about
 * who may run them live here as pure functions. The panel and the hook both use
 * them, and the tests pin the boundary without a running app.
 */

export const GIT_REMOTE_ACTIONS = ["fetch", "pull", "push"] as const;

export type GitRemoteAction = (typeof GIT_REMOTE_ACTIONS)[number];

export type GitRemoteApproval = {
  action: GitRemoteAction;
  /** Repository root shown to the user; never used for a path check. */
  repoRoot: string;
  /** Configured upstream, for example `origin/main`. */
  upstream: string | null;
  /** Current branch, or null when the head is detached. */
  branch: string | null;
};

export type GitRemoteApprovalCopy = {
  title: string;
  description: string;
  confirmLabel: string;
};

export function isGitRemoteAction(value: unknown): value is GitRemoteAction {
  return (
    typeof value === "string" &&
    (GIT_REMOTE_ACTIONS as readonly string[]).includes(value)
  );
}

export function remoteActionLabel(action: GitRemoteAction): string {
  switch (action) {
    case "fetch":
      return "Fetch";
    case "pull":
      return "Pull";
    default:
      return "Push";
  }
}

/**
 * A background fetch needs an explicit opt-in because it is a network request
 * the user did not ask for at that moment. Nothing else may run automatically.
 */
export function automaticRemoteActionAllowed(
  action: GitRemoteAction,
  autoFetchEnabled: boolean,
): boolean {
  return action === "fetch" && autoFetchEnabled === true;
}

/**
 * A manual remote action always needs the user's confirmation, even when the
 * user turned the feature on. Turning Git on is not consent for every future
 * push, so this function takes no "enabled" input on purpose.
 */
export function requiresRemoteApproval(action: GitRemoteAction): boolean {
  return isGitRemoteAction(action);
}

export function remoteActionApprovalCopy(
  approval: GitRemoteApproval,
): GitRemoteApprovalCopy {
  const label = remoteActionLabel(approval.action);
  const target = approval.upstream ?? "the configured remote";
  const branch = approval.branch ?? "a detached HEAD";

  const description =
    approval.action === "push"
      ? `Send the commits on ${branch} to ${target}. This publishes your work to the remote repository.`
      : approval.action === "pull"
        ? `Fetch from ${target} and fast-forward ${branch}. Local commits are never rewritten.`
        : `Ask ${target} for new commits. No local files change.`;

  return {
    title: `${label} from the remote?`,
    description,
    confirmLabel: label,
  };
}

/** One audit line per remote action: what ran, where, and to which upstream. */
export function remoteActionAuditDetail(approval: GitRemoteApproval): string {
  const target = approval.upstream ?? "no-upstream";
  const branch = approval.branch ?? "detached";
  return `git ${approval.action} repo=${approval.repoRoot} branch=${branch} upstream=${target}`;
}
