#Requires -Version 5.1
<#
.SYNOPSIS
    Takes a pg_dump backup of the Namphar VC Postgres database, for the
    self-hosted disaster-recovery need in docs/roadmap.md Phase 6
    ("Implement and test backup/restore procedures for the Postgres data
    store").

.DESCRIPTION
    Writes a timestamped custom-format backup (`pg_dump -F c` - compressed,
    and restorable selectively with pg_restore) into .\backups\, which is
    git-ignored since a backup contains real user data and password hashes.

    The dump is written to a temp file *inside* the Postgres container and
    pulled out with `docker cp`, rather than piped through PowerShell's
    stdout redirection, which is not reliable for binary data on Windows
    PowerShell (console encoding can corrupt the bytes).

    Resolves the running Postgres container via `docker compose ps -q
    postgres` rather than a hardcoded container name, since the actual
    container name depends on the Compose project name in effect (see the
    note in docs/architecture/deployment.md about this).

.PARAMETER ContainerName
    Name or ID of the Postgres container to back up, overriding the
    `docker compose ps -q postgres` auto-detection - needed if the running
    container was started under a different Compose project name than this
    checkout's docker-compose.yml declares (see the note in
    docs/architecture/deployment.md about this).

.EXAMPLE
    ./scripts/backup-postgres.ps1

.EXAMPLE
    ./scripts/backup-postgres.ps1 -ContainerName rusttalk-postgres-1
#>
param(
    [string]$ContainerName
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $containerId = $ContainerName
    if (-not $containerId) {
        $containerId = (docker compose ps -q postgres | Select-Object -First 1)
    }
    if (-not $containerId) {
        throw "No running 'postgres' service found under docker compose, and -ContainerName was not given. Start it first: docker compose up -d postgres"
    }

    $pgUser = $env:POSTGRES_USER
    $pgDb = $env:POSTGRES_DB
    $envFile = Join-Path $repoRoot ".env"
    if (Test-Path $envFile) {
        foreach ($line in Get-Content $envFile) {
            if (-not $pgUser -and $line -match '^POSTGRES_USER=(.+)$') { $pgUser = $Matches[1] }
            if (-not $pgDb -and $line -match '^POSTGRES_DB=(.+)$') { $pgDb = $Matches[1] }
        }
    }
    if (-not $pgUser) { $pgUser = "rusttalk" }
    if (-not $pgDb) { $pgDb = "rusttalk" }

    $backupDir = Join-Path $repoRoot "backups"
    if (-not (Test-Path $backupDir)) {
        New-Item -ItemType Directory -Path $backupDir | Out-Null
    }

    $timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
    $fileName = "namphar-vc-$timestamp.pgdump"
    $outFile = Join-Path $backupDir $fileName
    $containerPath = "/tmp/$fileName"

    Write-Host "Backing up database '$pgDb' (role '$pgUser') from container $containerId..."
    docker exec $containerId pg_dump -U $pgUser -d $pgDb -F c -f $containerPath
    if ($LASTEXITCODE -ne 0) { throw "pg_dump failed inside the container (exit $LASTEXITCODE)" }

    docker cp "${containerId}:${containerPath}" $outFile
    docker exec $containerId rm $containerPath

    $size = (Get-Item $outFile).Length
    Write-Host "Backup written to $outFile ($size bytes)."
} finally {
    Pop-Location
}
