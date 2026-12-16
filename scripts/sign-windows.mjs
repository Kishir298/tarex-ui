#!/usr/bin/env node
// Sign one Windows executable with SignPath Foundation, for Tauri's
// `bundle.windows.signCommand`. Tauri calls this for every binary it produces;
// PE files (the app exe, sidecars, NSIS installer and uninstaller) are signed
// here, while MSI files are left to the installer signing step because they
// need the archive artifact configuration.
//
// Required environment:
//   SIGNPATH_API_TOKEN
//   SIGNPATH_ORGANIZATION_ID
//   SIGNPATH_PROJECT_SLUG
//   SIGNPATH_SIGNING_POLICY_SLUG
//   SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG (single PE artifact config)

import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { basename, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const BASE_HOST = "https://app.signpath.io/Api/v1";
const POLL_MS = 5_000;
const TIMEOUT_MS = 60 * 60_000;
const TERMINAL_FAILURES = ["failed", "denied", "canceled", "cancelled", "error"];

function field(value, ...keys) {
  if (!value || typeof value !== "object") return undefined;
  for (const key of keys) {
    if (value[key] !== undefined) return value[key];
  }
  const lower = Object.fromEntries(
    Object.entries(value).map(([k, v]) => [k.toLowerCase(), v]),
  );
  for (const key of keys) {
    const hit = lower[key.toLowerCase()];
    if (hit !== undefined) return hit;
  }
  return undefined;
}

function signingRequestId(payload, location) {
  const direct =
    field(payload, "signingRequestId", "id") ??
    (location ? location.split("/").filter(Boolean).pop() : undefined);
  if (!direct) {
    throw new Error("SignPath did not return a signing request id");
  }
  return String(direct);
}

export async function signWithSignPath(file, options = {}) {
  const token = options.token ?? process.env.SIGNPATH_API_TOKEN;
  const organization =
    options.organization ?? process.env.SIGNPATH_ORGANIZATION_ID;
  const project = options.project ?? process.env.SIGNPATH_PROJECT_SLUG;
  const policy = options.policy ?? process.env.SIGNPATH_SIGNING_POLICY_SLUG;
  const configuration =
    options.configuration ?? process.env.SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG;
  if (!token || !organization || !project || !policy || !configuration) {
    throw new Error(
      "SignPath signing is not configured (token, organization, project, policy and binary artifact configuration are required)",
    );
  }
  const base = `${BASE_HOST}/${organization}`;
  const headers = { Authorization: `Bearer ${token}` };
  const form = new FormData();
  form.set("ProjectSlug", project);
  form.set("SigningPolicySlug", policy);
  form.set("ArtifactConfigurationSlug", configuration);
  form.set("Description", `Tarex UI build: ${basename(file)}`);
  form.set(
    "Artifact",
    new Blob([readFileSync(file)], { type: "application/octet-stream" }),
    basename(file),
  );

  const submit = await fetch(`${base}/SigningRequests/SubmitWithArtifact`, {
    method: "POST",
    headers,
    body: form,
  });
  if (!submit.ok) {
    throw new Error(
      `SignPath submit failed (${submit.status}): ${await submit.text()}`,
    );
  }
  const payload = await submit.json().catch(() => null);
  const requestId = signingRequestId(payload, submit.headers.get("location"));

  const deadline = Date.now() + TIMEOUT_MS;
  let status = "";
  while (Date.now() < deadline) {
    const poll = await fetch(
      `${base}/SigningRequests/${encodeURIComponent(requestId)}`,
      { headers },
    );
    if (!poll.ok) {
      throw new Error(
        `SignPath status failed (${poll.status}): ${await poll.text()}`,
      );
    }
    const body = await poll.json().catch(() => null);
    status = String(field(body, "status") ?? "").toLowerCase();
    if (status === "completed") break;
    if (TERMINAL_FAILURES.includes(status)) {
      throw new Error(`SignPath request ${requestId} ended as ${status}`);
    }
    await new Promise((done) => setTimeout(done, options.pollMs ?? POLL_MS));
  }
  if (status !== "completed") {
    throw new Error(`SignPath request ${requestId} timed out`);
  }

  const download = await fetch(
    `${base}/SigningRequests/${encodeURIComponent(requestId)}/SignedArtifact`,
    { headers },
  );
  if (!download.ok) {
    throw new Error(
      `SignPath download failed (${download.status}): ${await download.text()}`,
    );
  }
  const signed = Buffer.from(await download.arrayBuffer());
  if (signed.length === 0) {
    throw new Error("SignPath returned an empty signed artifact");
  }
  const temporary = `${file}.signpath-tmp`;
  writeFileSync(temporary, signed);
  renameSync(temporary, file);
  return { requestId, bytes: signed.length };
}

async function main() {
  const target = process.argv[2];
  if (!target) {
    throw new Error("usage: sign-windows.mjs <path-to-binary>");
  }
  const file = resolve(target);
  // MSI installers are signed by the release workflow's archive request.
  if (!/\.exe$/i.test(file)) {
    console.log(`sign-windows: skipping ${basename(file)}`);
    return;
  }
  const result = await signWithSignPath(file);
  console.log(
    `sign-windows: signed ${basename(file)} (${result.bytes} bytes, request ${result.requestId})`,
  );
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main().catch((error) => {
    console.error(`sign-windows: ${error.message ?? error}`);
    process.exit(1);
  });
}
