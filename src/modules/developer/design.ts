export type ElementKind =
  | "heading"
  | "text"
  | "button"
  | "input"
  | "image"
  | "container";

export type ElementAlign = "left" | "center" | "right";

export type DesignElement = {
  id: string;
  kind: ElementKind;
  label: string;
  x: number;
  y: number;
  width: number;
  height: number;
  background: string;
  color: string;
  fontSize: number;
  padding: number;
  align: ElementAlign;
};

export type DesignDocument = {
  width: number;
  height: number;
  background: string;
  elements: DesignElement[];
};

export const CANVAS_WIDTH = 640;
export const CANVAS_HEIGHT = 420;

export const ELEMENT_PALETTE: { kind: ElementKind; label: string }[] = [
  { kind: "heading", label: "Heading" },
  { kind: "text", label: "Text" },
  { kind: "button", label: "Button" },
  { kind: "input", label: "Input" },
  { kind: "image", label: "Image" },
  { kind: "container", label: "Container" },
];

const ELEMENT_DEFAULTS: Record<
  ElementKind,
  Pick<
    DesignElement,
    "label" | "width" | "height" | "background" | "color" | "fontSize" | "padding" | "align"
  >
> = {
  heading: {
    label: "Heading",
    width: 220,
    height: 44,
    background: "transparent",
    color: "#111827",
    fontSize: 24,
    padding: 0,
    align: "left",
  },
  text: {
    label: "Text paragraph",
    width: 220,
    height: 60,
    background: "transparent",
    color: "#374151",
    fontSize: 14,
    padding: 0,
    align: "left",
  },
  button: {
    label: "Button",
    width: 120,
    height: 38,
    background: "#2563eb",
    color: "#ffffff",
    fontSize: 14,
    padding: 0,
    align: "center",
  },
  input: {
    label: "Input",
    width: 220,
    height: 34,
    background: "#ffffff",
    color: "#111827",
    fontSize: 14,
    padding: 8,
    align: "left",
  },
  image: {
    label: "Image",
    width: 160,
    height: 110,
    background: "#e5e7eb",
    color: "#6b7280",
    fontSize: 12,
    padding: 0,
    align: "center",
  },
  container: {
    label: "Container",
    width: 240,
    height: 140,
    background: "#f3f4f6",
    color: "#111827",
    fontSize: 12,
    padding: 8,
    align: "left",
  },
};

let elementCounter = 0;

export function nextElementId(): string {
  elementCounter += 1;
  return `el-${Date.now().toString(36)}-${elementCounter}`;
}

export function defaultDesign(): DesignDocument {
  return {
    width: CANVAS_WIDTH,
    height: CANVAS_HEIGHT,
    background: "#ffffff",
    elements: [
      {
        id: nextElementId(),
        kind: "heading",
        label: "Welcome to Tarex Developer",
        x: 40,
        y: 36,
        width: 320,
        height: 40,
        background: "transparent",
        color: "#111827",
        fontSize: 24,
        padding: 0,
        align: "left",
      },
      {
        id: nextElementId(),
        kind: "text",
        label: "Drag elements from the palette or the canvas to design.",
        x: 40,
        y: 86,
        width: 340,
        height: 44,
        background: "transparent",
        color: "#374151",
        fontSize: 14,
        padding: 0,
        align: "left",
      },
    ],
  };
}

export function createElement(kind: ElementKind, x: number, y: number): DesignElement {
  const defaults = ELEMENT_DEFAULTS[kind];
  return {
    id: nextElementId(),
    kind,
    x: Math.max(0, Math.round(x)),
    y: Math.max(0, Math.round(y)),
    ...defaults,
  };
}

export function clampElementPosition(
  element: DesignElement,
  x: number,
  y: number,
  canvasWidth: number,
  canvasHeight: number,
): { x: number; y: number } {
  return {
    x: Math.max(0, Math.min(Math.round(x), Math.max(0, canvasWidth - element.width))),
    y: Math.max(0, Math.min(Math.round(y), Math.max(0, canvasHeight - element.height))),
  };
}

