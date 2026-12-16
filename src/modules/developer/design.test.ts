import { describe, expect, it } from "vitest";
import {
  commitHistory,
  createElement,
  createHistory,
  defaultDesign,
  designToHtml,
  isHtmlPath,
  parseDesign,
  redoHistory,
  undoHistory,
  updateElement,
} from "./design";

describe("developer design model", () => {
  it("creates elements with safe defaults", () => {
    const el = createElement("button", -10, 20);
    expect(el.x).toBe(0);
    expect(el.y).toBe(20);
    expect(el.kind).toBe("button");
    expect(el.width).toBeGreaterThan(0);
  });

  it("undo and redo walk the history stack", () => {
    const start = defaultDesign();
    const history = createHistory(start);
    const changed = updateElement(history.present, start.elements[0].id, {
      label: "Changed",
    });
    const afterCommit = commitHistory(history, changed);
    expect(afterCommit.present.elements[0].label).toBe("Changed");
    const undone = undoHistory(afterCommit);
    expect(undone.present.elements[0].label).toBe(start.elements[0].label);
    const redone = redoHistory(undone);
    expect(redone.present.elements[0].label).toBe("Changed");
    expect(undoHistory(createHistory(start)).present).toEqual(start);
  });

  it("rejects malformed persisted designs", () => {
    expect(parseDesign(null)).toBeNull();
    expect(parseDesign({ elements: "no" })).toBeNull();
    const parsed = parseDesign({
      width: 800,
      height: 600,
      background: "#000",
      elements: [
        { id: "a", kind: "heading", label: "Hi", x: 1, y: 2 },
        { id: "b", kind: "unknown", label: "skip" },
      ],
    });
    expect(parsed?.elements).toHaveLength(1);
    expect(parsed?.elements[0].label).toBe("Hi");
  });

  it("detects HTML file paths for preview", () => {
    expect(isHtmlPath("C:/codespace/index.html")).toBe(true);
    expect(isHtmlPath("C:/codespace/page.HTM")).toBe(true);
    expect(isHtmlPath("C:/codespace/app.tsx")).toBe(false);
    expect(isHtmlPath(null)).toBe(false);
  });

  it("escapes labels in preview HTML", () => {
    const doc = {
      ...defaultDesign(),
      elements: [createElement("text", 0, 0)],
    };
    doc.elements[0].label = "<script>alert(1)</script>";
    const html = designToHtml(doc);
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
  });
});
