export type ElementKind =
  | "heading"
  | "text"
  | "button"
  | "input"
  | "image"
  | "container";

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
  Pick<DesignElement, "label" | "width" | "height" | "background" | "color" | "fontSize">
> = {
  heading: {
    label: "Heading",
    width: 220,
    height: 44,
    background: "transparent",
    color: "#111827",
    fontSize: 24,
  },
  text: {
    label: "Text paragraph",
    width: 220,
    height: 60,
    background: "transparent",
    color: "#374151",
    fontSize: 14,
  },
  button: {
    label: "Button",
    width: 120,
    height: 38,
    background: "#2563eb",
    color: "#ffffff",
    fontSize: 14,
  },
  input: {
    label: "Input",
    width: 220,
    height: 34,
    background: "#ffffff",
    color: "#111827",
    fontSize: 14,
  },
  image: {
    label: "Image",
    width: 160,
    height: 110,
    background: "#e5e7eb",
    color: "#6b7280",
    fontSize: 12,
  },
  container: {
    label: "Container",
    width: 240,
    height: 140,
    background: "#f3f4f6",
    color: "#111827",
    fontSize: 12,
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
export const DESIGN_CODE_FILE = "design.generated.html";

function unescapeHtml(value: string): string {
  return value
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

/** Renders the design as standalone HTML for the preview iframe and code editor. */
export function designToHtml(doc: DesignDocument): string {
  const parts = doc.elements.map((el) => {
    const base = `position:absolute;left:${el.x}px;top:${el.y}px;width:${el.width}px;height:${el.height}px;box-sizing:border-box;font-family:system-ui,sans-serif;font-size:${el.fontSize}px;color:${escapeHtml(el.color)};background:${escapeHtml(el.background)};`;
    const label = escapeHtml(el.label);
    const meta = ` data-tarex-id="${escapeHtml(el.id)}" data-tarex-kind="${el.kind}" data-tarex-label="${label}"`;
    switch (el.kind) {
      case "button":
        return `<button${meta} style="${base}border:0;border-radius:8px;cursor:pointer;">${label}</button>`;
      case "input":
        return `<input${meta} style="${base}border:1px solid #cbd5e1;border-radius:6px;padding:0 8px;" value="${label}" readonly />`;
      case "image":
        return `<div${meta} style="${base}display:flex;align-items:center;justify-content:center;border:1px dashed #9ca3af;border-radius:6px;">${label}</div>`;
      case "container":
        return `<div${meta} style="${base}border:1px solid #e5e7eb;border-radius:8px;padding:8px;">${label}</div>`;
      default:
        return `<div${meta} style="${base}white-space:pre-wrap;overflow:hidden;">${label}</div>`;
    }
  });
  return `<!doctype html><html><head><meta charset="utf-8" /></head><body style="margin:0;background:${escapeHtml(doc.background)};"><div data-tarex-canvas="1" style="position:relative;width:${doc.width}px;height:${doc.height}px;overflow:hidden;">${parts.join("")}</div></body></html>`;
}

function styleNumber(style: string, key: string): number | null {
  const match = style.match(new RegExp(`${key}:\\s*(-?\\d+(?:\\.\\d+)?)px`));
  return match ? Number(match[1]) : null;
}

function styleValue(style: string, key: string): string | null {
  const match = style.match(new RegExp(`${key}:\\s*([^;]+)`));
  return match ? unescapeHtml(match[1].trim()) : null;
}

/** Parses generated component code back into a design. Pure. */
export function codeToDesign(html: string): DesignDocument | null {
  if (!html.includes("data-tarex-canvas")) return null;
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
    });
  }
  return { width, height, background, elements };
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
