#Requires -Version 5.1
<#
.SYNOPSIS
    Restores a pg_dump backup (see backup-postgres.ps1) into a Postgres
    container/database.

.DESCRIPTION
    Defaults to this repo's `docker compose` `postgres` service, for
    recovering the dev/self-hosted deployment in place. Pass -ContainerName
    (and usually -Database/-User) to target a different, e.g.
    freshly-provisioned, instance instead - this is how
    docs/roadmap.md Phase 6's acceptance criteria ("a documented backup is
    taken and successfully restored into a fresh deployment") gets
    rehearsed without touching the real data: stand up a disposable
    container with its own volume, restore into that, verify, then throw it
    away.

    Uses `pg_restore --clean --if-exists`, so restoring into an empty/fresh
    database is a no-op for the "clean" step and restoring back into an
    existing one for disaster recovery first tears down what's there.

.PARAMETER BackupFile
    Path to a .pgdump file produced by backup-postgres.ps1.

.PARAMETER ContainerName
    Name or ID of the target Postgres container. Defaults to the running
    docker compose `postgres` service.

.PARAMETER Database
    Target database name. Defaults to $env:POSTGRES_DB / .env's
    POSTGRES_DB / "rusttalk".

.PARAMETER User
    Postgres role to connect/restore as. Defaults similarly to "rusttalk".

.EXAMPLE
    # Restore the latest backup into the current dev stack (disaster recovery)
    ./scripts/restore-postgres.ps1 -BackupFile .\backups\namphar-vc-20261211-030000.pgdump

.EXAMPLE
    # Restore rehearsal into a separate, freshly-provisioned container
    docker run -d --name namphar-vc-restore-test `
        -e POSTGRES_USER=rusttalk -e POSTGRES_PASSWORD=change-me-dev-only -e POSTGRES_DB=rusttalk `
        postgres:16-alpine
    ./scripts/restore-postgres.ps1 -BackupFile .\backups\namphar-vc-20261211-030000.pgdump -ContainerName namphar-vc-restore-test
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BackupFile,

    [string]$ContainerName,

    [string]$Database,

    [string]$User
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $BackupFile)) {
    throw "Backup file not found: $BackupFile"
}
$BackupFile = (Resolve-Path $BackupFile).Path

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    if (-not $ContainerName) {
        $ContainerName = (docker compose ps -q postgres | Select-Object -First 1)
        if (-not $ContainerName) {
            throw "No running 'postgres' service found under docker compose, and -ContainerName was not given."
        }
    }

    if (-not $Database) {
        $Database = if ($env:POSTGRES_DB) { $env:POSTGRES_DB } else { "rusttalk" }
    }
    if (-not $User) {
        $User = if ($env:POSTGRES_USER) { $env:POSTGRES_USER } else { "rusttalk" }
    }

    $fileName = Split-Path -Leaf $BackupFile
    $containerPath = "/tmp/$fileName"

    Write-Host "Copying $BackupFile into container $ContainerName..."
    docker cp $BackupFile "${ContainerName}:${containerPath}"

    Write-Host "Restoring into database '$Database' (role '$User')..."
    docker exec $ContainerName pg_restore -U $User -d $Database --clean --if-exists --no-owner --no-privileges $containerPath
    $restoreExit = $LASTEXITCODE

    docker exec $ContainerName rm $containerPath

    # pg_restore exits non-zero on warnings (e.g. "role ... does not exist"
    # for --no-owner's skipped ALTER OWNER) even on an otherwise-successful
    # restore; a real failure instead produces no restored rows at all, which
    # the caller should verify with a row-count/spot-check query afterward.
    if ($restoreExit -ne 0) {
        Write-Warning "pg_restore exited with code $restoreExit - this can be only warnings (e.g. skipped ALTER OWNER). Verify the restored data before trusting it."
    } else {
        Write-Host "Restore completed with no errors."
    }
} finally {
    Pop-Location
}
