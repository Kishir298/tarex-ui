import { currentWorkspaceEnv } from "@/modules/workspace";
import { foldService } from "@codemirror/language";
import { forEachDiagnostic } from "@codemirror/lint";
import {
  Annotation,
  type Extension,
  Prec,
  RangeSetBuilder,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { useBreadcrumbStore } from "./breadcrumbStore";
import type { TarexLspClient } from "./client";
import {
  type LocationItem,
  locationsPanel,
  openLocationsPanel,
} from "./locationsPanel";
import { fileUriToPath } from "./uri";

type LspPos = { line: number; character: number };
type LspRange = { start: LspPos; end: LspPos };

export type SemanticToken = {
  line: number;
  character: number;
  length: number;
  tokenType: number;
  modifiers: number;
};

/** Decodes LSP semantic token data (delta encoded 5-tuples). Pure. */
export function decodeSemanticTokens(data: readonly number[]): SemanticToken[] {
  const out: SemanticToken[] = [];
  let line = 0;
  let character = 0;
  for (let i = 0; i + 4 < data.length; i += 5) {
    const deltaLine = data[i];
    const deltaChar = data[i + 1];
    const length = data[i + 2];
    const tokenType = data[i + 3];
    const modifiers = data[i + 4];
    if (deltaLine < 0 || deltaChar < 0 || length <= 0) continue;
    line += deltaLine;
    character = deltaLine === 0 ? character + deltaChar : deltaChar;
    out.push({ line, character, length, tokenType, modifiers });
  }
  return out;
}

const SAFE_TOKEN_TYPE = /^[a-z0-9-]+$/i;

/** Maps a server token type index to a stable CSS class. Pure. */
export function semanticTokenClass(
  tokenType: number,
  legend: readonly string[],
): string | null {
  const name = legend[tokenType];
  if (!name) return null;
  const normalized = name.toLowerCase();
  if (!SAFE_TOKEN_TYPE.test(normalized)) return null;
  return `cm-lsp-sem-${normalized}`;
}

export type FlatLocation = {
  uri: string;
  range: { start: LspPos; end?: LspPos };
};

/** Accepts Location, Location[], LocationLink[], or SymbolInformation[]. Pure. */
export function normalizeLocations(result: unknown): FlatLocation[] {
  if (!result) return [];
  const list = Array.isArray(result) ? result : [result];
  const out: FlatLocation[] = [];
  for (const item of list) {
    if (!item || typeof item !== "object") continue;
    const value = item as Record<string, unknown>;
    if (typeof value.uri === "string" && value.range) {
      out.push({ uri: value.uri, range: value.range as LspRange });
    } else if (typeof value.targetUri === "string" && value.targetRange) {
      const range = (value.targetSelectionRange ?? value.targetRange) as LspRange;
      out.push({ uri: value.targetUri, range });
    }
  }
  return out;
}

type RawSymbol = {
  name?: unknown;
  detail?: unknown;
  kind?: unknown;
  location?: { uri?: unknown; range?: LspRange };
  range?: LspRange;
  selectionRange?: LspRange;
  children?: unknown;
};

/** Flattens DocumentSymbol / SymbolInformation into panel items. Pure. */
export function symbolItems(uri: string, result: unknown): LocationItem[] {
  const items: LocationItem[] = [];
  const visit = (nodes: unknown, depth: number) => {
    if (!Array.isArray(nodes)) return;
    for (const node of nodes) {
      if (!node || typeof node !== "object") continue;
      const symbol = node as RawSymbol;
      const name = typeof symbol.name === "string" ? symbol.name : "";
      if (!name) continue;
      const range =
        symbol.selectionRange ??
        symbol.range ??
        (symbol.location?.range as LspRange | undefined);
      const target = symbol.location?.uri;
      if (range?.start) {
        const label = `${"  ".repeat(depth)}${name}${
          typeof symbol.detail === "string" && symbol.detail
            ? ` ${symbol.detail}`
            : ""
        }`;
        items.push({
          uri: typeof target === "string" ? target : uri,
          line: range.start.line,
          character: range.start.character,
          label,
        });
      }
      visit(symbol.children, depth + 1);
    }
  };
  visit(result, 0);
  return items;
}

/** Filters symbol panel items by a case-insensitive label match. Pure. */
export function filterSymbols(items: LocationItem[], query: string): LocationItem[] {
  const needle = query.trim().toLowerCase();
  if (!needle) return items;
  return items.filter((item) => item.label.toLowerCase().includes(needle));
}

/** Turns call/type hierarchy calls into panel items. Pure. */
export function hierarchyItems(
  parent: { name?: unknown; uri?: unknown; range?: LspRange } | null,
  result: unknown,
  edge: "from" | "to",
  uri: string,
): LocationItem[] {
  if (!parent || !Array.isArray(result)) return [];
  const items: LocationItem[] = [];
  for (const entry of result) {
    if (!entry || typeof entry !== "object") continue;
    const node = (entry as Record<string, unknown>)[edge] as
      | {
          name?: unknown;
          uri?: unknown;
          selectionRange?: LspRange;
          range?: LspRange;
        }
      | undefined;
    if (!node) continue;
    const range = node.selectionRange ?? node.range;
    if (!range?.start) continue;
    items.push({
      uri: typeof node.uri === "string" ? node.uri : uri,
      line: range.start.line,
      character: range.start.character,
      label: typeof node.name === "string" ? node.name : "symbol",
    });
  }
  return items;
}

export type TextEdit = {
  range: { start: LspPos; end: LspPos };
  newText: string;
};

/** Applies LSP text edits to a document string. Pure. */
export function applyTextEditsToText(content: string, edits: TextEdit[]): string {
  if (edits.length === 0) return content;
  const lineStarts = [0];
  for (let i = 0; i < content.length; i += 1) {
    if (content[i] === "\n") lineStarts.push(i + 1);
  }
  const offsetOf = (pos: LspPos): number => {
    if (pos.line >= lineStarts.length) return content.length;
    const start = lineStarts[pos.line];
    let end =
      pos.line + 1 < lineStarts.length ? lineStarts[pos.line + 1] : content.length;
    if (end > start && content[end - 1] === "\n") end -= 1;
    if (end > start && content[end - 1] === "\r") end -= 1;
    return Math.min(start + Math.max(0, pos.character), end);
  };
  const mapped = edits
    .map((edit) => ({
      from: offsetOf(edit.range.start),
      to: offsetOf(edit.range.end),
      insert: edit.newText,
    }))
    .sort((a, b) => b.from - a.from || b.to - a.to);
  let out = content;
  for (const edit of mapped) {
    out = out.slice(0, edit.from) + edit.insert + out.slice(edit.to);
  }
  return out;
}

export type LinkedRange = { from: number; to: number };

/** Finds the linked range that contains a changed range. Pure. */
export function linkedSourceIndex(
  ranges: LinkedRange[],
  from: number,
  to: number,
): number {
  return ranges.findIndex((range) => from <= range.to && to >= range.from);
}

/** Replacement edits for every linked range except the edited one. Pure. */
export function linkedReplacementEdits(
  ranges: LinkedRange[],
  sourceIndex: number,
  text: string,
): Array<{ from: number; to: number; insert: string }> {
  return ranges
    .map((range, index) =>
      index === sourceIndex
        ? null
        : { from: range.from, to: range.to, insert: text },
    )
    .filter(
      (edit): edit is { from: number; to: number; insert: string } =>
        edit !== null,
    );
}

export type RangeSpan = { from: number; to: number };

/** Picks the smallest range that strictly contains the current selection. Pure. */
export function nextSelectionRange(
  chain: RangeSpan[],
  selection: RangeSpan,
): RangeSpan | null {
  return (
    chain.find(
      (range) =>
        range.from <= selection.from &&
        range.to >= selection.to &&
        (range.from < selection.from || range.to > selection.to),
    ) ?? null
  );
}

export type WorkspaceDiagnosticItem = {
  uri: string;
  range: LspRange;
  message: string;
  severity: number;
};

/** Flattens a LSP workspace/diagnostic report into items. Pure. */
export function flattenWorkspaceDiagnostics(
  result: unknown,
): WorkspaceDiagnosticItem[] {
  const report = result as
    | {
        items?: Array<{
          uri?: unknown;
          kind?: unknown;
          items?: Array<{
            range?: LspRange;
            message?: unknown;
            severity?: unknown;
          }>;
        }>;
      }
    | null
    | undefined;
  const out: WorkspaceDiagnosticItem[] = [];
  for (const entry of report?.items ?? []) {
    if (
      !entry ||
      entry.kind === "unchanged" ||
      typeof entry.uri !== "string" ||
      !Array.isArray(entry.items)
    ) {
      continue;
    }
    for (const diagnostic of entry.items) {
      if (!diagnostic?.range?.start) continue;
      out.push({
        uri: entry.uri,
        range: diagnostic.range,
        message:
          typeof diagnostic.message === "string" ? diagnostic.message : "",
        severity:
          typeof diagnostic.severity === "number" ? diagnostic.severity : 1,
      });
    }
  }
  return out;
}

type BreadcrumbSymbol = {
  name?: unknown;
  range?: LspRange;
  selectionRange?: LspRange;
  location?: { range?: LspRange };
  children?: unknown;
};

/** Names of the document symbols containing a 0-based line. Pure. */
export function breadcrumbTrail(symbols: unknown, line: number): string[] {
  const trail: string[] = [];
  const walk = (nodes: unknown): boolean => {
    if (!Array.isArray(nodes)) return false;
    for (const node of nodes) {
      if (!node || typeof node !== "object") continue;
      const symbol = node as BreadcrumbSymbol;
      const range =
        symbol.range ?? symbol.selectionRange ?? symbol.location?.range;
      if (!range?.start || !range.end) continue;
      if (line < range.start.line || line > range.end.line) continue;
      if (typeof symbol.name === "string" && symbol.name) {
        trail.push(symbol.name);
      }
      walk(symbol.children);
      return true;
    }
    return false;
  };
  walk(symbols);
  return trail;
}

export type WorkspaceEditPayload = {
  changes?: Record<string, TextEdit[]>;
  documentChanges?: Array<{
    textDocument?: { uri?: string };
    edits?: TextEdit[];
  }>;
};

/** Text edits for one document from a WorkspaceEdit. Pure. */
export function editsForUri(
  edit: WorkspaceEditPayload | null | undefined,
  uri: string,
): TextEdit[] {
  if (!edit) return [];
  if (edit.changes && edit.changes[uri]) return edit.changes[uri];
  for (const change of edit.documentChanges ?? []) {
    if (change.textDocument?.uri === uri && Array.isArray(change.edits)) {
      return change.edits;
    }
  }
  return [];
}

/** Counts edits in a WorkspaceEdit that target other documents. Pure. */
export function foreignEditCount(
  edit: WorkspaceEditPayload | null | undefined,
  uri: string,
): number {
  if (!edit) return 0;
  let count = 0;
  for (const [target, edits] of Object.entries(edit.changes ?? {})) {
    if (target !== uri) count += edits.length;
  }
  for (const change of edit.documentChanges ?? []) {
    if (change.textDocument?.uri && change.textDocument.uri !== uri) {
      count += change.edits?.length ?? 0;
    }
  }
  return count;
}

/** Renders signature help into a compact text block. Pure. */
export function formatSignatureHelp(result: unknown): string | null {
  if (!result || typeof result !== "object") return null;
  const help = result as {
    signatures?: Array<{
      label?: string;
      documentation?: string | { value?: string };
      parameters?: Array<{ label?: string | [number, number] }>;
    }>;
    activeSignature?: number;
    activeParameter?: number;
  };
  const signatures = help.signatures ?? [];
  if (signatures.length === 0) return null;
  const active = signatures[help.activeSignature ?? 0] ?? signatures[0];
  const label = active.label ?? "";
  if (!label) return null;
  const doc =
    typeof active.documentation === "string"
      ? active.documentation
      : active.documentation?.value;
  return doc ? `${label}\n${doc}` : label;
}

function positionAt(view: EditorView, pos: number): LspPos {
  const line = view.state.doc.lineAt(pos);
  return { line: line.number - 1, character: pos - line.from };
}

function offsetOf(view: EditorView, pos: LspPos): number {
  const doc = view.state.doc;
  if (pos.line >= doc.lines) return doc.length;
  const line = doc.line(pos.line + 1);
  return Math.min(line.from + pos.character, line.to);
}

const setLinkTargets = StateEffect.define<Array<{ from: number; to: number; uri: string }>>();
const linkTargetField = StateField.define<
  Array<{ from: number; to: number; uri: string }>
>({
  create: () => [],
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setLinkTargets)) return effect.value;
    }
    return tr.docChanged ? [] : value;
  },
});

