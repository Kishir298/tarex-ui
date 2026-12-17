import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ToolContext } from "../tools/context";

const nativeMock = vi.hoisted(() => ({
  aiSessionCreate: vi.fn(async () => "session-1"),
  aiSetPlanMode: vi.fn(async (active: boolean) => active),
  aiPermissionCheck: vi.fn(),
  aiPermissionResolve: vi.fn(),
}));

vi.mock("./native", () => ({ native: nativeMock }));

import { resetAiSession } from "./agentSession";
import {
  clearPermissionState,
  gateTool,
  needsPermission,
  resolvePermission,
} from "./permission";

function ctx(): ToolContext {
  return {
    getCwd: () => "/workspace",
    getWorkspaceRoot: () => "/workspace",
    getTerminalContext: () => null,
    isActiveTerminalPrivate: () => false,
    injectIntoActivePty: () => false,
    openPreview: () => false,
    spawnAgent: () => null,
    readAgentOutput: () => null,
    readCache: new Map(),
    getSessionId: () => "chat-1",
  } as unknown as ToolContext;
}

beforeEach(() => {
  vi.clearAllMocks();
  resetAiSession();
  clearPermissionState();
  nativeMock.aiSessionCreate.mockResolvedValue("session-1");
  nativeMock.aiSetPlanMode.mockImplementation(async (active: boolean) => active);
});

describe("AI permission client", () => {
  it("auto-allows workspace operations without a dialog", async () => {
    nativeMock.aiPermissionCheck.mockResolvedValue({
      decision: "allow",
      reason: null,
      requestId: null,
    });
    const needs = await needsPermission(
      ctx(),
      "shell",
      { command: "mkdir src/test && touch src/test/a.ts" },
      "call-1",
    );
    expect(needs).toBe(false);
    const gate = await gateTool(
      ctx(),
      "shell",
      { command: "mkdir src/test && touch src/test/a.ts" },
      "call-1",
    );
    expect(gate).toEqual({
      ok: true,
      session: "session-1",
      approvalId: undefined,
    });
    expect(nativeMock.aiPermissionCheck).toHaveBeenCalledWith(
      expect.objectContaining({
        session: "session-1",
        tool: "shell",
        command: "mkdir src/test && touch src/test/a.ts",
        cwd: "/workspace",
      }),
    );
  });

  it("asks for external operations and requires the resolved grant before executing", async () => {
    nativeMock.aiPermissionCheck.mockResolvedValue({
      decision: "ask",
      reason: "path is outside the agent workspace",
      requestId: "perm-1",
    });
    nativeMock.aiPermissionResolve.mockResolvedValue({
      decision: "allow",
      approvalId: "grant-1",
      reason: null,
    });
    const payload = { command: "touch /tmp/outside.txt" };
    expect(
      await needsPermission(ctx(), "shell", payload, "call-2"),
    ).toBe(true);
    // Before the user answers, execute is blocked.
    const before = await gateTool(ctx(), "shell", payload, "call-2");
    expect(before.ok).toBe(false);
    expect(before.ok ? "" : before.error).toContain("permission required");

    expect(await resolvePermission("call-2", "allow_once")).toBe(true);
    expect(nativeMock.aiPermissionResolve).toHaveBeenCalledWith({
      session: "session-1",
      requestId: "perm-1",
      choice: "allow_once",
    });
    const after = await gateTool(ctx(), "shell", payload, "call-2");
    expect(after).toEqual({
      ok: true,
      session: "session-1",
      approvalId: "grant-1",
    });
  });

  it("persists Always Allow through the native choice", async () => {
    nativeMock.aiPermissionCheck.mockResolvedValue({
      decision: "ask",
      reason: "outside",
      requestId: "perm-2",
    });
    nativeMock.aiPermissionResolve.mockResolvedValue({
      decision: "allow",
      approvalId: "grant-2",
      reason: null,
    });
    await needsPermission(ctx(), "write_file", { path: "/tmp/a" }, "call-3");
    expect(await resolvePermission("call-3", "always_allow")).toBe(true);
    expect(nativeMock.aiPermissionResolve).toHaveBeenCalledWith({
      session: "session-1",
      requestId: "perm-2",
      choice: "always_allow",
    });
  });

  it("hard denials never show a dialog and never execute", async () => {
    nativeMock.aiPermissionCheck.mockResolvedValue({
      decision: "deny",
      reason: "recursive deletion of the filesystem root is not allowed",
      requestId: null,
    });
    const payload = { command: "rm -rf /" };
    expect(
      await needsPermission(ctx(), "shell", payload, "call-4"),
    ).toBe(false);
    const gate = await gateTool(ctx(), "shell", payload, "call-4");
    expect(gate.ok).toBe(false);
    expect(gate.ok ? "" : gate.error).toContain("recursive deletion");
    expect(nativeMock.aiPermissionResolve).not.toHaveBeenCalled();
  });

  it("a Deny choice rejects the operation", async () => {
    nativeMock.aiPermissionCheck.mockResolvedValue({
      decision: "ask",
      reason: "outside",
      requestId: "perm-3",
    });
    nativeMock.aiPermissionResolve.mockResolvedValue({
      decision: "deny",
      approvalId: null,
      reason: "denied by user",
    });
    await needsPermission(ctx(), "shell", { command: "touch ../x" }, "call-5");
    expect(await resolvePermission("call-5", "deny")).toBe(false);
    const gate = await gateTool(
      ctx(),
      "shell",
      { command: "touch ../x" },
      "call-5",
    );
    expect(gate.ok).toBe(false);
  });

  it("fails closed when the agent session cannot be created", async () => {
    nativeMock.aiSessionCreate.mockRejectedValue(new Error("ipc down"));
    const gate = await gateTool(
      ctx(),
      "shell",
      { command: "ls" },
      "call-6",
    );
    expect(gate.ok).toBe(false);
    expect(nativeMock.aiPermissionCheck).not.toHaveBeenCalled();
  });
});