/** Parses persisted design JSON without trusting its shape. */
export function parseDesign(raw: unknown): DesignDocument | null {
  if (!raw || typeof raw !== "object") return null;
  const candidate = raw as Partial<DesignDocument>;
  if (!Array.isArray(candidate.elements)) return null;
  const elements: DesignElement[] = [];
  for (const item of candidate.elements) {
    if (!item || typeof item !== "object") continue;
    const el = item as Partial<DesignElement>;
    const kind = ELEMENT_PALETTE.some((entry) => entry.kind === el.kind)
      ? (el.kind as ElementKind)
      : null;
    if (!kind || typeof el.id !== "string" || typeof el.label !== "string") continue;
    const defaults = ELEMENT_DEFAULTS[kind];
    const align: ElementAlign =
      el.align === "left" || el.align === "center" || el.align === "right"
        ? el.align
        : defaults.align;
    elements.push({
      id: el.id,
      kind,
      label: el.label,
      x: Number.isFinite(el.x) ? Number(el.x) : 0,
      y: Number.isFinite(el.y) ? Number(el.y) : 0,
      width: Number.isFinite(el.width) ? Math.max(20, Number(el.width)) : 120,
      height: Number.isFinite(el.height) ? Math.max(20, Number(el.height)) : 40,
      background: typeof el.background === "string" ? el.background : "transparent",
      color: typeof el.color === "string" ? el.color : "#111827",
      fontSize: Number.isFinite(el.fontSize) ? Number(el.fontSize) : 14,
      padding: Number.isFinite(el.padding) ? Math.max(0, Number(el.padding)) : defaults.padding,
      align,
    });
  }
  return {
    width: Number.isFinite(candidate.width)
      ? Math.max(200, Number(candidate.width))
      : CANVAS_WIDTH,
    height: Number.isFinite(candidate.height)
      ? Math.max(200, Number(candidate.height))
      : CANVAS_HEIGHT,
    background: typeof candidate.background === "string" ? candidate.background : "#ffffff",
    elements,
  };
}

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/** True for files the Developer window can preview in the sandboxed iframe. */
export function isHtmlPath(path: string | null): boolean {
  if (!path) return false;
  return /\.html?$/i.test(path);
}

/** Generated component code file shared with the code editor. */
export const DESIGN_CODE_FILE = "design.generated.tsx";

