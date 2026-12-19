import { describe, expect, it } from "vitest";
import {
  applyTextEditsToText,
  breadcrumbTrail,
  decodeSemanticTokens,
  editsForUri,
  filterSymbols,
  flattenWorkspaceDiagnostics,
  foreignEditCount,
  formatSignatureHelp,
  hierarchyItems,
  linkedReplacementEdits,
  linkedSourceIndex,
  nextSelectionRange,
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

describe("filterSymbols", () => {
  const items = [
    { uri: "file:///a.ts", line: 0, character: 0, label: "renderApp" },
    { uri: "file:///b.ts", line: 2, character: 1, label: "parseConfig" },
  ];

  it("filters symbols by a case-insensitive label match", () => {
    expect(filterSymbols(items, "APP")).toEqual([items[0]]);
    expect(filterSymbols(items, "config")).toEqual([items[1]]);
  });

  it("returns every symbol for an empty query", () => {
    expect(filterSymbols(items, "   ")).toEqual(items);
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

describe("applyTextEditsToText", () => {
  it("applies multiple edits against original positions", () => {
    const content = "alpha\nbeta\ngamma";
    const next = applyTextEditsToText(content, [
      {
        range: { start: { line: 0, character: 0 }, end: { line: 0, character: 5 } },
        newText: "ALPHA",
      },
      {
        range: { start: { line: 2, character: 0 }, end: { line: 2, character: 5 } },
        newText: "GAMMA",
      },
    ]);
    expect(next).toBe("ALPHA\nbeta\nGAMMA");
  });

  it("keeps carriage returns out of edit offsets", () => {
    const next = applyTextEditsToText("one\r\ntwo\r\n", [
      {
        range: { start: { line: 1, character: 0 }, end: { line: 1, character: 3 } },
        newText: "TWO",
      },
    ]);
    expect(next).toBe("one\r\nTWO\r\n");
  });
});

describe("linked editing helpers", () => {
  it("identifies the edited linked range", () => {
    const ranges = [
      { from: 0, to: 3 },
      { from: 10, to: 13 },
    ];
    expect(linkedSourceIndex(ranges, 10, 11)).toBe(1);
    expect(linkedSourceIndex(ranges, 5, 6)).toBe(-1);
  });

  it("replaces every other linked range with the edited text", () => {
    const ranges = [
      { from: 0, to: 3 },
      { from: 10, to: 13 },
      { from: 20, to: 23 },
    ];
    expect(linkedReplacementEdits(ranges, 0, "foo")).toEqual([
      { from: 10, to: 13, insert: "foo" },
      { from: 20, to: 23, insert: "foo" },
    ]);
  });
});

describe("nextSelectionRange", () => {
  it("picks the smallest range that strictly contains the selection", () => {
    const chain = [
      { from: 10, to: 12 },
      { from: 5, to: 20 },
      { from: 0, to: 40 },
    ];
    expect(nextSelectionRange(chain, { from: 10, to: 12 })).toEqual({
      from: 5,
      to: 20,
    });
    expect(nextSelectionRange(chain, { from: 0, to: 40 })).toBeNull();
  });
});

describe("flattenWorkspaceDiagnostics", () => {
  it("flattens multi-file reports and ignores unchanged entries", () => {
    const items = flattenWorkspaceDiagnostics({
      items: [
        {
          uri: "file:///a.ts",
          kind: "full",
          items: [
            {
              range: {
                start: { line: 2, character: 1 },
                end: { line: 2, character: 4 },
              },
              message: "broken",
              severity: 1,
            },
          ],
        },
        { uri: "file:///b.ts", kind: "unchanged" },
      ],
    });
    expect(items).toEqual([
      {
        uri: "file:///a.ts",
        range: {
          start: { line: 2, character: 1 },
          end: { line: 2, character: 4 },
        },
        message: "broken",
        severity: 1,
      },
    ]);
    expect(flattenWorkspaceDiagnostics(null)).toEqual([]);
  });
});

describe("breadcrumbTrail", () => {
  const symbols = [
    {
      name: "Greeter",
      range: {
        start: { line: 0, character: 0 },
        end: { line: 9, character: 1 },
      },
      children: [
        {
          name: "greet",
          range: {
            start: { line: 3, character: 2 },
            end: { line: 6, character: 3 },
          },
        },
      ],
    },
  ];

  it("returns the symbol chain containing the line", () => {
    expect(breadcrumbTrail(symbols, 4)).toEqual(["Greeter", "greet"]);
    expect(breadcrumbTrail(symbols, 8)).toEqual(["Greeter"]);
    expect(breadcrumbTrail(symbols, 20)).toEqual([]);
  });
});
