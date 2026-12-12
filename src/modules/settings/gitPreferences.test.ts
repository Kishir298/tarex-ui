import { describe, expect, it } from "vitest";
import { coerceGitIntegration, DEFAULT_PREFERENCES } from "./store";

describe("Git preferences", () => {
  it("starts with Git integration off", () => {
    expect(DEFAULT_PREFERENCES.gitIntegration).toBe(false);
    expect(DEFAULT_PREFERENCES.gitAutoFetch).toBe(false);
  });

  it("turns on only for an explicit true", () => {
    expect(coerceGitIntegration(true)).toBe(true);
    expect(coerceGitIntegration(false)).toBe(false);
    expect(coerceGitIntegration("true")).toBe(false);
    expect(coerceGitIntegration(1)).toBe(false);
    expect(coerceGitIntegration(null)).toBe(false);
    expect(coerceGitIntegration(undefined)).toBe(false);
  });
});
