#Requires -Version 5.1
<#
.SYNOPSIS
    Exercises the Phase 1 auth flow (register, duplicate rejection, login,
    /me, refresh rotation, old-token rejection, logout, post-logout
    rejection) against a running namphar-vc-api-server, and fails loudly if
    any step doesn't behave as expected.

.EXAMPLE
    # In one terminal:
    cargo run -p namphar-vc-api-server

    # In another:
    ./scripts/smoke-test-auth.ps1
#>

param(
    [string]$BaseUrl = "http://127.0.0.1:8080/api/v1"
)

$ErrorActionPreference = "Stop"
$suffix = [guid]::NewGuid().ToString("N").Substring(0, 8)
$username = "smoketest_$suffix"
$email = "$username@example.com"
$password = "correct horse battery staple"

function Assert-StatusCode {
    param([int]$Expected, [int]$Actual, [string]$Step)
    if ($Actual -ne $Expected) {
        throw "FAIL [$Step]: expected HTTP $Expected, got $Actual"
    }
    Write-Host "OK   [$Step]: HTTP $Actual" -ForegroundColor Green
}

function Invoke-Api {
    param([string]$Method, [string]$Path, $Body, [string]$Token)
    $headers = @{}
    if ($Token) { $headers["Authorization"] = "Bearer $Token" }
    $uri = "$BaseUrl$Path"
    $params = @{ Uri = $uri; Method = $Method; Headers = $headers; UseBasicParsing = $true }
    if ($Body) {
        $params["Body"] = ($Body | ConvertTo-Json -Compress)
        $params["ContentType"] = "application/json"
    }
    try {
        $resp = Invoke-WebRequest @params
        return [pscustomobject]@{ StatusCode = [int]$resp.StatusCode; Content = $resp.Content }
    } catch [System.Net.WebException] {
        $errResp = $_.Exception.Response
        if ($null -eq $errResp) { throw "Request to $uri failed: $_" }
        $statusCode = [int]$errResp.StatusCode
        $stream = $errResp.GetResponseStream()
        $reader = New-Object System.IO.StreamReader($stream)
        $content = $reader.ReadToEnd()
        return [pscustomobject]@{ StatusCode = $statusCode; Content = $content }
    }
}

Write-Host "Running auth smoke test against $BaseUrl (user: $username)" -ForegroundColor Cyan

$resp = Invoke-Api -Method POST -Path "/auth/register" -Body @{ username = $username; email = $email; password = $password; display_name = "Smoke Test" }
Assert-StatusCode -Expected 200 -Actual $resp.StatusCode -Step "register"

$resp = Invoke-Api -Method POST -Path "/auth/register" -Body @{ username = $username; email = $email; password = $password; display_name = "Smoke Test" }
Assert-StatusCode -Expected 409 -Actual $resp.StatusCode -Step "duplicate register rejected"

$resp = Invoke-Api -Method POST -Path "/auth/login" -Body @{ username_or_email = $username; password = $password; device_name = "smoke-test"; platform = "other" }
Assert-StatusCode -Expected 200 -Actual $resp.StatusCode -Step "login"
$login = $resp.Content | ConvertFrom-Json

$resp = Invoke-Api -Method GET -Path "/auth/me" -Token $login.access_token
Assert-StatusCode -Expected 200 -Actual $resp.StatusCode -Step "me (authenticated)"

$resp = Invoke-Api -Method GET -Path "/auth/me"
Assert-StatusCode -Expected 401 -Actual $resp.StatusCode -Step "me (no token rejected)"

$resp = Invoke-Api -Method POST -Path "/auth/refresh" -Body @{ refresh_token = $login.refresh_token }
Assert-StatusCode -Expected 200 -Actual $resp.StatusCode -Step "refresh"
$refreshed = $resp.Content | ConvertFrom-Json

$resp = Invoke-Api -Method POST -Path "/auth/refresh" -Body @{ refresh_token = $login.refresh_token }
Assert-StatusCode -Expected 401 -Actual $resp.StatusCode -Step "old refresh token rejected after rotation"

$resp = Invoke-Api -Method POST -Path "/auth/logout" -Token $refreshed.access_token
Assert-StatusCode -Expected 200 -Actual $resp.StatusCode -Step "logout"

$resp = Invoke-Api -Method POST -Path "/auth/refresh" -Body @{ refresh_token = $refreshed.refresh_token }
Assert-StatusCode -Expected 401 -Actual $resp.StatusCode -Step "refresh rejected after logout"

Write-Host "`nAll auth smoke-test steps passed." -ForegroundColor Green
