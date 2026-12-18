import { beforeEach, describe, expect, it } from "vitest";
import {
  describeConflict,
  resetPullThrottle,
  shouldPullNow,
  summarizeSync,
} from "./index";

describe("summarizeSync", () => {
  it("summarizes counts", () => {
    expect(
      summarizeSync({
        account: "alice",
        cloned: ["a"],
        updated: ["b", "c"],
        upToDate: ["d"],
        conflicts: [],
        errors: [],
      }),
    ).toBe("1 cloned, 2 updated, 1 up to date");
  });

  it("includes conflicts and errors", () => {
    expect(
      summarizeSync({
        account: "alice",
        cloned: [],
        updated: [],
        upToDate: [],
        conflicts: [
          { repo: "alice/a", path: "/a", message: "blocked", localChanges: [] },
        ],
        errors: ["alice/b: failed"],
      }),
    ).toBe("0 cloned, 0 updated, 0 up to date, 1 conflict(s), 1 error(s)");
  });
});

describe("describeConflict", () => {
  it("lists local changes for a conflict", () => {
    const text = describeConflict({
      path: "/a",
      identity: "alice/a",
      pulled: false,
      updated: false,
      localChanges: ["M src/a.ts", "?? new.txt", "M b.ts", "M c.ts"],
      conflict: true,
      message: "Local changes block the update.",
    });
    expect(text).toContain("Local changes block the update.");
    expect(text).toContain("M src/a.ts");
    expect(text).toContain("and more");
  });

  it("returns the message when there is no conflict", () => {
    expect(
      describeConflict({
        path: "/a",
        identity: null,
        pulled: false,
        updated: false,
        localChanges: [],
        conflict: false,
        message: "Already up to date with GitHub.",
      }),
    ).toBe("Already up to date with GitHub.");
  });
});

describe("shouldPullNow", () => {
  beforeEach(() => resetPullThrottle());

  it("pulls once per repository folder per minute", () => {
    const now = 1_000_000;
    expect(shouldPullNow("/home/u/Documents/GitHub/alice/repo", now)).toBe(true);
    expect(
      shouldPullNow("/home/u/Documents/GitHub/alice/repo/src/module", now + 1000),
    ).toBe(false);
    expect(
      shouldPullNow("/home/u/Documents/GitHub/alice/other", now + 1000),
    ).toBe(true);
  });

  it("allows another pull after the throttle window", () => {
    const now = 2_000_000;
    expect(shouldPullNow("C:\\Users\\u\\Documents\\GitHub\\alice\\repo", now)).toBe(
      true,
    );
    expect(
      shouldPullNow("C:\\Users\\u\\Documents\\GitHub\\alice\\repo", now + 60_000),
    ).toBe(true);
  });
});
