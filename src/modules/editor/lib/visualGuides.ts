import { getIndentUnit, language, syntaxTree } from "@codemirror/language";
import {
  type EditorState,
  type Extension,
  RangeSetBuilder,
} from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";

export type BracketMark = { pos: number; depth: number };

// Pure: bracket depth per character. Opening brackets take the current depth,
// closing brackets are marked with the depth they close.
export function scanBrackets(
  text: string,
  startDepth = 0,
): { marks: BracketMark[]; endDepth: number } {
  let depth = Math.max(0, startDepth);
  const marks: BracketMark[] = [];
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === "(" || ch === "[" || ch === "{") {
      marks.push({ pos: i, depth });
      depth++;
    } else if (ch === ")" || ch === "]" || ch === "}") {
      depth = Math.max(0, depth - 1);
      marks.push({ pos: i, depth });
    }
  }
  return { marks, endDepth: depth };
}

export function leadingColumns(text: string, tabSize: number): number {
  let columns = 0;
  for (const ch of text) {
    if (ch === " ") columns++;
    else if (ch === "\t") columns += tabSize;
    else break;
  }
  return columns;
}

export function indentGuideCount(columns: number, unit: number): number {
  if (unit <= 0) return 0;
  return Math.floor(columns / unit);
}

export type ColourLiteral = { from: number; to: number; value: string };

