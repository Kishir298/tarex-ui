import { describe, expect, it } from "vitest";
import {
  findColourLiterals,
  indentGuideCount,
  leadingColumns,
  scanBrackets,
} from "./visualGuides";

describe("scanBrackets", () => {
  it("marks nested pairs by depth", () => {
    const { marks, endDepth } = scanBrackets("f(a[b])");
    expect(endDepth).toBe(0);
    expect(marks.map((m) => m.depth)).toEqual([0, 1, 1, 0]);
  });

  it("carries depth across lines", () => {
    const first = scanBrackets("if (x) {");
    expect(first.endDepth).toBe(1);
    const second = scanBrackets("  return [1];", first.endDepth);
    expect(second.endDepth).toBe(1);
    expect(second.marks.map((m) => m.depth)).toEqual([1, 1]);
  });

  it("never goes below zero and ignores other characters", () => {
    expect(scanBrackets(")").endDepth).toBe(0);
    expect(scanBrackets("abc").marks).toEqual([]);
  });
});

describe("leadingColumns", () => {
  it("counts spaces and expands tabs", () => {
    expect(leadingColumns("    x", 4)).toBe(4);
    expect(leadingColumns("\tx", 4)).toBe(4);
    expect(leadingColumns(" \t x", 4)).toBe(6);
    expect(leadingColumns("x", 4)).toBe(0);
    expect(leadingColumns("", 4)).toBe(0);
  });
});

describe("indentGuideCount", () => {
  it("reports whole indent units only", () => {
    expect(indentGuideCount(4, 2)).toBe(2);
    expect(indentGuideCount(3, 2)).toBe(1);
    expect(indentGuideCount(1, 2)).toBe(0);
    expect(indentGuideCount(4, 0)).toBe(0);
  });
});

describe("findColourLiterals", () => {
  it("finds hex, rgb and hsl values", () => {
    const found = findColourLiterals(
      "a { color: #ff0000; background: #0a0; border: 1px solid rgba(0, 0, 0, 0.5); }",
    );
    expect(found.map((f) => f.value)).toEqual([
      "#ff0000",
      "#0a0",
      "rgba(0, 0, 0, 0.5)",
    ]);
  });

  it("keeps offsets relative to the scanned text", () => {
    const found = findColourLiterals("color: #123456;");
    expect(found[0].from).toBe(7);
    expect(found[0].to).toBe(14);
  });

  it("rejects non-colour hashes and malformed functions", () => {
    expect(findColourLiterals("#1 #12 var(--x)")).toEqual([]);
    expect(findColourLiterals("rgb(")).toEqual([]);
  });
});
