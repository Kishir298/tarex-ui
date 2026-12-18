import { describe, expect, it } from "vitest";
import {
  decodeSemanticTokens,
  editsForUri,
  foreignEditCount,
  formatSignatureHelp,
  hierarchyItems,
  normalizeLocations,
  semanticTokenClass,
  symbolItems,
} from "./extended";

describe("decodeSemanticTokens", () => {
  it("decodes delta-encoded tokens across lines", () => {
    // line 0 char 0 len 5 type 0; same line char 7 len 3 type 1; next line char 2 len 4 type 2
    const tokens = decodeSemanticTokens([0, 0, 5, 0, 0, 0, 7, 3, 1, 0, 1, 2, 4, 2, 0]);
    expect(tokens).toEqual([
      { line: 0, character: 0, length: 5, tokenType: 0, modifiers: 0 },
      { line: 0, character: 7, length: 3, tokenType: 1, modifiers: 0 },
      { line: 1, character: 2, length: 4, tokenType: 2, modifiers: 0 },
    ]);
  });

  it("ignores truncated and invalid entries", () => {
    expect(decodeSemanticTokens([0, 0, 0, 0, 0, 1])).toEqual([]);
    expect(decodeSemanticTokens([-1, 0, 2, 0, 0])).toEqual([]);
  });
});

describe("semanticTokenClass", () => {
  it("maps legend entries to safe classes", () => {
    expect(semanticTokenClass(0, ["keyword", "function"])).toBe(
      "cm-lsp-sem-keyword",
    );
    expect(semanticTokenClass(1, ["keyword", "function"])).toBe(
      "cm-lsp-sem-function",
    );
  });

  it("rejects unknown or unsafe token types", () => {
    expect(semanticTokenClass(5, ["keyword"])).toBeNull();
    expect(semanticTokenClass(0, ["bad name"])).toBeNull();
  });
});

describe("normalizeLocations", () => {
  it("handles Location and LocationLink shapes", () => {
    const pos = { line: 2, character: 1 };
    expect(
      normalizeLocations([
        { uri: "file:///a.ts", range: { start: pos, end: pos } },
        {
          targetUri: "file:///b.ts",
          targetRange: { start: { line: 5, character: 0 }, end: pos },
          targetSelectionRange: { start: { line: 4, character: 0 }, end: pos },
        },
      ]),
    ).toEqual([
      { uri: "file:///a.ts", range: { start: pos, end: pos } },
      {
        uri: "file:///b.ts",
        range: { start: { line: 4, character: 0 }, end: pos },
      },
    ]);
  });

  it("returns an empty list for null", () => {
    expect(normalizeLocations(null)).toEqual([]);
  });
});

describe("symbolItems", () => {
  it("flattens document symbols with nesting", () => {
    const items = symbolItems("file:///a.ts", [
      {
        name: "Greeter",
        detail: "class",
        selectionRange: { start: { line: 1, character: 0 }, end: { line: 1, character: 1 } },
        children: [
          {
            name: "greet",
            range: { start: { line: 3, character: 2 }, end: { line: 3, character: 8 } },
          },
        ],
      },
    ]);
    expect(items.map((item) => item.label)).toEqual(["Greeter class", "  greet"]);
    expect(items[1]).toMatchObject({ uri: "file:///a.ts", line: 3, character: 2 });
  });

  it("reads SymbolInformation shapes", () => {
    const items = symbolItems("file:///a.ts", [
      {
        name: "helper",
        location: {
          uri: "file:///b.ts",
          range: { start: { line: 9, character: 4 }, end: { line: 9, character: 5 } },
        },
      },
    ]);
    expect(items[0]).toMatchObject({ uri: "file:///b.ts", line: 9 });
  });
});

describe("hierarchyItems", () => {
  const parent = { name: "caller", uri: "file:///a.ts" };
  it("maps incoming calls from 'from'", () => {
    const items = hierarchyItems(parent, [
      {
        from: {
          name: "main",
          uri: "file:///b.ts",
          selectionRange: { start: { line: 1, character: 0 }, end: { line: 1, character: 1 } },
        },
      },
    ], "from", "file:///a.ts");
    expect(items).toEqual([
      { uri: "file:///b.ts", line: 1, character: 0, label: "main" },
    ]);
  });

  it("returns nothing without a parent", () => {
    expect(hierarchyItems(null, [], "to", "file:///a.ts")).toEqual([]);
  });
});

describe("workspace edit helpers", () => {
  const edit = {
    changes: {
      "file:///a.ts": [
        {
          range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
          newText: "b",
        },
      ],
      "file:///b.ts": [
        {
          range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } },
          newText: "c",
        },
      ],
    },
  };

  it("selects edits for the current document", () => {
    expect(editsForUri(edit, "file:///a.ts")).toHaveLength(1);
    expect(editsForUri(edit, "file:///missing.ts")).toEqual([]);
  });

  it("counts edits for other documents", () => {
    expect(foreignEditCount(edit, "file:///a.ts")).toBe(1);
    expect(foreignEditCount(null, "file:///a.ts")).toBe(0);
  });
});

describe("formatSignatureHelp", () => {
  it("formats the active signature and documentation", () => {
    const text = formatSignatureHelp({
      signatures: [
        { label: "fn greet(name: string): void", documentation: "Says hello" },
      ],
      activeSignature: 0,
    });
    expect(text).toBe("fn greet(name: string): void\nSays hello");
  });

  it("returns null when there is no signature", () => {
    expect(formatSignatureHelp(null)).toBeNull();
    expect(formatSignatureHelp({ signatures: [] })).toBeNull();
  });
});
