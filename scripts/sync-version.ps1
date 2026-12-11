#Requires -Version 5.1
<#
.SYNOPSIS
    Syncs apps/desktop/package.json's "version" to match the workspace
    Cargo.toml's [workspace.package] version - the single source of truth
    for a Namphar VC release (docs/roadmap.md Phase 7's versioning scheme,
    documented in docs/releases.md).

.DESCRIPTION
    tauri.conf.json has no "version" field of its own - Tauri reads it
    straight from Cargo.toml via Cargo workspace inheritance
    (apps/desktop/src-tauri/Cargo.toml's `version.workspace = true`), so
    that one is already consistent automatically. package.json has no such
    linkage, so this script keeps it in sync instead of relying on a human
    to remember to edit both files on every release.

    Run this after bumping the version in the workspace Cargo.toml, then
    run `cargo build` once so Cargo.lock's own entries for the workspace's
    internal crates pick up the new version too.

.EXAMPLE
    # 1. Edit the root Cargo.toml: [workspace.package] version = "0.2.0"
    # 2. ./scripts/sync-version.ps1
    # 3. cargo build
#>

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoTomlPath = Join-Path $repoRoot "Cargo.toml"
$packageJsonPath = Join-Path $repoRoot "apps\desktop\package.json"

$cargoToml = Get-Content $cargoTomlPath -Raw
if ($cargoToml -notmatch '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    throw "Could not find [workspace.package] version in $cargoTomlPath"
}
$version = $Matches[1]

$packageJson = Get-Content $packageJsonPath -Raw
$updated = $packageJson -replace '("version"\s*:\s*)"[^"]*"', "`${1}`"$version`""
if ($updated -eq $packageJson) {
    Write-Host "apps/desktop/package.json is already at $version"
} else {
    # Set-Content -Encoding utf8 writes a UTF-8 BOM on Windows PowerShell
    # 5.1, which breaks strict JSON parsers (e.g. Volta) reading
    # package.json afterward - write BOM-less UTF-8 directly instead.
    $utf8NoBom = New-Object System.Text.UTF8Encoding $false
    [System.IO.File]::WriteAllText($packageJsonPath, $updated, $utf8NoBom)
    Write-Host "Synced apps/desktop/package.json to $version"
}
