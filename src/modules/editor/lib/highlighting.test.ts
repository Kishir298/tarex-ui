import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { classHighlighter, highlightTree } from "@lezer/highlight";
import { describe, expect, it } from "vitest";
import { resolveLanguage } from "./languageResolver";

/**
 * Locks grammar highlighting for the languages the product promises. Each case
 * parses real source, then asserts the token classes the editor theme paints.
 * A language that silently stops producing tokens fails here instead of
 * shipping an editor that renders plain text.
 */
const CASES: {
  file: string;
  code: string;
  tokens: string[];
}[] = [
  {
    file: "app.ts",
    code: "export const answer: number = 42; // note\nfunction run() { return answer; }",
    tokens: ["tok-keyword", "tok-number", "tok-comment"],
  },
  {
    file: "app.js",
    code: "const value = 1;\nlet text = 'hello';\n// note",
    tokens: ["tok-keyword", "tok-string", "tok-comment"],
  },
  {
    file: "main.py",
    code: "def run(count: int) -> str:\n    # note\n    return 'value'",
    tokens: ["tok-keyword", "tok-string", "tok-comment"],
  },
  {
    file: "main.rs",
    code: "fn main() {\n    // note\n    let x: u32 = 42;\n}",
    tokens: ["tok-keyword", "tok-number", "tok-comment"],
  },
  {
    file: "main.c",
    code: "#include <stdio.h>\nint main(void) {\n  /* note */\n  int x = 42;\n  return x;\n}",
    tokens: ["tok-keyword", "tok-number", "tok-comment"],
  },
  {
    file: "main.cpp",
    code: "class Widget {\npublic:\n  // note\n  int size = 42;\n};",
    tokens: ["tok-keyword", "tok-number", "tok-comment"],
  },
  {
    file: "index.html",
    code: '<section class="panel">\n  <!-- note -->\n  <span>text</span>\n</section>',
    tokens: ["tok-typeName", "tok-propertyName", "tok-string", "tok-comment"],
  },
  {
    file: "styles.css",
    code: ".panel {\n  /* note */\n  color: red;\n}",
    tokens: ["tok-className", "tok-propertyName", "tok-comment"],
  },
  {
    file: "data.json",
    code: '{\n  "name": "tarex",\n  "count": 42\n}',
    tokens: ["tok-propertyName", "tok-string", "tok-number"],
  },
  {
    file: "README.md",
    code: "# Title\n\n- item one\n- item two\n",
    tokens: ["tok-heading", "tok-meta"],
  },
  {
    file: "config.yaml",
    code: "name: tarex\ncount: 42\n# note\n",
    tokens: ["tok-atom", "tok-number", "tok-comment"],
  },
];

async function tokensFor(file: string, code: string): Promise<Set<string>> {
  const language = await resolveLanguage(file);
  if (!language) throw new Error(`${file} resolved to no language`);
  const state = EditorState.create({ doc: code, extensions: [language.ext] });
  const tree = ensureSyntaxTree(state, state.doc.length, 5000);
  if (!tree) throw new Error(`${file} did not parse`);
  const found = new Set<string>();
  highlightTree(tree, classHighlighter, (_from, _to, classes) => {
    for (const name of classes.split(" ")) if (name) found.add(name);
  });
  return found;
}

describe("editor syntax highlighting", () => {
  for (const { file, code, tokens } of CASES) {
    it(`emits token classes for ${file}`, async () => {
      const found = await tokensFor(file, code);
      expect(found.size).toBeGreaterThan(0);
      for (const token of tokens) {
        expect(found, `${file} should produce ${token}`).toContain(token);
      }
    });
  }

  it("keeps unknown extensions unhighlighted instead of guessing", async () => {
    expect(await resolveLanguage("archive.unknownext")).toBeNull();
  });

  it("caches a resolved language so switching back is synchronous", async () => {
    const first = await resolveLanguage("cached.ts");
    const second = await resolveLanguage("cached.ts");
    expect(first).not.toBeNull();
    expect(second).toBe(first);
  });
});
