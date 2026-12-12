import { describe, expect, it } from "vitest";
import {
  compareVersions,
  isStableVersion,
  NO_REMINDER,
  parseReminder,
  postpone,
  POSTPONE_MS,
  shouldOfferUpdate,
  skip,
} from "./updatePolicy";

describe("compareVersions", () => {
  it("orders numeric segments", () => {
    expect(compareVersions("0.1.12", "0.1.13")).toBeLessThan(0);
    expect(compareVersions("1.0.0", "0.9.9")).toBeGreaterThan(0);
    expect(compareVersions("1.2.3", "1.2.3")).toBe(0);
  });

  it("accepts a v prefix and short versions", () => {
    expect(compareVersions("v1.2", "1.2.0")).toBe(0);
    expect(compareVersions("v1.2", "1.2.1")).toBeLessThan(0);
  });

  it("treats unparsable versions as equal", () => {
    expect(compareVersions("nightly", "1.2.3")).toBe(0);
    expect(compareVersions("", "1.2.3")).toBe(0);
  });
});

describe("isStableVersion", () => {
  it("accepts stable versions", () => {
    expect(isStableVersion("0.1.12")).toBe(true);
    expect(isStableVersion("v1.0")).toBe(true);
  });

  it("rejects pre-releases and build metadata suffixes", () => {
    expect(isStableVersion("0.2.0-beta.1")).toBe(false);
    expect(isStableVersion("1.0.0-rc.1")).toBe(false);
  });

  it("rejects malformed versions", () => {
    expect(isStableVersion("latest")).toBe(false);
    expect(isStableVersion("1.x.0")).toBe(false);
  });
});

describe("shouldOfferUpdate", () => {
  const now = 1_800_000_000_000;
  const base = {
    installedVersion: "0.1.12",
    candidateVersion: "0.1.13",
    reminder: NO_REMINDER,
    now,
  };

  it("offers a newer stable release", () => {
    expect(shouldOfferUpdate(base)).toBe(true);
  });

  it("does not offer the installed version or an older one", () => {
    expect(shouldOfferUpdate({ ...base, candidateVersion: "0.1.12" })).toBe(
      false,
    );
    expect(shouldOfferUpdate({ ...base, candidateVersion: "0.1.11" })).toBe(
      false,
    );
  });

  it("does not offer a pre-release", () => {
    expect(
      shouldOfferUpdate({ ...base, candidateVersion: "0.1.13-beta.1" }),
    ).toBe(false);
  });

  it("does not offer a release to an unstable install", () => {
    expect(
      shouldOfferUpdate({ ...base, installedVersion: "0.1.12-dev.1" }),
    ).toBe(false);
  });

  it("honours a skipped version", () => {
    expect(
      shouldOfferUpdate({ ...base, reminder: skip("0.1.13") }),
    ).toBe(false);
    expect(
      shouldOfferUpdate({ ...base, reminder: skip("0.1.10") }),
    ).toBe(true);
  });

  it("honours the postpone window", () => {
    const reminder = postpone(now);
    expect(shouldOfferUpdate({ ...base, reminder })).toBe(false);
    expect(
      shouldOfferUpdate({ ...base, reminder, now: now + POSTPONE_MS }),
    ).toBe(true);
  });
});

describe("parseReminder", () => {
  it("returns the empty reminder for missing or broken storage", () => {
    expect(parseReminder(null)).toEqual(NO_REMINDER);
    expect(parseReminder("not json")).toEqual(NO_REMINDER);
    expect(parseReminder("null")).toEqual(NO_REMINDER);
    expect(parseReminder('{"skippedVersion":42}')).toEqual(NO_REMINDER);
  });

  it("round-trips a written reminder", () => {
    const reminder = skip("0.1.13");
    expect(parseReminder(JSON.stringify(reminder))).toEqual(reminder);
  });
});