const setHighlights = StateEffect.define<DecorationSet>();
const highlightField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setHighlights)) return effect.value;
    }
    return tr.docChanged ? Decoration.none : value;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const writeHighlight = Decoration.mark({ class: "cm-lsp-highlight" });
const readHighlight = Decoration.mark({ class: "cm-lsp-highlight-read" });

class InlayWidget extends WidgetType {
  constructor(readonly label: string) {
    super();
  }
  eq(other: InlayWidget): boolean {
    return other.label === this.label;
  }
  toDOM(): HTMLElement {
    const span = document.createElement("span");
    span.className = "cm-lsp-inlay";
    span.textContent = this.label;
    span.setAttribute("aria-hidden", "true");
    return span;
  }
  ignoreEvent(): boolean {
    return true;
  }
}

const setInlay = StateEffect.define<DecorationSet>();
const inlayField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(value, tr) {
    for (const effect of tr.effects) {
      if (effect.is(setInlay)) return effect.value;
    }
    return tr.docChanged ? Decoration.none : value;
  },
  provide: (field) => EditorView.decorations.from(field),
});

const lspExtendedTheme = EditorView.baseTheme({
  ".cm-lsp-highlight": { backgroundColor: "rgba(250, 204, 21, 0.22)" },
  ".cm-lsp-highlight-read": { backgroundColor: "rgba(148, 163, 184, 0.18)" },
  ".cm-lsp-inlay": {
    color: "var(--muted-foreground, #94a3b8)",
    opacity: "0.85",
    padding: "0 2px",
    fontSize: "0.92em",
  },
  ".cm-lsp-codelens": {
    display: "flex",
    flexWrap: "wrap",
    gap: "6px",
    padding: "0 2px",
    fontSize: "0.86em",
  },
  ".cm-lsp-codelens button": {
    border: "none",
    background: "none",
    padding: "0",
    color: "var(--muted-foreground, #94a3b8)",
    cursor: "pointer",
    textDecoration: "underline",
    textUnderlineOffset: "2px",
  },
  ".cm-lsp-codelens button:hover": {
    color: "var(--foreground, #e5e7eb)",
  },
  ".cm-lsp-sem-keyword, .cm-lsp-sem-modifier": { color: "var(--tarex-sem-keyword, #c678dd)" },
  ".cm-lsp-sem-function, .cm-lsp-sem-method": { color: "var(--tarex-sem-function, #61afef)" },
  ".cm-lsp-sem-variable, .cm-lsp-sem-parameter": { color: "var(--tarex-sem-variable, #e06c75)" },
  ".cm-lsp-sem-property": { color: "var(--tarex-sem-property, #e5c07b)" },
  ".cm-lsp-sem-class, .cm-lsp-sem-type, .cm-lsp-sem-interface, .cm-lsp-sem-enum, .cm-lsp-sem-struct": {
    color: "var(--tarex-sem-type, #e5c07b)",
  },
  ".cm-lsp-sem-string, .cm-lsp-sem-regexp": { color: "var(--tarex-sem-string, #98c379)" },
  ".cm-lsp-sem-number": { color: "var(--tarex-sem-number, #d19a66)" },
  ".cm-lsp-sem-comment": { color: "var(--tarex-sem-comment, #7f848e)" },
  ".cm-lsp-sem-namespace, .cm-lsp-sem-typeparameter": { color: "var(--tarex-sem-namespace, #56b6c2)" },
});