const COLOUR_PATTERN =
  /(#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?)\([^()\n]{1,40}\))/gi;

export function findColourLiterals(text: string): ColourLiteral[] {
  const out: ColourLiteral[] = [];
  for (const match of text.matchAll(COLOUR_PATTERN)) {
    const value = match[0];
    if (!isRenderableColour(value)) continue;
    const from = match.index ?? 0;
    out.push({ from, to: from + value.length, value });
  }
  return out;
}

function isRenderableColour(value: string): boolean {
  const lower = value.toLowerCase();
  if (lower.startsWith("#")) {
    return [4, 5, 7, 9].includes(lower.length);
  }
  return /^(rgba?|hsla?)\(\s*[\d.%\s,/a-z-]+\)$/i.test(lower);
}

const OPAQUE_NODE = /comment|string|template|regexp|character|regex/i;

function inOpaqueNode(state: EditorState, pos: number): boolean {
  let node = syntaxTree(state).resolveInner(pos, 1);
  while (node) {
    if (OPAQUE_NODE.test(node.name)) return true;
    if (!node.parent) return false;
    node = node.parent;
  }
  return false;
}

function colourSwatchLanguages(state: EditorState): boolean {
  const name = state.facet(language)?.name ?? "";
  return /css|html|vue|svelte|scss|sass|less|stylus/i.test(name);
}

const guideColours = new Map<number, Decoration>();
function indentGuideDecoration(unit: number, count: number): Decoration {
  const key = unit * 1000 + count;
  const cached = guideColours.get(key);
  if (cached) return cached;
  const deco = Decoration.line({
    attributes: {
      class: "cm-tarex-indent-guides",
      style: `background-image: repeating-linear-gradient(to right, transparent 0 calc(${unit}ch - 1px), var(--tarex-indent-guide) calc(${unit}ch - 1px) ${unit}ch); background-size: ${count * unit}ch 100%;`,
    },
  });
  guideColours.set(key, deco);
  return deco;
}

function visibleLines(view: EditorView): Array<{ from: number; text: string }> {
  const lines: Array<{ from: number; text: string }> = [];
  let last = -1;
  for (const { from, to } of view.visibleRanges) {
    for (let pos = from; pos <= to; ) {
      const line = view.state.doc.lineAt(pos);
      if (pos === to && line.from > to) break;
      if (line.from > last && line.from <= to) {
        lines.push({ from: line.from, text: line.text });
        last = line.from;
      }
      pos = line.to + 1;
    }
  }
  return lines;
}

function buildIndentGuides(view: EditorView) {
  const builder = new RangeSetBuilder<Decoration>();
  const unit = getIndentUnit(view.state);
  const tabSize = view.state.tabSize;
  for (const line of visibleLines(view)) {
    if (!line.text.trim()) continue;
    const count = indentGuideCount(leadingColumns(line.text, tabSize), unit);
    if (count > 0)
      builder.add(line.from, line.from, indentGuideDecoration(unit, count));
  }
  return builder.finish();
}

const indentGuidesPlugin = ViewPlugin.fromClass(
  class {
    decorations: ReturnType<typeof buildIndentGuides>;
    constructor(view: EditorView) {
      this.decorations = buildIndentGuides(view);
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        update.geometryChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)
      ) {
        this.decorations = buildIndentGuides(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

function bracketColourClass(depth: number): string {
  return `cm-tarex-bracket-${depth % 4}`;
}

function buildBracketColours(view: EditorView) {
  const builder = new RangeSetBuilder<Decoration>();
  const state = view.state;
  let depth = 0;
  let budget = 2000;
  for (const line of visibleLines(view)) {
    const scan = scanBrackets(line.text, depth);
    depth = scan.endDepth;
    for (const mark of scan.marks) {
      if (budget-- <= 0) return builder.finish();
      const at = line.from + mark.pos;
      if (inOpaqueNode(state, at)) continue;
      builder.add(
        at,
        at + 1,
        Decoration.mark({ class: bracketColourClass(mark.depth) }),
      );
    }
  }
  return builder.finish();
}

const bracketColourPlugin = ViewPlugin.fromClass(
  class {
    decorations: ReturnType<typeof buildBracketColours>;
    constructor(view: EditorView) {
      this.decorations = buildBracketColours(view);
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)
      ) {
        this.decorations = buildBracketColours(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

class ColourSwatch extends WidgetType {
  constructor(readonly value: string) {
    super();
  }
  eq(other: ColourSwatch): boolean {
    return other.value === this.value;
  }
  toDOM(): HTMLElement {
    const swatch = document.createElement("span");
    swatch.className = "cm-tarex-colour-swatch";
    swatch.style.backgroundColor = this.value;
    swatch.setAttribute("aria-hidden", "true");
    return swatch;
  }
  ignoreEvent(): boolean {
    return true;
  }
}

function buildColourSwatches(view: EditorView) {
  const builder = new RangeSetBuilder<Decoration>();
  if (!colourSwatchLanguages(view.state)) return builder.finish();
  let budget = 300;
  for (const line of visibleLines(view)) {
    for (const literal of findColourLiterals(line.text)) {
      if (budget-- <= 0) return builder.finish();
      if (inOpaqueNode(view.state, line.from + literal.from)) continue;
      builder.add(
        line.from + literal.from,
        line.from + literal.from,
        Decoration.widget({ widget: new ColourSwatch(literal.value), side: -1 }),
      );
    }
  }
  return builder.finish();
}

const colourSwatchPlugin = ViewPlugin.fromClass(
  class {
    decorations: ReturnType<typeof buildColourSwatches>;
    constructor(view: EditorView) {
      this.decorations = buildColourSwatches(view);
    }
    update(update: ViewUpdate) {
      if (
        update.docChanged ||
        update.viewportChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state)
      ) {
        this.decorations = buildColourSwatches(update.view);
      }
    }
  },
  { decorations: (plugin) => plugin.decorations },
);

const visualGuidesTheme = EditorView.baseTheme({
  ".cm-tarex-bracket-0": { color: "var(--tarex-bracket-0)" },
  ".cm-tarex-bracket-1": { color: "var(--tarex-bracket-1)" },
  ".cm-tarex-bracket-2": { color: "var(--tarex-bracket-2)" },
  ".cm-tarex-bracket-3": { color: "var(--tarex-bracket-3)" },
  ".cm-tarex-colour-swatch": {
    display: "inline-block",
    width: "0.8em",
    height: "0.8em",
    marginRight: "0.35em",
    borderRadius: "2px",
    border:
      "1px solid color-mix(in srgb, var(--foreground) 25%, transparent)",
    verticalAlign: "text-bottom",
  },
});

export const visualGuides: Extension = [
  visualGuidesTheme,
  indentGuidesPlugin,
  bracketColourPlugin,
  colourSwatchPlugin,
];
