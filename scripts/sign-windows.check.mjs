import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { signWithSignPath } from "./sign-windows.mjs";

const root = fileURLToPath(new URL("..", import.meta.url));

test("release workflow wires the single-PE signing command", () => {
  const workflow = readFileSync(
    join(root, ".github/workflows/release.yml"),
    "utf8",
  ).replace(/\r\n/g, "\n");
  assert.match(workflow, /SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG/);
  assert.match(workflow, /sign-windows\.mjs/);
  assert.match(workflow, /bundle.*windows.*signCommand/);
  assert.match(
    workflow,
    /SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG[\s\S]*pnpm tauri build --ci/,
  );
});

test("single-PE artifact configuration signs PE files without archive rules", () => {
  const xml = readFileSync(
    join(root, ".github/signpath/windows-single-pe-artifact-configuration.xml"),
    "utf8",
  );
  assert.match(xml, /<artifact-configuration xmlns="http:\/\/signpath\.io\/artifact-configuration\/v1">/);
  assert.match(xml, /<pe-file>\s*<authenticode-sign \/>\s*<\/pe-file>/);
  assert.doesNotMatch(xml, /<zip-file|<directory|<glob/);
});

test("SignPath client submits one PE and downloads the signed file", async () => {
  const directory = mkdtempSync(join(tmpdir(), "tarex-signpath-"));
  const file = join(directory, "tarex-ui.exe");
  writeFileSync(file, "unsigned");
  const originalFetch = globalThis.fetch;
  const calls = [];
  globalThis.fetch = async (url, init = {}) => {
    calls.push({ url: String(url), init });
    if (String(url).endsWith("/SigningRequests/SubmitWithArtifact")) {
      return new Response("{}", {
        status: 200,
        headers: { location: "/Api/v1/org/SigningRequests/req-1" },
      });
    }
    if (String(url).endsWith("/SigningRequests/req-1")) {
      return new Response(JSON.stringify({ status: "Completed" }), { status: 200 });
    }
    if (String(url).endsWith("/SigningRequests/req-1/SignedArtifact")) {
      return new Response(Buffer.from("signed"), { status: 200 });
    }
    return new Response("not found", { status: 404 });
  };
  try {
    const result = await signWithSignPath(file, {
      token: "test-token",
      organization: "org",
      project: "proj",
      policy: "pol",
      configuration: "single-pe",
      pollMs: 0,
    });
    assert.equal(result.requestId, "req-1");
    assert.equal(result.bytes, 6);
    assert.equal(readFileSync(file, "utf8"), "signed");
    assert.equal(calls.length, 3);
    assert.equal(calls[0].init.method, "POST");
    const form = calls[0].init.body;
    assert.equal(form.get("ArtifactConfigurationSlug"), "single-pe");
    assert.equal(form.get("ProjectSlug"), "proj");
    assert.equal(form.get("SigningPolicySlug"), "pol");
    assert.ok(form.get("Artifact"));
  } finally {
    globalThis.fetch = originalFetch;
    rmSync(directory, { recursive: true, force: true });
  }
});

test("SignPath client refuses to sign without a binary configuration", async () => {
  await assert.rejects(
    () =>
      signWithSignPath("unused.exe", {
        token: "test-token",
        organization: "org",
        project: "proj",
        policy: "pol",
        configuration: "",
      }),
    /not configured/,
  );
});