export function extendedLspInteractions(opts: {
  client: TarexLspClient;
  documentUri: string;
  documentPath?: string;
  rootPath: string;
  onExternal: (uri: string, line: number) => void;
}): Extension {
  const navigate = (view: EditorView, uri: string, line: number, character = 0) => {
    if (uri === opts.documentUri) {
      const targetLine = Math.min(line + 1, view.state.doc.lines);
      const lineObj = view.state.doc.line(targetLine);
      const target = Math.min(lineObj.from + character, lineObj.to);
      view.dispatch({
        selection: { anchor: target },
        effects: EditorView.scrollIntoView(target, { y: "center" }),
      });
      view.focus();
    } else {
      opts.onExternal(uri, line + 1);
    }
  };

  const label = (uri: string, line: number): string => {
    const path = fileUriToPath(uri) ?? uri;
    const rel = path.startsWith(`${opts.rootPath}/`)
      ? path.slice(opts.rootPath.length + 1)
      : path;
    return `${rel}:${line + 1}`;
  };

  const showItems = (view: EditorView, title: string, items: LocationItem[]) => {
    if (items.length === 0) return;
    if (items.length === 1) {
      navigate(view, items[0].uri, items[0].line, items[0].character);
      return;
    }
    openLocationsPanel(view, {
      title,
      items: items.sort((a, b) => a.label.localeCompare(b.label)),
      onPick: (item) => navigate(view, item.uri, item.line, item.character),
    });
  };

  const showLocations = async (
    view: EditorView,
    method: string,
    params: unknown,
    title: string,
  ) => {
    const result = await opts.client.rawRequest(method, params);
    const locations = normalizeLocations(result);
    showItems(
      view,
      title,
      locations.map((location) => ({
        uri: location.uri,
        line: location.range.start.line,
        character: location.range.start.character,
        label: label(location.uri, location.range.start.line),
      })),
    );
  };

  const atCursor = (view: EditorView, extra: Record<string, unknown> = {}) => ({
    textDocument: { uri: opts.documentUri },
    position: positionAt(view, view.state.selection.main.head),
    ...extra,
  });

  const documentSymbols = async (view: EditorView) => {
    const result = await opts.client.rawRequest(
      "textDocument/documentSymbol",
      { textDocument: { uri: opts.documentUri } },
    );
    showItems(view, "Document symbols", symbolItems(opts.documentUri, result));
  };

  const workspaceSymbols = async (view: EditorView) => {
    const load = async (query: string) => {
      const result = await opts.client.rawRequest("workspace/symbol", { query });
      const items = symbolItems("", result);
      return filterSymbols(items, query).sort((a, b) => a.label.localeCompare(b.label));
    };
    const items = await load("");
    if (items.length === 0) {
      toast("No workspace symbols found");
      return;
    }
    openLocationsPanel(view, {
      title: "Workspace symbols",
      items,
      query: true,
      onPick: (item) => navigate(view, item.uri, item.line, item.character),
      onQuery: (query) => load(query),
    });
  };

  const applyWorkspaceEdit = async (
    view: EditorView,
    edit: WorkspaceEditPayload | null | undefined,
  ): Promise<void> => {
    const edits = editsForUri(edit, opts.documentUri);
    if (edits.length > 0) {
      const mapped = edits
        .map((textEdit) => ({
          from: offsetOf(view, textEdit.range.start),
          to: offsetOf(view, textEdit.range.end),
          insert: textEdit.newText,
        }))
        .sort((a, b) => b.from - a.from || b.to - a.to);
      view.dispatch({ changes: mapped });
    }
    // Edits to other files in the workspace are written through the guarded
    // filesystem commands. Files outside the workspace are refused natively.
    const targets = new Set<string>();
    for (const uri of Object.keys(edit?.changes ?? {})) {
      if (uri !== opts.documentUri) targets.add(uri);
    }
    for (const change of edit?.documentChanges ?? []) {
      const uri = change.textDocument?.uri;
      if (
        uri &&
        uri !== opts.documentUri &&
        (change.edits?.length ?? 0) > 0
      ) {
        targets.add(uri);
      }
    }
    for (const uri of targets) {
      const targetPath = fileUriToPath(uri);
      const targetEdits = editsForUri(edit, uri);
      if (!targetPath || targetEdits.length === 0) continue;
      try {
        const file = await invoke<{ kind: string; content?: string }>(
          "fs_read_file",
          { path: targetPath, workspace: currentWorkspaceEnv() },
        );
        if (file.kind !== "text" || file.content === undefined) continue;
        const next = applyTextEditsToText(file.content, targetEdits);
        if (next === file.content) continue;
        await invoke("fs_write_file", {
          path: targetPath,
          content: next,
          workspace: currentWorkspaceEnv(),
          source: "lsp",
        });
      } catch (cause) {
        console.warn(`[lsp] could not apply edits to ${targetPath}:`, cause);
      }
    }
  };

  const codeActions = async (view: EditorView, only?: string[]) => {
    // Include the diagnostics covering the selection so servers can offer
    // quick fixes for them.
    const fromOffset = view.state.selection.main.from;
    const toOffset = view.state.selection.main.to;
    const diagnostics: Array<{
      range: LspRange;
      message: string;
      severity: number;
      source?: string;
    }> = [];
    forEachDiagnostic(view.state, (diagnostic, from, to) => {
      if (to < fromOffset || from > toOffset) return;
      diagnostics.push({
        range: {
          start: positionAt(view, from),
          end: positionAt(view, to),
        },
        message: diagnostic.message,
        severity:
          diagnostic.severity === "error"
            ? 1
            : diagnostic.severity === "warning"
              ? 2
              : diagnostic.severity === "info"
                ? 3
                : 4,
        source: diagnostic.source,
      });
    });
    const result = await opts.client.rawRequest<
      Array<{
        title?: string;
        kind?: string;
        edit?: WorkspaceEditPayload;
        command?: { command?: string; arguments?: unknown[] };
      }>
    >(
      "textDocument/codeAction",
      atCursor(view, {
        range: {
          start: positionAt(view, view.state.selection.main.from),
          end: positionAt(view, view.state.selection.main.to),
        },
        context: { diagnostics, only: only ?? undefined },
      }),
    );
    const actions = Array.isArray(result) ? result : [];
    if (actions.length === 0) return;
    const items: LocationItem[] = actions.map((action, index) => ({
      uri: opts.documentUri,
      line: -1,
      character: index,
      label: action.title ?? "Code action",
    }));
    openLocationsPanel(view, {
      title: only?.includes("source.organizeImports")
        ? "Organize imports"
        : only?.includes("refactor.extract")
          ? "Extract"
          : "Code actions",
      items,
      onPick: (item) => {
        const action = actions[item.character];
        if (!action) return;
        void applyWorkspaceEdit(view, action.edit).then(() => {
          if (action.command?.command) {
            return opts.client.rawRequest("workspace/executeCommand", {
              command: action.command.command,
              arguments: action.command.arguments ?? [],
            });
          }
          return null;
        });
      },
    });
  };

  const signatureHelp = async (view: EditorView) => {
    const result = await opts.client.rawRequest("textDocument/signatureHelp", atCursor(view));
    const text = formatSignatureHelp(result);
    if (!text) return;
    const coords = view.coordsAtPos(view.state.selection.main.head);
    const box = document.createElement("div");
    box.className = "cm-lsp-signature";
    box.textContent = text;
    box.style.cssText = `position:fixed;z-index:60;max-width:520px;white-space:pre-wrap;padding:6px 8px;border-radius:6px;background:var(--popover,#1f2937);color:var(--popover-foreground,#e5e7eb);border:1px solid var(--border,#374151);font-size:11px;box-shadow:0 6px 20px rgba(0,0,0,0.25);${
      coords ? `left:${coords.left}px;top:${coords.bottom + 6}px;` : "left:20px;top:20px;"
    }`;
    document.body.appendChild(box);
    const remove = () => {
      box.remove();
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("mousedown", remove, true);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") remove();
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", remove, true);
  };

  const callHierarchy = async (view: EditorView) => {
    const prepared = await opts.client.rawRequest<
      Array<{
        name?: string;
        uri?: string;
        range?: LspRange;
        selectionRange?: LspRange;
      }>
    >("textDocument/prepareCallHierarchy", atCursor(view));
    const item = Array.isArray(prepared) ? prepared[0] : null;
    if (!item) return;
    const incoming = await opts.client.rawRequest("callHierarchy/incomingCalls", {
      item,
    });
    const outgoing = await opts.client.rawRequest("callHierarchy/outgoingCalls", {
      item,
    });
    const items = [
      ...hierarchyItems(item, incoming, "from", opts.documentUri),
      ...hierarchyItems(item, outgoing, "to", opts.documentUri),
    ];
    showItems(view, "Call hierarchy", items);
  };

  const typeHierarchy = async (view: EditorView) => {
    const prepared = await opts.client.rawRequest<
      Array<{
        name?: string;
        uri?: string;
        range?: LspRange;
        selectionRange?: LspRange;
      }>
    >("textDocument/prepareTypeHierarchy", atCursor(view));
    const item = Array.isArray(prepared) ? prepared[0] : null;
    if (!item) return;
    const supertypes = await opts.client.rawRequest("typeHierarchy/supertypes", {
      item,
    });
    const subtypes = await opts.client.rawRequest("typeHierarchy/subtypes", {
      item,
    });
    const items: LocationItem[] = [];
    for (const group of [supertypes, subtypes]) {
      if (!Array.isArray(group)) continue;
      for (const node of group) {
        const value = node as {
          name?: unknown;
          uri?: unknown;
          selectionRange?: LspRange;
          range?: LspRange;
        };
        const range = value.selectionRange ?? value.range;
        if (!range?.start) continue;
        items.push({
          uri: typeof value.uri === "string" ? value.uri : opts.documentUri,
          line: range.start.line,
          character: range.start.character,
          label: typeof value.name === "string" ? value.name : "type",
        });
      }
    }
    showItems(view, "Type hierarchy", items);
  };

  // Document highlights follow the selection.
  const highlightPlugin = ViewPlugin.fromClass(
    class {
      generation = 0;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.selectionSet || update.docChanged) this.request();
      }
      request() {
        const generation = ++this.generation;
        const head = this.view.state.selection.main.head;
        const position = positionAt(this.view, head);
        void opts.client
          .rawRequest<
            Array<{ range?: LspRange; kind?: number }>
          >("textDocument/documentHighlight", {
            textDocument: { uri: opts.documentUri },
            position,
          })
          .then((result) => {
            if (generation !== this.generation) return;
            if (!Array.isArray(result) || result.length === 0) {
              this.view.dispatch({ effects: setHighlights.of(Decoration.none) });
              return;
            }
            const builder = new RangeSetBuilder<Decoration>();
            const ranges = result
              .filter((entry) => entry.range?.start)
              .map((entry) => ({
                from: offsetOf(this.view, entry.range!.start),
                to: offsetOf(this.view, entry.range!.end),
                read: entry.kind === 2,
              }))
              .filter((range) => range.to > range.from)
              .sort((a, b) => a.from - b.from || a.to - b.to);
            for (const range of ranges) {
              builder.add(
                range.from,
                range.to,
                range.read ? readHighlight : writeHighlight,
              );
            }
            this.view.dispatch({
              effects: setHighlights.of(builder.finish()),
            });
          })
          .catch(() => {});
      }
    },
  );

  // Semantic tokens use the server legend for stable token classes.
  const semanticPlugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet = Decoration.none;
      generation = 0;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.docChanged) this.request();
      }
      request() {
        const caps = opts.client.capabilities as
          | {
              semanticTokensProvider?: {
                legend?: { tokenTypes?: string[] };
              };
            }
          | undefined;
        const legend = caps?.semanticTokensProvider?.legend?.tokenTypes;
        if (!opts.client.supports("semanticTokensProvider") || !legend) return;
        const generation = ++this.generation;
        void opts.client
          .rawRequest<{ data?: number[] }>("textDocument/semanticTokens/full", {
            textDocument: { uri: opts.documentUri },
          })
          .then((result) => {
            if (generation !== this.generation || !result?.data) return;
            const builder = new RangeSetBuilder<Decoration>();
            for (const token of decodeSemanticTokens(result.data)) {
              const lineNumber = token.line + 1;
              if (lineNumber > this.view.state.doc.lines) continue;
              const line = this.view.state.doc.line(lineNumber);
              const from = line.from + token.character;
              const to = Math.min(from + token.length, line.to);
              if (to <= from) continue;
              const className = semanticTokenClass(token.tokenType, legend);
              if (!className) continue;
              builder.add(from, to, Decoration.mark({ class: className }));
            }
            this.decorations = builder.finish();
          })
          .catch(() => {});
      }
    },
    { decorations: (plugin) => plugin.decorations },
  );

  // Inlay hints for the visible range.
  const inlayPlugin = ViewPlugin.fromClass(
    class {
      generation = 0;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.docChanged || update.viewportChanged) this.request();
      }
      request() {
        if (!opts.client.supports("inlayHintProvider")) return;
        const generation = ++this.generation;
        const { from, to } = this.view.viewport;
        const range = {
          start: positionAt(this.view, from),
          end: positionAt(this.view, to),
        };
        void opts.client
          .rawRequest<
            Array<{ position?: LspPos; label?: string | Array<{ value?: string }> }>
          >("textDocument/inlayHint", {
            textDocument: { uri: opts.documentUri },
            range,
          })
          .then((result) => {
            if (generation !== this.generation || !Array.isArray(result)) return;
            const widgets: Array<{ pos: number; label: string }> = [];
            for (const hint of result) {
              if (!hint.position) continue;
              const text =
                typeof hint.label === "string"
                  ? hint.label
                  : Array.isArray(hint.label)
                    ? hint.label.map((part) => part.value ?? "").join("")
                    : "";
              if (!text) continue;
              const pos = offsetOf(this.view, hint.position);
              if (pos < 0 || pos > this.view.state.doc.length) continue;
              widgets.push({ pos, label: text });
            }
            widgets.sort((a, b) => a.pos - b.pos);
            const builder = new RangeSetBuilder<Decoration>();
            for (const widget of widgets) {
              builder.add(
                widget.pos,
                widget.pos,
                Decoration.widget({
                  widget: new InlayWidget(widget.label),
                  side: 1,
                }),
              );
            }
            this.view.dispatch({ effects: setInlay.of(builder.finish()) });
          })
          .catch(() => {});
      }
    },
  );

  // Document links under the cursor open local files.
  const linksPlugin = ViewPlugin.fromClass(
    class {
      generation = 0;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.viewportChanged) this.request();
      }
      request() {
        if (!opts.client.supports("documentLinkProvider")) return;
        const generation = ++this.generation;
        void opts.client
          .rawRequest<
            Array<{ range?: LspRange; target?: string }>
          >("textDocument/documentLink", {
            textDocument: { uri: opts.documentUri },
          })
          .then((result) => {
            if (generation !== this.generation || !Array.isArray(result)) return;
            const links: Array<{ from: number; to: number; uri: string }> = [];
            for (const link of result) {
              if (!link.range?.start || typeof link.target !== "string") continue;
              const from = offsetOf(this.view, link.range.start);
              const to = offsetOf(this.view, link.range.end);
              if (to > from) links.push({ from, to, uri: link.target });
            }
            this.view.dispatch({ effects: setLinkTargets.of(links) });
          })
          .catch(() => {});
      }
    },
  );

  const openLinkAt = (view: EditorView, pos: number): boolean => {
    const links = view.state.field(linkTargetField, false) ?? [];
    const link = links.find((entry) => pos >= entry.from && pos <= entry.to);
    if (!link) return false;
    if (link.uri.startsWith("file://")) {
      const path = fileUriToPath(link.uri);
      if (path) opts.onExternal(link.uri, 1);
      return Boolean(path);
    }
    return false;
  };

  // Linked editing keeps sibling ranges identical while the user edits one.
  const linkedAnnotation = Annotation.define<boolean>();
  const setLinkedRanges = StateEffect.define<LinkedRange[]>();
  const linkedRangesField = StateField.define<LinkedRange[]>({
    create: () => [],
    update(value, tr) {
      for (const effect of tr.effects) {
        if (effect.is(setLinkedRanges)) return effect.value;
      }
      if (tr.docChanged) {
        return value.map((range) => ({
          from: tr.changes.mapPos(range.from, -1),
          to: tr.changes.mapPos(range.to, 1),
        }));
      }
      return value;
    },
  });

  const linkedEditingPlugin = ViewPlugin.fromClass(
    class {
      generation = 0;
      timer: ReturnType<typeof setTimeout> | null = null;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.transactions.some((tr) => tr.annotation(linkedAnnotation))) {
          this.schedule();
          return;
        }
        if (update.docChanged) this.applyLinkedEdit(update);
        if (update.selectionSet) this.schedule();
      }
      destroy() {
        if (this.timer) clearTimeout(this.timer);
      }
      schedule() {
        if (this.timer) clearTimeout(this.timer);
        this.timer = setTimeout(() => this.request(), 120);
      }
      applyLinkedEdit(update: ViewUpdate) {
        const oldRanges = update.startState.field(linkedRangesField, false) ?? [];
        if (oldRanges.length < 2) return;
        let sourceIndex = -1;
        update.changes.iterChangedRanges((fromA, toA) => {
          if (sourceIndex >= 0) return;
          const index = linkedSourceIndex(oldRanges, fromA, toA);
          if (index >= 0) sourceIndex = index;
        });
        if (sourceIndex < 0) return;
        const mapped = oldRanges.map((range) => ({
          from: update.changes.mapPos(range.from, -1),
          to: update.changes.mapPos(range.to, 1),
        }));
        const source = mapped[sourceIndex];
        if (source.to < source.from) return;
        const text = update.state.sliceDoc(source.from, source.to);
        const replacements = linkedReplacementEdits(
          mapped,
          sourceIndex,
          text,
        ).filter(
          (edit) => update.state.sliceDoc(edit.from, edit.to) !== edit.insert,
        );
        if (replacements.length === 0) return;
        this.view.dispatch({
          changes: replacements,
          annotations: linkedAnnotation.of(true),
        });
      }
      request() {
        if (!opts.client.supports("linkedEditingRangeProvider")) return;
        const selection = this.view.state.selection;
        if (selection.ranges.length !== 1 || !selection.main.empty) {
          if (
            (this.view.state.field(linkedRangesField, false) ?? []).length > 0
          ) {
            this.view.dispatch({ effects: setLinkedRanges.of([]) });
          }
          return;
        }
        const generation = ++this.generation;
        void opts.client
          .rawRequest<{ ranges?: LspRange[] }>(
            "textDocument/linkedEditingRange",
            {
              textDocument: { uri: opts.documentUri },
              position: positionAt(this.view, selection.main.head),
            },
          )
          .then((result) => {
            if (generation !== this.generation) return;
            const ranges = (Array.isArray(result?.ranges) ? result.ranges : [])
              .filter((range) => range?.start && range?.end)
              .map((range) => ({
                from: offsetOf(this.view, range.start),
                to: offsetOf(this.view, range.end),
              }))
              .filter((range) => range.to > range.from)
              .sort((a, b) => a.from - b.from);
            this.view.dispatch({
              effects: setLinkedRanges.of(ranges.length > 1 ? ranges : []),
            });
          })
          .catch(() => {});
      }
    },
  );

  // Code lenses render as clickable block widgets above their target line.
  type CodeLensData = {
    range?: LspRange;
    command?: { title?: string; command?: string; arguments?: unknown[] };
    data?: unknown;
    title?: string;
  };

  class CodeLensWidget extends WidgetType {
    constructor(
      readonly lenses: Array<{ title: string; run: () => void }>,
    ) {
      super();
    }
    eq(other: CodeLensWidget): boolean {
      return (
        other.lenses.length === this.lenses.length &&
        other.lenses.every(
          (lens, index) => lens.title === this.lenses[index].title,
        )
      );
    }
    toDOM(): HTMLElement {
      const box = document.createElement("div");
      box.className = "cm-lsp-codelens";
      for (const lens of this.lenses) {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = lens.title;
        button.addEventListener("mousedown", (event) => {
          event.preventDefault();
          event.stopPropagation();
          lens.run();
        });
        box.appendChild(button);
      }
      return box;
    }
    ignoreEvent(): boolean {
      return true;
    }
  }

  const executeCodeLens = async (lens: CodeLensData) => {
    let command = lens.command;
    if (!command?.command && lens.data !== undefined) {
      const resolved = await opts.client.rawRequest<CodeLensData>(
        "codeLens/resolve",
        lens,
      );
      command = resolved?.command;
    }
    if (!command?.command) return;
    await opts.client.rawRequest("workspace/executeCommand", {
      command: command.command,
      arguments: command.arguments ?? [],
    });
  };

  const codeLensPlugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet = Decoration.none;
      generation = 0;
      timer: ReturnType<typeof setTimeout> | null = null;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.docChanged) this.schedule();
      }
      destroy() {
        if (this.timer) clearTimeout(this.timer);
      }
      schedule() {
        if (this.timer) clearTimeout(this.timer);
        this.timer = setTimeout(() => this.request(), 300);
      }
      request() {
        if (!opts.client.supports("codeLensProvider")) return;
        const generation = ++this.generation;
        void opts.client
          .rawRequest<CodeLensData[]>("textDocument/codeLens", {
            textDocument: { uri: opts.documentUri },
          })
          .then((result) => {
            if (generation !== this.generation || !Array.isArray(result)) return;
            const byLine = new Map<number, CodeLensData[]>();
            for (const lens of result) {
              if (!lens?.range?.start) continue;
              const line = lens.range.start.line + 1;
              if (line < 1 || line > this.view.state.doc.lines) continue;
              const list = byLine.get(line) ?? [];
              list.push(lens);
              byLine.set(line, list);
            }
            const builder = new RangeSetBuilder<Decoration>();
            for (const line of [...byLine.keys()].sort((a, b) => a - b)) {
              const lenses = byLine.get(line) ?? [];
              if (lenses.length === 0) continue;
              const pos = this.view.state.doc.line(line).from;
              const widget = new CodeLensWidget(
                lenses.map((lens) => ({
                  title: lens.command?.title ?? lens.title ?? "Run command",
                  run: () => void executeCodeLens(lens),
                })),
              );
              builder.add(
                pos,
                pos,
                Decoration.widget({ widget, block: true, side: -1 }),
              );
            }
            this.decorations = builder.finish();
          })
          .catch(() => {});
      }
    },
    { decorations: (plugin) => plugin.decorations },
  );

  // Server-provided folding ranges feed CodeMirror's fold service.
  const setFoldRanges = StateEffect.define<RangeSpan[]>();
  const serverFoldField = StateField.define<RangeSpan[]>({
    create: () => [],
    update(value, tr) {
      for (const effect of tr.effects) {
        if (effect.is(setFoldRanges)) return effect.value;
      }
      return tr.docChanged
        ? value.map((range) => ({
            from: tr.changes.mapPos(range.from, -1),
            to: tr.changes.mapPos(range.to, 1),
          }))
        : value;
    },
  });
  const serverFoldService = foldService.of((state, lineStart) => {
    const ranges = state.field(serverFoldField, false) ?? [];
    return ranges.find((range) => range.from === lineStart) ?? null;
  });
  const foldRangesPlugin = ViewPlugin.fromClass(
    class {
      generation = 0;
      timer: ReturnType<typeof setTimeout> | null = null;
      constructor(readonly view: EditorView) {
        this.request();
      }
      update(update: ViewUpdate) {
        if (update.docChanged) this.schedule();
      }
      destroy() {
        if (this.timer) clearTimeout(this.timer);
      }
      schedule() {
        if (this.timer) clearTimeout(this.timer);
        this.timer = setTimeout(() => this.request(), 300);
      }
      request() {
        if (!opts.client.supports("foldingRangeProvider")) return;
        const generation = ++this.generation;
        const doc = this.view.state.doc;
        void opts.client
          .rawRequest<Array<{ startLine?: number; endLine?: number }>>(
            "textDocument/foldingRange",
            { textDocument: { uri: opts.documentUri } },
          )
          .then((result) => {
            if (
              generation !== this.generation ||
              !Array.isArray(result) ||
              this.view.state.doc !== doc
            ) {
              return;
            }
            const ranges: RangeSpan[] = [];
            for (const item of result) {
              if (
                typeof item?.startLine !== "number" ||
                typeof item?.endLine !== "number"
              ) {
                continue;
              }
              if (
                item.startLine < 0 ||
                item.endLine >= doc.lines ||
                item.endLine <= item.startLine
              ) {
                continue;
              }
              ranges.push({
                from: doc.line(item.startLine + 1).from,
                to: doc.line(item.endLine + 1).to,
              });
            }
            this.view.dispatch({ effects: setFoldRanges.of(ranges) });
          })
          .catch(() => {});
      }
    },
  );

  // Breadcrumbs follow the document symbols around the cursor.
  const breadcrumbPath = opts.documentPath ?? fileUriToPath(opts.documentUri);
  const breadcrumbPlugin = ViewPlugin.fromClass(
    class {
      symbols: unknown = null;
      generation = 0;
      timer: ReturnType<typeof setTimeout> | null = null;
      constructor(readonly view: EditorView) {
        this.requestSymbols();
        this.updateTrail();
      }
      update(update: ViewUpdate) {
        if (update.docChanged) this.requestSymbols();
        if (update.selectionSet || update.docChanged) this.updateTrail();
      }
      destroy() {
        if (this.timer) clearTimeout(this.timer);
        if (breadcrumbPath) useBreadcrumbStore.getState().set(breadcrumbPath, []);
      }
      requestSymbols() {
        if (!opts.client.supports("documentSymbolProvider")) return;
        if (this.timer) clearTimeout(this.timer);
        this.timer = setTimeout(() => {
          const generation = ++this.generation;
          void opts.client
            .rawRequest("textDocument/documentSymbol", {
              textDocument: { uri: opts.documentUri },
            })
            .then((result) => {
              if (generation !== this.generation) return;
              this.symbols = result;
              this.updateTrail();
            })
            .catch(() => {});
        }, 250);
      }
      updateTrail() {
        if (!breadcrumbPath) return;
        const head = this.view.state.selection.main.head;
        const line = this.view.state.doc.lineAt(head).number - 1;
        useBreadcrumbStore
          .getState()
          .set(breadcrumbPath, breadcrumbTrail(this.symbols, line));
      }
    },
  );

  // Rename through the same workspace-edit path as code actions so edits to
  // other files are applied too.
  const openRenamePrompt = async (view: EditorView) => {
    const renameProvider = (
      opts.client.capabilities as
        | { renameProvider?: { prepareProvider?: boolean } | boolean }
        | undefined
    )?.renameProvider;
    if (!renameProvider) {
      toast.info("This language server does not support rename.");
      return;
    }
    const pos = view.state.selection.main.head;
    let placeholder = "";
    if (typeof renameProvider === "object" && renameProvider.prepareProvider) {
      const prepared = await opts.client.rawRequest<
        { range?: LspRange; placeholder?: string } | LspRange
      >("textDocument/prepareRename", atCursor(view));
      if (!prepared) return;
      if ("placeholder" in prepared && typeof prepared.placeholder === "string") {
        placeholder = prepared.placeholder;
      } else if ("start" in prepared) {
        placeholder = view.state.sliceDoc(
          offsetOf(view, prepared.start),
          offsetOf(view, prepared.end),
        );
      }
    } else {
      const word = view.state.wordAt(pos);
      placeholder = word ? view.state.sliceDoc(word.from, word.to) : "";
    }
    const coords = view.coordsAtPos(pos);
    const box = document.createElement("div");
    box.className = "cm-lsp-rename";
    box.style.cssText = `position:fixed;z-index:60;display:flex;gap:6px;padding:6px 8px;border-radius:6px;background:var(--popover,#1f2937);color:var(--popover-foreground,#e5e7eb);border:1px solid var(--border,#374151);box-shadow:0 6px 20px rgba(0,0,0,0.25);${
      coords ? `left:${coords.left}px;top:${coords.bottom + 6}px;` : "left:20px;top:20px;"
    }`;
    const input = document.createElement("input");
    input.value = placeholder;
    input.style.cssText =
      "font:inherit;font-size:12px;padding:2px 6px;min-width:180px;background:var(--background,#111827);color:inherit;border:1px solid var(--border,#374151);border-radius:4px;";
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Rename";
    button.style.cssText = "font:inherit;font-size:12px;cursor:pointer;";
    box.append(input, button);
    document.body.appendChild(box);
    input.focus();
    input.select();
    const cleanup = () => box.remove();
    const submit = () => {
      const newName = input.value.trim();
      if (!newName) {
        cleanup();
        return;
      }
      cleanup();
      void opts.client
        .rawRequest<WorkspaceEditPayload>("textDocument/rename", {
          textDocument: { uri: opts.documentUri },
          position: positionAt(view, pos),
          newName,
        })
        .then((edit) => (edit ? applyWorkspaceEdit(view, edit) : null))
        .catch(() => {});
    };
    button.addEventListener("mousedown", (event) => {
      event.preventDefault();
      submit();
    });
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        submit();
      } else if (event.key === "Escape") {
        event.preventDefault();
        cleanup();
        view.focus();
      }
    });
  };

  const workspaceDiagnostics = async (view: EditorView) => {
    if (!opts.client.supports("diagnosticProvider")) {
      toast.info("This language server does not support workspace diagnostics.");
      return;
    }
    const result = await opts.client.rawRequest("workspace/diagnostic", {
      previousResultIds: [],
    });
    const diagnostics = flattenWorkspaceDiagnostics(result);
    if (diagnostics.length === 0) {
      toast.success("No workspace diagnostics reported.");
      return;
    }
    const items: LocationItem[] = diagnostics.map((diagnostic) => ({
      uri: diagnostic.uri,
      line: diagnostic.range.start.line,
      character: diagnostic.range.start.character,
      label: `${label(diagnostic.uri, diagnostic.range.start.line)} ${
        diagnostic.severity === 1
          ? "error"
          : diagnostic.severity === 2
            ? "warning"
            : "info"
      }: ${diagnostic.message}`,
    }));
    openLocationsPanel(view, {
      title: "Workspace diagnostics",
      items,
      onPick: (item) => navigate(view, item.uri, item.line, item.character),
    });
  };

  const expandSelection = async (view: EditorView) => {
    const selection = view.state.selection.main;
    const result = await opts.client.rawRequest<
      Array<{ range?: LspRange; parent?: unknown }>
    >("textDocument/selectionRange", {
      textDocument: { uri: opts.documentUri },
      positions: [positionAt(view, selection.head)],
    });
    const first = Array.isArray(result) ? result[0] : null;
    if (!first?.range) return;
    const chain: RangeSpan[] = [];
    let node: { range?: LspRange; parent?: unknown } | null = first;
    while (node?.range?.start && node.range.end) {
      chain.push({
        from: offsetOf(view, node.range.start),
        to: offsetOf(view, node.range.end),
      });
      node =
        (node.parent as { range?: LspRange; parent?: unknown } | null) ?? null;
    }
    const target = nextSelectionRange(chain, {
      from: selection.from,
      to: selection.to,
    });
    if (!target) return;
    view.dispatch({
      selection: { anchor: target.from, head: target.to },
      effects: EditorView.scrollIntoView(target.from, { y: "center" }),
    });
  };

  return [
    Prec.highest(
      keymap.of([
        {
          key: "F2",
          preventDefault: true,
          run: (view) => {
            void openRenamePrompt(view);
            return true;
          },
        },
      ]),
    ),
    locationsPanel,
    lspExtendedTheme,
    highlightField,
    inlayField,
    linkTargetField,
    linkedRangesField,
    serverFoldField,
    serverFoldService,
    highlightPlugin,
    semanticPlugin,
    inlayPlugin,
    linksPlugin,
    linkedEditingPlugin,
    codeLensPlugin,
    foldRangesPlugin,
    breadcrumbPlugin,
    keymap.of([
      {
        key: "Ctrl-F12",
        preventDefault: true,
        run: (view) => {
          void showLocations(
            view,
            "textDocument/declaration",
            atCursor(view),
            "Declarations",
          );
          return true;
        },
      },
      {
        key: "Alt-F12",
        preventDefault: true,
        run: (view) => {
          void showLocations(
            view,
            "textDocument/typeDefinition",
            atCursor(view),
            "Type definitions",
          );
          return true;
        },
      },
      {
        key: "Ctrl-Shift-F12",
        preventDefault: true,
        run: (view) => {
          void showLocations(
            view,
            "textDocument/implementation",
            atCursor(view),
            "Implementations",
          );
          return true;
        },
      },
      {
        key: "Mod-Shift-o",
        preventDefault: true,
        run: (view) => {
          void documentSymbols(view);
          return true;
        },
      },
      {
        key: "Mod-Shift-t",
        preventDefault: true,
        run: (view) => {
          void workspaceSymbols(view);
          return true;
        },
      },
      {
        key: "Mod-.",
        preventDefault: true,
        run: (view) => {
          void codeActions(view);
          return true;
        },
      },
      {
        key: "Mod-Shift-.",
        preventDefault: true,
        run: (view) => {
          void codeActions(view, ["refactor.extract"]);
          return true;
        },
      },
      {
        key: "Shift-Alt-o",
        preventDefault: true,
        run: (view) => {
          void codeActions(view, ["source.organizeImports"]);
          return true;
        },
      },
      {
        key: "Ctrl-Alt-Space",
        preventDefault: true,
        run: (view) => {
          void signatureHelp(view);
          return true;
        },
      },
      {
        key: "Alt-F11",
        preventDefault: true,
        run: (view) => {
          void callHierarchy(view);
          return true;
        },
      },
      {
        key: "Alt-F10",
        preventDefault: true,
        run: (view) => {
          void typeHierarchy(view);
          return true;
        },
      },
      {
        key: "Shift-Alt-e",
        preventDefault: true,
        run: (view) => {
          void expandSelection(view);
          return true;
        },
      },
      {
        key: "Mod-Shift-m",
        preventDefault: true,
        run: (view) => {
          void workspaceDiagnostics(view);
          return true;
        },
      },
    ]),
    EditorView.domEventHandlers({
      mousedown: (event, view) => {
        if (!(event.metaKey || event.ctrlKey) || event.button !== 0) return false;
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (pos == null) return false;
        return openLinkAt(view, pos);
      },
    }),
  ];
}
