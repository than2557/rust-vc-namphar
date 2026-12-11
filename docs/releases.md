# Desktop releases

How a Namphar VC release is versioned, built, installed, updated, and
pointed at a deployment. Covers `docs/roadmap.md` Phase 7's acceptance
criteria for the desktop client.

## Versioning

The Cargo workspace's `[workspace.package] version` (root `Cargo.toml`) is
the single source of truth for the desktop app's version. Tauri reads it
automatically — `apps/desktop/src-tauri/Cargo.toml` inherits it via
`version.workspace = true`, and `tauri.conf.json` has no `version` field of
its own, so the installer metadata, window title bar, and `tauri info`
output all agree with it without further wiring.

`apps/desktop/package.json` has no such inheritance from Cargo, so
[`scripts/sync-version.ps1`](../scripts/sync-version.ps1) keeps it in step.

To cut a release:

```powershell
# 1. Edit the root Cargo.toml: [workspace.package] version = "0.2.0"
./scripts/sync-version.ps1
cargo build
```

```powershell
git add Cargo.toml Cargo.lock apps/desktop/package.json
git commit -m "Release v0.2.0"
git tag v0.2.0
git push origin main v0.2.0
```

Pushing a `v*.*.*` tag is what triggers CI to build and publish the release
(see below) — nothing else does.

## Installer formats

`tauri.conf.json`'s `bundle.targets` locks the build to four formats, two
per desktop OS this project supports:

| Platform | Format | Use when |
| --- | --- | --- |
| Windows | **MSI** | Installing under a managed/enterprise environment (Group Policy, `msiexec` silent install) |
| Windows | **NSIS** (`.exe`) | A normal user's one-click, double-click install |
| Linux | **DEB** | Debian/Ubuntu and derivatives, via `apt`/`dpkg` |
| Linux | **AppImage** | Any other Linux distro, or no root/package-manager access |

Either installer on a given OS reaches the same app — pick whichever fits
your environment, there's no feature difference between them.

Windows installers bundle their own WebView2 bootstrapper, so a clean
Windows machine with no WebView2 runtime present still installs and launches
correctly (WebView2 ships in Windows 11 and recent Windows 10 updates by
default; the installer fetches it if missing).

### Installing

- **Windows (MSI):** download `Namphar-VC_<version>_x64_en-US.msi` from the
  release, double-click, follow the wizard.
- **Windows (NSIS):** download `Namphar-VC_<version>_x64-setup.exe`,
  double-click, follow the wizard.
- **Linux (DEB):** `sudo dpkg -i namphar-vc_<version>_amd64.deb` (or open it
  in your distro's package-install UI).
- **Linux (AppImage):** download `namphar-vc_<version>_amd64.AppImage`,
  `chmod +x` it, run it directly — no installation step.

All four land you on the same first-run screen: **Connect to a server**
(see below), then the login screen.

## Auto-update

The installed client checks GitHub Releases for a newer version
(`https://github.com/than2557/rust-vc-namphar/releases/latest/download/latest.json`,
published by CI alongside every tagged release) once per launch. If a newer
version is available, a banner appears at the top of the window:

> Namphar VC 0.2.0 is available. [Restart & update]

Clicking **Restart & update** downloads the new installer payload, verifies
its signature against the public key embedded in `tauri.conf.json`,
installs it in place, and relaunches the app — no manual reinstall, no
visiting a download page. If the update can't be reached (offline, no
releases published yet) the banner simply doesn't appear; this is never
surfaced as an error for a routine background check.

This requires each release to be signed when it's built. CI holds the
private signing key as a GitHub Actions secret (`TAURI_SIGNING_PRIVATE_KEY`)
— see [CI/CD](#cicd) below. The key itself was generated once via
`npx tauri signer generate`; it is not stored in this repository.

## Server onboarding (self-hosting operators)

The desktop client is not compiled against a fixed backend URL — the same
installer works against anyone's self-hosted deployment. On first run (or
after clicking **Not your server? Connect to a different one** on the login
screen), the client shows a **Connect to a server** screen
([`ServerOnboardingScreen.tsx`](../apps/desktop/src/features/onboarding/ServerOnboardingScreen.tsx)):

1. The user types the deployment's address (e.g. `vc.example.com`, or a
   bare host — `https://` is assumed if no scheme is given).
2. The client calls that server's `/health` endpoint to confirm it's
   reachable before committing to it.
3. On success, the address is normalized to the `.../api/v1` base the app's
   services expect and persisted in local storage. The client then proceeds
   to the normal login/register screen against that server.

This is per-install, local, persistent state — reinstalling or updating the
app doesn't clear it, but "Connect to a different one" lets a user repoint
their client without reinstalling.

Operators distributing a self-hosted deployment to their users just need to
tell them the server's address (e.g. `vc.your-company.com`); no client
rebuild or custom installer is needed for different deployments.

For local development against a `cargo run -p namphar-vc-api-server`
instance, `apps/desktop/.env.development` sets a convenience default
(`VITE_DEFAULT_API_URL`) so `npm run dev` skips onboarding — this file is
only read by Vite's dev mode, never by a production build, so no backend
origin is ever baked into a real installer.

## CI/CD

[`​.github/workflows/release.yml`](../.github/workflows/release.yml) runs on
every `v*.*.*` tag push:

1. **Test job** (Ubuntu): spins up Postgres, runs migrations, then
   `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace`,
   and the frontend's `typecheck`/`lint`/`build`. The build job only starts
   if this passes.
2. **Build job** (Windows + Ubuntu matrix): runs
   [`tauri-apps/tauri-action`](https://github.com/tauri-apps/tauri-action),
   which bundles whichever of `tauri.conf.json`'s four locked targets apply
   to that runner's OS (MSI + NSIS on Windows, AppImage + DEB on Ubuntu),
   signs the updater artifacts with the `TAURI_SIGNING_PRIVATE_KEY` secret,
   and attaches all of it — plus a `latest.json` update manifest — to a
   **draft** GitHub Release named after the tag.

A draft release lets a maintainer review the artifacts before publishing;
publishing the draft is what makes `latest.json` live at the `/latest/`
URL the installed clients' auto-updater polls.

### Required repository secrets

| Secret | Value |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | Contents of the private half of the updater signing keypair (`npx tauri signer generate`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | The key's password, if one was set when generating it (this project's key has none, so this secret can be left unset) |

`GITHUB_TOKEN` is supplied automatically by Actions and needs no setup.