function unescapeHtml(value: string): string {
  return value
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

function baseCss(el: DesignElement): string {
  return `position:absolute;left:${el.x}px;top:${el.y}px;width:${el.width}px;height:${el.height}px;box-sizing:border-box;font-family:system-ui,sans-serif;font-size:${el.fontSize}px;color:${escapeHtml(el.color)};background:${escapeHtml(el.background)};padding:${el.padding}px;text-align:${el.align};`;
}

/** Renders the design as standalone HTML for the preview iframe. */
export function designToHtml(doc: DesignDocument): string {
  const parts = doc.elements.map((el) => {
    const base = baseCss(el);
    const label = escapeHtml(el.label);
    const meta = ` data-tarex-id="${escapeHtml(el.id)}" data-tarex-kind="${el.kind}" data-tarex-label="${label}"`;
    switch (el.kind) {
      case "button":
        return `<button${meta} style="${base}border:0;border-radius:8px;cursor:pointer;">${label}</button>`;
      case "input":
        return `<input${meta} style="${base}border:1px solid #cbd5e1;border-radius:6px;" value="${label}" readonly />`;
      case "image":
        return `<div${meta} style="${base}display:flex;align-items:center;justify-content:${el.align === "left" ? "flex-start" : el.align === "right" ? "flex-end" : "center"};border:1px dashed #9ca3af;border-radius:6px;">${label}</div>`;
      case "container":
        return `<div${meta} style="${base}border:1px solid #e5e7eb;border-radius:8px;">${label}</div>`;
      default:
        return `<div${meta} style="${base}white-space:pre-wrap;overflow:hidden;">${label}</div>`;
    }
  });
  return `<!doctype html><html><head><meta charset="utf-8" /></head><body style="margin:0;background:${escapeHtml(doc.background)};"><div data-tarex-canvas="1" style="position:relative;width:${doc.width}px;height:${doc.height}px;overflow:hidden;">${parts.join("")}</div></body></html>`;
}

function jsxString(value: string): string {
  return JSON.stringify(value);
}

function reactStyle(el: DesignElement): string {
  const pairs: [string, string][] = [
    ["position", jsxString("absolute")],
    ["left", String(el.x)],
    ["top", String(el.y)],
    ["width", String(el.width)],
    ["height", String(el.height)],
    ["boxSizing", jsxString("border-box")],
    ["fontFamily", jsxString("system-ui, sans-serif")],
    ["fontSize", String(el.fontSize)],
    ["color", jsxString(el.color)],
    ["background", jsxString(el.background)],
    ["padding", String(el.padding)],
    ["textAlign", jsxString(el.align)],
  ];
  switch (el.kind) {
    case "button":
      pairs.push(
        ["border", jsxString("0")],
        ["borderRadius", "8"],
        ["cursor", jsxString("pointer")],
      );
      break;
    case "input":
      pairs.push(
        ["border", jsxString("1px solid #cbd5e1")],
        ["borderRadius", "6"],
      );
      break;
    case "image":
      pairs.push(
        ["border", jsxString("1px dashed #9ca3af")],
        ["borderRadius", "6"],
      );
      break;
    case "container":
      pairs.push(
        ["border", jsxString("1px solid #e5e7eb")],
        ["borderRadius", "8"],
      );
      break;
    default:
      pairs.push(["whiteSpace", jsxString("pre-wrap")], ["overflow", jsxString("hidden")]);
  }
  return `{ ${pairs.map(([key, value]) => `${key}: ${value}`).join(", ")} }`;
}

/**
 * Generates a React component from the design. The code editor shows this
 * file and the graphical editor parses it back, so canvas, code and preview
 * share one project state. Pure.
 */
export function designToReact(doc: DesignDocument): string {
  const elements = doc.elements.map((el) => {
    const meta = `data-tarex-id={${jsxString(el.id)}} data-tarex-kind={${jsxString(el.kind)}} data-tarex-label={${jsxString(el.label)}}`;
    const attrs = `${meta} style={${reactStyle(el)}}`;
    const child = `{${jsxString(el.label)}}`;
    switch (el.kind) {
      case "button":
        return `      <button ${attrs}>${child}</button>`;
      case "input":
        return `      <input ${attrs} value={${jsxString(el.label)}} readOnly />`;
      case "image":
        return `      <div ${attrs} className="tarex-image">${child}</div>`;
      case "container":
        return `      <div ${attrs} className="tarex-container">${child}</div>`;
      default:
        return `      <div ${attrs}>${child}</div>`;
    }
  });
  return [
    "// Generated by the Tarex visual editor. Visual and non-visual changes here",
    "// update the graphical editor and preview when this file is saved.",
    "export default function GeneratedDesign() {",
    "  return (",
    `    <div data-tarex-root="1" style={{ background: ${jsxString(doc.background)} }}>`,
    `      <div data-tarex-canvas="1" style={{ position: "relative", width: ${doc.width}, height: ${doc.height}, overflow: "hidden" }}>`,
    ...elements,
    "      </div>",
    "    </div>",
    "  );",
    "}",
    "",
  ].join("\n");
}

function styleNumber(style: string, key: string): number | null {
  const match = style.match(new RegExp(`${key}:\\s*(-?\\d+(?:\\.\\d+)?)px`));
  return match ? Number(match[1]) : null;
}

function styleValue(style: string, key: string): string | null {
  const match = style.match(new RegExp(`${key}:\\s*([^;]+)`));
  return match ? unescapeHtml(match[1].trim()) : null;
}

function normalizeAlign(value: string | null | undefined, fallback: ElementAlign): ElementAlign {
  return value === "left" || value === "center" || value === "right" ? value : fallback;
}

function parseHtmlDesign(html: string): DesignDocument | null {
  const canvas = html.match(
    /<div[^>]*data-tarex-canvas="1"[^>]*style="([^"]*)"/,
  );
  if (!canvas) return null;
  const width = styleNumber(canvas[1], "width") ?? CANVAS_WIDTH;
  const height = styleNumber(canvas[1], "height") ?? CANVAS_HEIGHT;
  const body = html.match(/<body[^>]*style="([^"]*)"/);
  const background = body
    ? (styleValue(body[1], "background") ?? "#ffffff")
    : "#ffffff";
  const elements: DesignElement[] = [];
  const pattern =
    /<(?:button|input|div)\s+data-tarex-id="([^"]*)"\s+data-tarex-kind="([^"]*)"\s+data-tarex-label="([^"]*)"\s+style="([^"]*)"/g;
  for (const match of html.matchAll(pattern)) {
    const kind = ELEMENT_PALETTE.some((entry) => entry.kind === match[2])
      ? (match[2] as ElementKind)
      : null;
    if (!kind) continue;
    const style = match[4];
    const defaults = ELEMENT_DEFAULTS[kind];
    elements.push({
      id: unescapeHtml(match[1]),
      kind,
      label: unescapeHtml(match[3]),
      x: styleNumber(style, "left") ?? 0,
      y: styleNumber(style, "top") ?? 0,
      width: styleNumber(style, "width") ?? 120,
      height: styleNumber(style, "height") ?? 40,
      background: styleValue(style, "background") ?? "transparent",
      color: styleValue(style, "color") ?? "#111827",
      fontSize: styleNumber(style, "font-size") ?? 14,
      padding: styleNumber(style, "padding") ?? defaults.padding,
      align: normalizeAlign(styleValue(style, "text-align"), defaults.align),
    });
  }
  return { width, height, background, elements };
}

const JSX_STRING = /^("(?:\\.|[^"\\])*")$/;

function decodeJsxString(raw: string): string | null {
  const trimmed = raw.trim();
  if (!JSX_STRING.test(trimmed)) return null;
  try {
    const value = JSON.parse(trimmed);
    return typeof value === "string" ? value : null;
  } catch {
    return null;
  }
}

