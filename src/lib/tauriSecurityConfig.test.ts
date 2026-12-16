import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

/**
 * These are configuration invariants, not runtime checks. A CSP or capability
 * file can be loosened by a one-line edit that no Rust or React test notices,
 * so the security posture is pinned here next to the source.
 */
const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const tauriConf = JSON.parse(
  readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"),
) as {
  app: {
    security: {
      csp: string;
      assetProtocol: { enable: boolean; scope: string[] };
    };
  };
};

function directives(csp: string): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const part of csp.split(";")) {
    const [name, ...values] = part.trim().split(/\s+/).filter(Boolean);
    if (name) out.set(name, values);
  }
  return out;
}

describe("Content Security Policy", () => {
  const csp = directives(tauriConf.app.security.csp);

  it("keeps script and object execution closed", () => {
    expect(csp.get("object-src")).toEqual(["'none'"]);
    expect(csp.get("script-src")).toEqual(["'self'", "'wasm-unsafe-eval'"]);
    expect(csp.get("base-uri")).toEqual(["'self'"]);
    expect(csp.get("form-action")).toEqual(["'self'"]);
  });

  it("does not allow a wildcard or bare scheme in connect-src", () => {
    const connect = csp.get("connect-src") ?? [];
    expect(connect.length).toBeGreaterThan(0);
    expect(connect).not.toContain("*");
    expect(connect).not.toContain("http:");
    expect(connect).not.toContain("https:");
    expect(connect).not.toContain("ws:");
    expect(connect).not.toContain("wss:");
    expect(connect).toContain("https://api.openai.com");
  });

  it("keeps frame-src limited to the documented preview sources", () => {
    const frames = csp.get("frame-src") ?? [];
    const allowed = new Set([
      "'self'",
      "http:",
      "https:",
      "asset:",
      "https://asset.localhost",
    ]);
    for (const source of frames) expect(allowed.has(source)).toBe(true);
  });
});

describe("asset protocol", () => {
  it("is scoped to packaged resources instead of the filesystem", () => {
    expect(tauriConf.app.security.assetProtocol.enable).toBe(true);
    expect(tauriConf.app.security.assetProtocol.scope).toEqual([
      "$RESOURCE/**",
    ]);
  });
});

describe("Tauri capabilities", () => {
  const dir = join(root, "src-tauri", "capabilities");
  const capabilities = readdirSync(dir)
    .filter((name) => name.endsWith(".json"))
    .map(
      (name) =>
        JSON.parse(readFileSync(join(dir, name), "utf8")) as {
          identifier: string;
          windows?: string[];
          permissions: string[];
        },
    );

  it("never grants the renderer arbitrary path opening", () => {
    for (const capability of capabilities) {
      for (const permission of capability.permissions) {
        expect(permission).not.toBe("*");
        expect(permission).not.toBe("opener:allow-open-path");
        expect(permission.startsWith("shell:")).toBe(false);
      }
    }
  });

  it("keeps the main capability on the app windows only", () => {
    const main = capabilities.find((c) => c.identifier === "default");
    expect(main).toBeDefined();
    expect(main?.windows).toEqual(["main", "settings"]);
  });

  it("gives the developer window a narrow read and show capability", () => {
    const developer = capabilities.find((c) => c.identifier === "developer");
    expect(developer).toBeDefined();
    expect(developer?.windows).toEqual(["dev-codespace"]);
    expect(developer?.permissions).toEqual([
      "core:window:allow-show",
      "core:window:allow-close",
      "core:event:allow-listen",
      "core:event:allow-unlisten",
      "opener:default",
    ]);
    for (const permission of developer?.permissions ?? []) {
      expect(permission.startsWith("updater:")).toBe(false);
      expect(permission.startsWith("autostart:")).toBe(false);
      expect(permission.startsWith("clipboard-manager:")).toBe(false);
      expect(permission.startsWith("core:window:allow-destroy")).toBe(false);
    }
  });
});
