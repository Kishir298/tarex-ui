import { invoke } from "@tauri-apps/api/core";

export type AuditOutcome = "allowed" | "denied" | "attempted" | "failed";

/**
 * Security trail for decisions the renderer makes. It is best effort on
 * purpose: recording must never block or fail the action the user approved,
 * and the native side redacts credential-shaped values before writing.
 */
export function recordAudit(
  kind: string,
  outcome: AuditOutcome,
  detail: string,
): void {
  void invoke("audit_record", { kind, outcome, detail }).catch(() => {});
}

/** One line per approval decision, naming the tool and never its arguments. */
export function recordToolApproval(
  toolName: string,
  approved: boolean,
  approvalId: string,
): void {
  recordAudit(
    "tool-approval",
    approved ? "allowed" : "denied",
    `${toolName} approval=${approvalId}`,
  );
}