/** Parses a JSX style object literal (`key: value, ...`) into CSS-like pairs. Pure. */
export function parseJsxStyleObject(body: string): Record<string, string> {
  const out: Record<string, string> = {};
  const pattern = /([A-Za-z][A-Za-z0-9]*)\s*:\s*("(?:\\.|[^"\\])*"|-?\d+(?:\.\d+)?)/g;
  for (const match of body.matchAll(pattern)) {
    const raw = match[2];
    if (raw.startsWith('"')) {
      const decoded = decodeJsxString(raw);
      if (decoded !== null) out[match[1]] = decoded;
    } else {
      out[match[1]] = raw;
    }
  }
  return out;
}

function jsxNumber(style: Record<string, string>, key: string): number | null {
  const raw = style[key];
  if (raw === undefined) return null;
  const match = raw.match(/-?\d+(?:\.\d+)?/);
  return match ? Number(match[0]) : null;
}

function parseReactDesign(code: string): DesignDocument | null {
  const canvas = code.match(
    /<div[^>]*data-tarex-canvas="1"[^>]*style=\{\{([^}]*)\}\}/,
  );
  if (!canvas) return null;
  const canvasStyle = parseJsxStyleObject(canvas[1]);
  const width = jsxNumber(canvasStyle, "width") ?? CANVAS_WIDTH;
  const height = jsxNumber(canvasStyle, "height") ?? CANVAS_HEIGHT;
  let background = "#ffffff";
  const root = code.match(
    /<div[^>]*data-tarex-root="1"[^>]*style=\{\{([^}]*)\}\}/,
  );
  if (root) {
    const rootStyle = parseJsxStyleObject(root[1]);
    background = rootStyle.background ?? background;
  }
  const elements: DesignElement[] = [];
  const pattern =
    /<(?:button|input|div)\s+data-tarex-id=\{("(?:\\.|[^"\\])*")\}\s+data-tarex-kind=\{("(?:\\.|[^"\\])*")\}\s+data-tarex-label=\{("(?:\\.|[^"\\])*")\}\s+style=\{\{([^}]*)\}\}/g;
  for (const match of code.matchAll(pattern)) {
    const id = decodeJsxString(match[1]);
    const rawKind = decodeJsxString(match[2]);
    const label = decodeJsxString(match[3]);
    if (id === null || rawKind === null || label === null) continue;
    const kind = ELEMENT_PALETTE.some((entry) => entry.kind === rawKind)
      ? (rawKind as ElementKind)
      : null;
    if (!kind) continue;
    const style = parseJsxStyleObject(match[4]);
    const defaults = ELEMENT_DEFAULTS[kind];
    elements.push({
      id,
      kind,
      label,
      x: jsxNumber(style, "left") ?? 0,
      y: jsxNumber(style, "top") ?? 0,
      width: jsxNumber(style, "width") ?? 120,
      height: jsxNumber(style, "height") ?? 40,
      background: style.background ?? "transparent",
      color: style.color ?? "#111827",
      fontSize: jsxNumber(style, "fontSize") ?? 14,
      padding: jsxNumber(style, "padding") ?? defaults.padding,
      align: normalizeAlign(style.textAlign, defaults.align),
    });
  }
  return { width, height, background, elements };
}

/** Parses generated HTML or React code back into a design. Pure. */
export function codeToDesign(code: string): DesignDocument | null {
  if (!code.includes("data-tarex-canvas")) return null;
  if (code.includes("style={{")) return parseReactDesign(code);
  return parseHtmlDesign(code);
}

export type DesignHistory = {
  past: DesignDocument[];
  present: DesignDocument;
  future: DesignDocument[];
};

export function createHistory(present: DesignDocument): DesignHistory {
  return { past: [], present, future: [] };
}

export function commitHistory(
  history: DesignHistory,
  next: DesignDocument,
  limit = 100,
): DesignHistory {
  const past = [...history.past, history.present];
  if (past.length > limit) past.shift();
  return { past, present: next, future: [] };
}

export function undoHistory(history: DesignHistory): DesignHistory {
  const previous = history.past[history.past.length - 1];
  if (!previous) return history;
  return {
    past: history.past.slice(0, -1),
    present: previous,
    future: [history.present, ...history.future],
  };
}

export function redoHistory(history: DesignHistory): DesignHistory {
  const next = history.future[0];
  if (!next) return history;
  return {
    past: [...history.past, history.present],
    present: next,
    future: history.future.slice(1),
  };
}

export function updateElement(
  doc: DesignDocument,
  id: string,
  patch: Partial<DesignElement>,
): DesignDocument {
  return {
    ...doc,
    elements: doc.elements.map((element) =>
      element.id === id ? { ...element, ...patch } : element,
    ),
  };
}
