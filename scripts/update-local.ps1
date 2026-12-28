# Update the local OpenIDEA Embedded Agent + linked plugin, then restart OpenIDEA.
#
# Run from a standalone PowerShell / Windows Terminal, NOT from a terminal inside
# OpenIDEA (stopping OpenIDEA would close that terminal and kill this script).
#
# Usage:
#   pwsh -File scripts\update-local.ps1            # use release-out + plugin\dist as-is
#   pwsh -File scripts\update-local.ps1 -Build     # rebuild Agent + plugin wasm first
#   pwsh -File scripts\update-local.ps1 -NoStart   # do not restart OpenIDEA
#   pwsh -File scripts\update-local.ps1 -NoStop    # IDE already closed manually
param(
    [switch]$Build,
    [switch]$NoStop,
    [switch]$NoStart,
    [string]$OpenIdeaExe = $env:OPENIDEA_EXE
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$pluginDir = Join-Path $repo "plugin"
$releaseDir = Join-Path $repo "release-out"
$agentSrc = Join-Path $releaseDir "openidea-embedded-agent-windows-x86_64.exe"
$agentDst = Join-Path $env:USERPROFILE ".cargo\bin\openidea-embedded-agent.exe"
$pluginWasm = Join-Path $pluginDir "dist\plugin.wasm"

if ($Build) {
    Write-Host "== Building Agent =="
    Push-Location $repo
    try {
        cargo build --release -p openidea-embedded-agent
        if ($LASTEXITCODE -ne 0) { throw "Agent build failed" }
    } finally { Pop-Location }
    New-Item -ItemType Directory -Force $releaseDir | Out-Null
    Copy-Item (Join-Path $repo "target\release\openidea-embedded-agent.exe") $agentSrc -Force
    # Keep the local release checksum list consistent with the newly staged agent.
    $sumsPath = Join-Path $releaseDir "SHA256SUMS.txt"
    if (Test-Path $sumsPath) {
        $newHash = (Get-FileHash $agentSrc -Algorithm SHA256).Hash.ToLower()
        $lines = Get-Content $sumsPath -Encoding UTF8 | ForEach-Object {
            if ($_ -match '^[0-9a-fA-F]{64}(\s+openidea-embedded-agent-windows-x86_64\.exe)$') {
                "$newHash$($Matches[1])"
            } else {
                $_
            }
        }
        $lines | Set-Content $sumsPath -Encoding ASCII
    }

    Write-Host "== Building plugin =="
    Push-Location $pluginDir
    try {
        cargo build --release --target wasm32-wasip2
        if ($LASTEXITCODE -ne 0) { throw "Plugin build failed" }
        New-Item -ItemType Directory -Force (Split-Path $pluginWasm) | Out-Null
        Copy-Item "target\wasm32-wasip2\release\openidea_embedded_plugin.wasm" $pluginWasm -Force
    } finally { Pop-Location }
}

if (-not (Test-Path $agentSrc)) { throw "Missing $agentSrc (build first or extract the release asset)" }
if (-not (Test-Path $pluginWasm)) { throw "Missing $pluginWasm (run with -Build or copy dist/plugin.wasm)" }

if (-not $NoStop) {
    Write-Host "== Stopping OpenIDEA / Agent =="
    Get-Process openidea, openidea-embedded-agent -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 800
}

Write-Host "== Installing Agent =="
$binDir = Split-Path $agentDst
New-Item -ItemType Directory -Force $binDir | Out-Null
Copy-Item $agentSrc $agentDst -Force

Write-Host "== Syncing external target packs and project templates =="
$targetsSrc = Join-Path $repo "targets"
$targetsDst = Join-Path $binDir "targets"
if (Test-Path $targetsSrc) {
    if (Test-Path $targetsDst) { Remove-Item $targetsDst -Recurse -Force }
    Copy-Item $targetsSrc $targetsDst -Recurse -Force
    Write-Host "Target packs: $targetsDst"
}
$templatesSrc = Join-Path $repo "templates"
$templatesDst = Join-Path $binDir "templates"
if (Test-Path $templatesSrc) {
    if (Test-Path $templatesDst) { Remove-Item $templatesDst -Recurse -Force }
    Copy-Item $templatesSrc $templatesDst -Recurse -Force
    Write-Host "Project templates: $templatesDst"
}

$srcHash = (Get-FileHash $agentSrc -Algorithm SHA256).Hash.ToLower()
$dstHash = (Get-FileHash $agentDst -Algorithm SHA256).Hash.ToLower()
if ($srcHash -ne $dstHash) { throw "Agent hash mismatch after copy: $srcHash != $dstHash" }
$agentItem = Get-Item $agentDst
Write-Host ("Agent: {0} ({1} bytes, sha256 {2})" -f $agentDst, $agentItem.Length, $dstHash)

# Linked developer plugin: make sure links.json points at this repository's plugin folder.
$pluginsDir = Join-Path $env:APPDATA "ai.l0ng.openidea\plugins"
New-Item -ItemType Directory -Force $pluginsDir | Out-Null
$linksPath = Join-Path $pluginsDir "links.json"
$paths = @()
if (Test-Path $linksPath) {
    try {
        $existing = Get-Content $linksPath -Raw | ConvertFrom-Json
        if ($existing -and $existing.paths) { $paths = @($existing.paths) }
    } catch { $paths = @() }
}
$resolvedPlugin = (Resolve-Path $pluginDir).Path
$already = $false
foreach ($p in $paths) {
    if ($p -and ((Resolve-Path $p -ErrorAction SilentlyContinue).Path -ieq $resolvedPlugin)) { $already = $true }
}
if (-not $already) { $paths += $resolvedPlugin }
@{ paths = $paths } | ConvertTo-Json | Set-Content $linksPath -Encoding utf8
Write-Host "Linked plugin: $resolvedPlugin"
Write-Host "Plugin wasm : $pluginWasm ($((Get-Item $pluginWasm).Length) bytes, $((Get-Item $pluginWasm).LastWriteTime.ToString('HH:mm:ss')))"

if (-not $NoStart) {
    if ($OpenIdeaExe -and (Test-Path $OpenIdeaExe)) {
        Write-Host "== Starting OpenIDEA =="
        Start-Process $OpenIdeaExe
    } else {
        Write-Host "OpenIDEA path not configured (set OPENIDEA_EXE or -OpenIdeaExe); start it manually."
    }
}

Write-Host ""
Write-Host "Done. After OpenIDEA starts:"
Write-Host "  1) Settings > Plugins > OpenIDEA Embedded > Permissions:"
Write-Host "     re-select process:openidea-embedded-agent (the Agent hash changed)."
Write-Host "  2) Open the Embedded tool window (or restart it) so the new web page loads."
