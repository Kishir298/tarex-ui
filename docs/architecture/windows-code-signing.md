# Windows code signing

Tarex UI signs its Windows installers (NSIS `.exe` and `.msi`) with Authenticode
through the [SignPath Foundation](https://signpath.org/) open-source program. The
release workflow (`.github/workflows/release.yml`) does this only when the signing
configuration is present, so builds and pull requests work without credentials.

## Why SignPath

The upstream projects this fork descends from ship unsigned Windows installers.
Unsigned installers trigger SmartScreen warnings, and Windows Smart App Control
silently blocks them (`os error 4551`, status `0xC0E90002`). SignPath Foundation
provides free code signing for OSS projects; its signatures chain to a public CA
and are timestamped.

## Ordering in the build

Smart App Control blocks the installed app executable when it is unsigned,
even if the installer itself is signed. Tauri's `bundle.windows.signCommand`
signs the app binary, sidecars, NSIS installer and uninstaller during the
build, before they are packaged. The separate installer request below still
signs the MSI (and re-signs the NSIS installer) as one archive.

1. When the signing variables are present, the workflow builds with
   `signCommand` set to `node ../scripts/sign-windows.mjs %1`. The script
   uploads each PE file to SignPath using
   `.github/signpath/windows-single-pe-artifact-configuration.xml`, waits for
   completion and writes the signed bytes back. MSI files are skipped here.
2. `pnpm tauri build` produces `Tarex UI_<version>_x64-setup.exe` and
   `Tarex UI_<version>_x64_en-US.msi`.
3. The workflow copies them to stable names (`tarex-setup.exe`, `tarex.msi`),
   uploads them as one workflow artifact, and submits it to SignPath.
4. SignPath returns signed copies; the workflow overwrites the bundle files and
   verifies each with `Get-AuthenticodeSignature` (`Status` must be `Valid`).
5. `collect` copies the signed bytes into `release-assets` and computes the Tauri
   updater signature over the final bytes.

Step 5 must stay last: any Authenticode signing after the Tauri updater signature
would invalidate it. Tauri's signing step overwrites the `.sig` produced during
bundling, so the stale signature from step 1 is never published.

## Repository configuration

Add these repository variables (`Settings → Secrets and variables → Actions → Variables`):

| Variable | Value |
| --- | --- |
| `SIGNPATH_ORGANIZATION_ID` | SignPath organization UUID |
| `SIGNPATH_PROJECT_SLUG` | Project slug created for Tarex UI |
| `SIGNPATH_SIGNING_POLICY_SLUG` | Signing policy slug, e.g. `release-signing` |
| `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG` | Artifact configuration slug for the installer ZIP |
| `SIGNPATH_BINARY_ARTIFACT_CONFIGURATION_SLUG` | Artifact configuration slug for single PE files signed by `signCommand` (create it from `.github/signpath/windows-single-pe-artifact-configuration.xml`) |

And this repository secret:

| Secret | Value |
| --- | --- |
| `SIGNPATH_API_TOKEN` | API token for a user with submitter permission on the project and signing policy |

Signing is skipped unless `SIGNPATH_API_TOKEN` and `SIGNPATH_ORGANIZATION_ID` are
non-empty. When they are set, a failed signing request fails the build instead of
publishing unsigned installers, and the release notes state that the Windows
installers are signed.

## SignPath project setup

1. Apply for the project at <https://signpath.org/> and wait for approval.
2. In SignPath, add the predefined **GitHub.com** trusted build system to the
   organization and link it to the Tarex UI project.
3. Install the SignPath GitHub App on the repository (required for audit-log
   evaluation and origin checks).
4. Create an artifact configuration from
   [`.github/signpath/windows-artifact-configuration.xml`](../.github/signpath/windows-artifact-configuration.xml).
   Its root is a `<zip-file>` because `actions/upload-artifact` stores the
   installers as a ZIP; the leaf paths must stay `tarex-setup.exe` and
   `tarex.msi`. Create a second configuration from
   [`.github/signpath/windows-single-pe-artifact-configuration.xml`](../.github/signpath/windows-single-pe-artifact-configuration.xml)
   for the single-file `signCommand` uploads.
5. Use a signing policy that requires manual approval for releases if desired;
   the workflow waits up to 3600 seconds for a signing request to complete.

GitHub-hosted runners are required for OSS signing; the release workflow already
uses `windows-latest`.

## Verification

- CI: the `Verify Windows Authenticode signatures` step fails the build unless
  both installers return `Status = Valid`, and logs the signer subject.
- Locally, on a published installer:

  ```powershell
  Get-AuthenticodeSignature .\Tarex-UI-x86_64-pc-windows-msvc.exe | Format-List Status, SignerCertificate
  ```

  or with the Windows SDK:

  ```sh
  signtool verify /pa /v Tarex-UI-x86_64-pc-windows-msvc.exe
  ```

Signing does not remove SmartScreen reputation warnings for a new publisher, and
it does not notarize macOS builds. Windows Smart App Control must not be disabled
on a developer machine to build the app; use CI for release builds.

## Fallbacks

- **Azure Trusted Signing / Artifact Signing**: replace the SignPath steps with
  `azure/trusted-signing-action`, keeping the same position before `collect`.
- **Traditional certificate**: import a PFX and set Tauri's `signCommand` or pass
  the certificate thumbprint, again before `collect`.
- **No signing**: omit the variables; installers are published unsigned and the
  release notes say so.
