import { describe, expect, it, vi } from "vitest";
import { suppressNativeContextMenu } from "./nativeContextMenu";

describe("native webview context menu guard", () => {
  it("suppresses the browser menu when no application menu handled the event", () => {
    const event = new Event("contextmenu", { cancelable: true });

    suppressNativeContextMenu(event as MouseEvent);

    expect(event.defaultPrevented).toBe(true);
  });

  it("leaves an application context menu event alone", () => {
    const preventDefault = vi.fn();

    suppressNativeContextMenu({
      defaultPrevented: true,
      preventDefault,
    });

    expect(preventDefault).not.toHaveBeenCalled();
  });
});
