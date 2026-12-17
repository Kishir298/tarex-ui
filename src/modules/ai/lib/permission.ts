import { native } from "./native";
import { ensureAiSession } from "./agentSession";
import type { ToolContext } from "../tools/context";

export type PermissionDecision = "allow" | "ask" | "deny";
export type PermissionChoice = "allow_once" | "always_allow" | "deny";

export type PermissionPayload = {
  command?: string;
  path?: string;
};

type Preflight = {
  session: string;
  decision: PermissionDecision;
  reason?: string;
  requestId?: string;
  approvalId?: string;
  resolved?: boolean;
};

const preflight = new Map<string, Preflight>();

export function agentWorkspaceRoot(ctx: ToolContext): string | null {
  return ctx.getWorkspaceRoot() ?? ctx.getCwd();
}

async function checkOnce(
  ctx: ToolContext,
  tool: string,
  payload: PermissionPayload,
  toolCallId: string | undefined,
): Promise<Preflight> {
  const session = await ensureAiSession(agentWorkspaceRoot(ctx));
  if (!session) {
    return { session: "", decision: "deny", reason: "agent session unavailable" };
  }
  try {
    const result = await native.aiPermissionCheck({
      session,
      tool,
      command: payload.command ?? null,
      path: payload.path ?? null,
      cwd: ctx.getCwd() ?? agentWorkspaceRoot(ctx),
    });
    const entry: Preflight = {
      session,
      decision: result.decision,
      reason: result.reason ?? undefined,
      requestId: result.requestId ?? undefined,
    };
    if (toolCallId) preflight.set(toolCallId, entry);
    return entry;
  } catch (error) {
    return {
      session,
      decision: "deny",
      reason: String(error),
    };
  }
}

/**
 * AI SDK `needsApproval` callback. Returns true only when the Rust permission
 * engine asks for user approval. Automatic allows and hard denials do not show
 * the confirmation card; hard denials fail inside `gateTool`.
 */
export async function needsPermission(
  ctx: ToolContext,
  tool: string,
  payload: PermissionPayload,
  toolCallId: string | undefined,
): Promise<boolean> {
  const entry = await checkOnce(ctx, tool, payload, toolCallId);
  return entry.decision === "ask";
}

export type ToolGate =
  | { ok: true; session: string; approvalId?: string }
  | { ok: false; error: string };

/**
 * Gate an executing tool on the permission preflight. An automatic allow
 * proceeds; an ask needs the approval grant minted by the confirmation card;
 * a deny or missing approval returns an error before any native mutation.
 */
export async function gateTool(
  ctx: ToolContext,
  tool: string,
  payload: PermissionPayload,
  toolCallId: string | undefined,
): Promise<ToolGate> {
  let entry = toolCallId ? preflight.get(toolCallId) : undefined;
  if (!entry) {
    entry = await checkOnce(ctx, tool, payload, toolCallId);
  }
  if (entry.decision === "allow") {
    if (!entry.session) return { ok: false, error: "agent session unavailable" };
    return { ok: true, session: entry.session, approvalId: entry.approvalId };
  }
  if (entry.decision === "deny") {
    return { ok: false, error: entry.reason ?? "operation denied by policy" };
  }
  if (!entry.approvalId) {
    return {
      ok: false,
      error: entry.reason
        ? `permission required: ${entry.reason}`
        : "permission required",
    };
  }
  return { ok: true, session: entry.session, approvalId: entry.approvalId };
}

/** Resolves an approval card choice in Rust and stores the grant for execute. */
export async function resolvePermission(
  toolCallId: string | undefined,
  choice: PermissionChoice,
): Promise<boolean> {
  const entry = toolCallId ? preflight.get(toolCallId) : undefined;
  if (!entry?.session || !entry.requestId) {
    return false;
  }
  if (entry.resolved) return choice !== "deny";
  try {
    const result = await native.aiPermissionResolve({
      session: entry.session,
      requestId: entry.requestId,
      choice,
    });
    entry.resolved = true;
    if (result.decision === "allow" && result.approvalId) {
      entry.approvalId = result.approvalId;
      return true;
    }
    return false;
  } catch {
    entry.resolved = true;
    return false;
  }
}

export function pendingPermissionReason(
  toolCallId: string | undefined,
): string | undefined {
  return toolCallId ? preflight.get(toolCallId)?.reason : undefined;
}

export function clearPermissionState(): void {
  preflight.clear();
}
