import { native } from "./native";
import { usePlanStore } from "../store/planStore";

/**
 * Agent session tokens, one per immutable workspace root.
 *
 * Rust binds each token to the canonical directory the session was launched
 * in and returns the same permission decision to every tool call. Creating
 * the token also pushes the renderer's plan-mode flag across, which heals the
 * one desync a webview reload can leave behind (Rust outlives the renderer).
 */
const tokens = new Map<string, Promise<string | null>>();

function scopeKey(workspaceRoot: string | null | undefined): string {
  const trimmed = (workspaceRoot ?? "").trim();
  if (!trimmed) return "";
  return trimmed.replace(/[\\/]+$/, "") || trimmed;
}

export function ensureAiSession(
  workspaceRoot?: string | null,
): Promise<string | null> {
  const key = scopeKey(workspaceRoot);
  let inflight = tokens.get(key);
  if (!inflight) {
    inflight = native
      .aiSessionCreate(workspaceRoot?.trim() || null)
      .then((issued) => {
        return syncPlanMode(issued);
      })
      .catch(() => {
        tokens.delete(key);
        return null;
      });
    tokens.set(key, inflight);
  }
  return inflight;
}

async function syncPlanMode(session: string): Promise<string> {
  try {
    await native.aiSetPlanMode(usePlanStore.getState().active);
  } catch {
    // A failed sync leaves Rust's flag stale, which can only ever refuse the
    // next write (fail closed). Toggling plan mode retries the push.
  }
  return session;
}

/** Test hook — drops every cached token so the next call mints a new one. */
export function resetAiSession(): void {
  tokens.clear();
}
