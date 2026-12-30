# Build, pack and stage a release of OpenIDEA Embedded.
#
# Run from a standalone PowerShell (not from an OpenIDEA terminal). On Windows,
# Linux Agent and signed plugin packing require WSL; see PUBLISHING.md.
#
# Usage:
#   pwsh -File scripts\release.ps1 -Version 0.2.3
#   pwsh -File scripts\release.ps1 -Version 0.2.3 -SkipVerify
#   pwsh -File scripts\release.ps1 -Version 0.2.2 -ReleaseDir D:\tmp\release-test -SkipVerify
#   pwsh -File scripts\release.ps1 -Version 0.2.2 -ReleaseDir D:\tmp\release-test -SkipVerify `
#       -PluginCliGz "$env:TEMP\opencode\openidea-plugin-linux-x86_64.gz"
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+$')]
    [string]$Version,

    [string]$ReleaseDir = '',
    [string]$WslDistro = 'Debian',
    [string]$WslUser = 'root',
    [string]$WslPluginCli = '/tmp/openidea-plugin-linux-x86_64',
    [string]$PluginCliGz = '',
    [string]$KeyPath = '',
    [switch]$SkipLinux,
    [switch]$SkipVerify,
    [switch]$AllowDirty
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$repo = Split-Path -Parent $PSScriptRoot
if (-not $PSBoundParameters.ContainsKey('ReleaseDir') -or -not $ReleaseDir) {
    $ReleaseDir = Join-Path $repo 'release-out'
}
$ReleaseDir = [System.IO.Path]::GetFullPath($ReleaseDir)
if (-not $PSBoundParameters.ContainsKey('KeyPath') -or -not $KeyPath) {
    $KeyPath = Join-Path $repo '.release-keys\wjsxgd.key'
}
$KeyPath = [System.IO.Path]::GetFullPath($KeyPath)
$pluginDir = Join-Path $repo 'plugin'
$isDefaultReleaseDir = ($ReleaseDir.TrimEnd('\', '/') -ieq (Join-Path $repo 'release-out').TrimEnd('\', '/'))

function Write-Step([string]$Text) {
    Write-Host ""
    Write-Host "== $Text ==" -ForegroundColor Cyan
}

function Invoke-Checked([string]$Program, [string[]]$Arguments, [string]$WorkingDirectory = '') {
    Push-Location
    try {
        if ($WorkingDirectory) { Set-Location -LiteralPath $WorkingDirectory }
        & $Program @Arguments
        if ($LASTEXITCODE -ne 0) {
            throw "$Program $($Arguments -join ' ') failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

function Read-Utf8([string]$Path) {
    return [System.IO.File]::ReadAllText($Path, [System.Text.Encoding]::UTF8)
}

function Write-Utf8([string]$Path, [string]$Text) {
    [System.IO.File]::WriteAllText($Path, $Text, [System.Text.UTF8Encoding]::new($false))
}

function Convert-ToWslPath([string]$Path) {
    $full = [System.IO.Path]::GetFullPath($Path)
    if ($full -match '^([A-Za-z]):\\(.*)$') {
        return '/mnt/' + $Matches[1].ToLowerInvariant() + '/' + ($Matches[2] -replace '\\', '/')
    }
    return $full -replace '\\', '/'
}

function Get-Sha256([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

# 1) Version consistency / bump.
Write-Step "Version $Version"
$rootCargoPath = Join-Path $repo 'Cargo.toml'
$pluginCargoPath = Join-Path $pluginDir 'Cargo.toml'
$manifestPath = Join-Path $pluginDir 'plugin.toml'
$pluginLockPath = Join-Path $pluginDir 'Cargo.lock'
$rootLockPath = Join-Path $repo 'Cargo.lock'
$currentVersion = [regex]::Match(
    (Read-Utf8 $rootCargoPath),
    '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"'
).Groups[1].Value
if (-not $currentVersion) { throw "Cannot read workspace version from $rootCargoPath" }

if ($currentVersion -ne $Version) {
    if (-not $AllowDirty) {
        $dirty = @(& git -C $repo status --porcelain)
        if ($LASTEXITCODE -ne 0) { throw "git status failed" }
        if ($dirty.Count -gt 0) {
            throw "Working tree is dirty; commit or stash changes before bumping the version (or pass -AllowDirty)."
        }
    }
    Write-Host "Updating version $currentVersion -> $Version"

    $text = Read-Utf8 $rootCargoPath
    $text = [regex]::Replace($text, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"")
    Write-Utf8 $rootCargoPath $text

    foreach ($path in @($pluginCargoPath, $manifestPath)) {
        $text = Read-Utf8 $path
        $text = [regex]::Replace($text, '(?m)^version\s*=\s*"[^"]+"', "version = `"$Version`"")
        Write-Utf8 $path $text
    }

    $text = Read-Utf8 $pluginLockPath
    $text = [regex]::Replace(
        $text,
        '(?ms)(name = "openidea-embedded-plugin"\r?\nversion = ")[^"]+(")',
        { param($m) $m.Groups[1].Value + $Version + $m.Groups[2].Value }
    )
    Write-Utf8 $pluginLockPath $text

    # Root workspace members inherit workspace.package version; keep their
    # lockfile entries in sync so `cargo --locked` succeeds on the bumped tree.
    $text = Read-Utf8 $rootLockPath
    foreach ($packageName in @('openidea-embedded-agent', 'embedded-protocol')) {
        $pattern = '(?ms)(name = "' + [regex]::Escape($packageName) + '"\r?\nversion = ")[^"]+(")'
        $text = [regex]::Replace(
            $text,
            $pattern,
            { param($m) $m.Groups[1].Value + $Version + $m.Groups[2].Value }
        )
    }
    Write-Utf8 $rootLockPath $text

    # Current-release references in the top-level docs and specification.
    # Review `git diff` afterwards: only bounded version tokens are replaced.
    $oldVersionPattern = "(?<![\d.])" + [regex]::Escape($currentVersion) + "(?!\d|\.\d)"
    foreach ($name in @('README.md', 'README.zh-CN.md', 'docs\SPECIFICATION.md')) {
        $path = Join-Path $repo $name
        if (Test-Path -LiteralPath $path) {
            $text = Read-Utf8 $path
            $text = [regex]::Replace($text, $oldVersionPattern, $Version)
            Write-Utf8 $path $text
        }
    }
    Write-Host "Version files updated. Review git diff, then update PUBLISHING.md hashes/notes after staging (the script prints them below)."
} else {
    Write-Host "Already at version $Version."
}

New-Item -ItemType Directory -Force -Path $ReleaseDir | Out-Null
if ($isDefaultReleaseDir) {
    New-Item -ItemType Directory -Force -Path (Join-Path $ReleaseDir 'registry\plugins'), (Join-Path $ReleaseDir 'registry\publishers') | Out-Null
}

# 1b) 3-digit build number: every release build increments the fourth version segment.
Write-Step "Build number"
$buildNumberPath = Join-Path $repo 'BUILD_NUMBER'
if (-not (Test-Path -LiteralPath $buildNumberPath)) {
    Write-Utf8 $buildNumberPath "000`n"
}
$currentBuildText = (Read-Utf8 $buildNumberPath).Trim()
if ($currentBuildText -notmatch '^\d{1,3}$') {
    throw "BUILD_NUMBER must be 1-3 digits, got: $currentBuildText"
}
$nextBuild = (([int]$currentBuildText + 1) % 1000)
$buildLabel = '{0:D3}' -f $nextBuild
Write-Utf8 $buildNumberPath ($buildLabel + "`n")
Write-Host "Build version: $Version.$buildLabel (BUILD_NUMBER=$buildLabel)"

# 2) Agent: tests + Windows release build.
Write-Step "Agent tests + Windows release build"
Invoke-Checked 'cargo' @('test', '--workspace', '--locked') $repo
Invoke-Checked 'cargo' @('build', '--release', '--locked', '-p', 'openidea-embedded-agent') $repo
$winAgentSrc = Join-Path $repo 'target\release\openidea-embedded-agent.exe'
if (-not (Test-Path -LiteralPath $winAgentSrc)) { throw "Missing Windows Agent build: $winAgentSrc" }
$winAgentOut = Join-Path $ReleaseDir 'openidea-embedded-agent-windows-x86_64.exe'
Copy-Item -LiteralPath $winAgentSrc -Destination $winAgentOut -Force

# 3) Plugin: tests + wasm build.
Write-Step "Plugin tests + wasm build"
Invoke-Checked 'cargo' @('test', '--release', '--locked') $pluginDir
Invoke-Checked 'cargo' @('build', '--release', '--locked', '--target', 'wasm32-wasip2') $pluginDir
$wasmSrc = Join-Path $pluginDir 'target\wasm32-wasip2\release\openidea_embedded_plugin.wasm'
New-Item -ItemType Directory -Force -Path (Join-Path $pluginDir 'dist') | Out-Null
Copy-Item -LiteralPath $wasmSrc -Destination (Join-Path $pluginDir 'dist\plugin.wasm') -Force

# 4) Linux Agent via WSL + signed plugin pack via WSL CLI.
$linuxAgentOut = Join-Path $ReleaseDir 'openidea-embedded-agent-linux-x86_64'
$pluginPackageName = "wjsxgd.embedded-$Version.oiplugin"
$pluginPackageOut = Join-Path $ReleaseDir $pluginPackageName
if (-not $SkipLinux) {
    Write-Step "Linux release Agent (WSL: $WslDistro)"
    $repoWsl = Convert-ToWslPath $repo
    $linuxAgentOutWsl = Convert-ToWslPath $linuxAgentOut
    $shell = @"
set -e
cd '$repoWsl'
export PATH="`$HOME/.cargo/bin:`$PATH"
CARGO_TARGET_DIR=/tmp/embedded-target-linux cargo build --release --locked -p openidea-embedded-agent
cp /tmp/embedded-target-linux/release/openidea-embedded-agent '$linuxAgentOutWsl'
"@
    & wsl -d $WslDistro -u $WslUser -e sh -lc $shell
    if ($LASTEXITCODE -ne 0) { throw "Linux Agent build in WSL failed" }
    if (-not (Test-Path -LiteralPath $linuxAgentOut)) { throw "Missing Linux Agent output: $linuxAgentOut" }

    Write-Step "Signed plugin package (WSL CLI)"
    if (-not (Test-Path -LiteralPath $KeyPath)) { throw "Missing signing key: $KeyPath" }
    $keyWsl = Convert-ToWslPath $KeyPath
    $pluginDirWsl = Convert-ToWslPath $pluginDir
    $pluginOutWsl = Convert-ToWslPath $pluginPackageOut
    $pluginCliGzWsl = ''
    if ($PluginCliGz) {
        $pluginCliGzFull = [System.IO.Path]::GetFullPath($PluginCliGz)
        if (-not (Test-Path -LiteralPath $pluginCliGzFull)) { throw "Missing plugin CLI archive: $pluginCliGzFull" }
        $pluginCliGzWsl = Convert-ToWslPath $pluginCliGzFull
    }
    $shellPack = @"
set -e
cd '$pluginDirWsl'
if [ ! -x '$WslPluginCli' ] && [ -n '$pluginCliGzWsl' ]; then
  mkdir -p "`$(dirname '$WslPluginCli')"
  cp '$pluginCliGzWsl' '$WslPluginCli.gz'
  gunzip -f '$WslPluginCli.gz'
  chmod +x '$WslPluginCli'
fi
if [ ! -x '$WslPluginCli' ]; then
  echo "openidea-plugin CLI not found at $WslPluginCli (pass -PluginCliGz to stage it)" >&2
  exit 127
fi
'$WslPluginCli' pack . --key '$keyWsl' --publisher wjsxgd --out '$pluginOutWsl'
'$WslPluginCli' check '$pluginOutWsl'
"@
    & wsl -d $WslDistro -u $WslUser -e sh -lc $shellPack
    if ($LASTEXITCODE -ne 0) { throw "Signed plugin pack in WSL failed" }
    if (-not (Test-Path -LiteralPath $pluginPackageOut)) { throw "Missing plugin package output: $pluginPackageOut" }
} else {
    Write-Host "Skipping Linux Agent and signed package (SkipLinux)."
}

# 5) External target packs + project templates zip (contents at root:
#    targets files and templates files are kept in separate archives so they can
#    be unpacked beside the Agent as sibling `targets/` and `templates/` folders).
Write-Step "Target packs zip"
Add-Type -AssemblyName System.IO.Compression.FileSystem
$targetsZip = Join-Path $ReleaseDir "openidea-embedded-targets-$Version.zip"
if (Test-Path -LiteralPath $targetsZip) { Remove-Item -LiteralPath $targetsZip -Force }
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    (Join-Path $repo 'targets'),
    $targetsZip,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $false
)
Write-Step "Project templates zip"
$templatesZip = Join-Path $ReleaseDir "openidea-embedded-templates-$Version.zip"
if (Test-Path -LiteralPath $templatesZip) { Remove-Item -LiteralPath $templatesZip -Force }
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    (Join-Path $repo 'templates'),
    $templatesZip,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $false
)

# 5b) Combined one-download bundles: Agent + plugin + targets + templates + INSTALL.md.
$windowsBundleName = "openidea-embedded-bundle-$Version-windows-x64.zip"
$linuxBundleName = "openidea-embedded-bundle-$Version-linux-x64.zip"
$bundleInstallSrc = Join-Path $repo 'docs\BUNDLE_INSTALL.md'
if (-not (Test-Path -LiteralPath $bundleInstallSrc)) { throw "Missing bundle install guide: $bundleInstallSrc" }
function New-EmbeddedBundle([string]$BundlePath, [string]$AgentAsset, [bool]$WindowsBundle) {
    if (-not (Test-Path -LiteralPath (Join-Path $ReleaseDir $AgentAsset))) {
        throw "Missing Agent asset for bundle: $AgentAsset"
    }
    $stage = Join-Path ([System.IO.Path]::GetTempPath()) ("openidea-bundle-" + [guid]::NewGuid().ToString('N'))
    try {
        New-Item -ItemType Directory -Force -Path $stage | Out-Null
        Copy-Item -LiteralPath (Join-Path $ReleaseDir $AgentAsset) -Destination (Join-Path $stage $AgentAsset) -Force
        Copy-Item -LiteralPath $pluginPackageOut -Destination (Join-Path $stage $pluginPackageName) -Force
        Copy-Item -LiteralPath (Join-Path $repo 'targets') -Destination (Join-Path $stage 'targets') -Recurse -Force
        Copy-Item -LiteralPath (Join-Path $repo 'templates') -Destination (Join-Path $stage 'templates') -Recurse -Force
        Copy-Item -LiteralPath $bundleInstallSrc -Destination (Join-Path $stage 'INSTALL.md') -Force
        if (Test-Path -LiteralPath $BundlePath) { Remove-Item -LiteralPath $BundlePath -Force }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [System.IO.Compression.ZipFile]::CreateFromDirectory(
            $stage,
            $BundlePath,
            [System.IO.Compression.CompressionLevel]::Optimal,
            $false
        )
        $kind = if ($WindowsBundle) { 'Windows x64' } else { 'Linux x64' }
        Write-Host "Bundle ($kind): $BundlePath"
    } finally {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$bundleAssets = @()
if (Test-Path -LiteralPath $pluginPackageOut) {
    Write-Step "Combined installation bundles"
    $windowsBundleOut = Join-Path $ReleaseDir $windowsBundleName
    New-EmbeddedBundle $windowsBundleOut 'openidea-embedded-agent-windows-x86_64.exe' $true
    $bundleAssets += $windowsBundleName
    $linuxBundlePath = Join-Path $ReleaseDir $linuxBundleName
    if (Test-Path -LiteralPath $linuxAgentOut) {
        New-EmbeddedBundle $linuxBundlePath 'openidea-embedded-agent-linux-x86_64' $false
        $bundleAssets += $linuxBundleName
    } else {
        Write-Host "Skipping Linux bundle (Linux Agent not staged)."
    }
} else {
    Write-Host "Skipping combined bundles (plugin package not staged; run without -SkipLinux or provide the .oiplugin)."
}

# 6) SHA256SUMS and registry entry.
Write-Step "SHA256SUMS.txt"
$assets = [ordered]@{}
$assetFiles = @(
    $pluginPackageName,
    "openidea-embedded-targets-$Version.zip",
    "openidea-embedded-templates-$Version.zip",
    'openidea-embedded-agent-windows-x86_64.exe',
    'openidea-embedded-agent-linux-x86_64'
)
if ($SkipLinux) {
    $assetFiles = @($pluginPackageName, "openidea-embedded-targets-$Version.zip", "openidea-embedded-templates-$Version.zip", 'openidea-embedded-agent-windows-x86_64.exe') | Where-Object {
        Test-Path -LiteralPath (Join-Path $ReleaseDir $_)
    }
}
$assetFiles += $bundleAssets
$lines = @()
foreach ($name in $assetFiles) {
    $path = Join-Path $ReleaseDir $name
    if (-not (Test-Path -LiteralPath $path)) { throw "Missing staged release asset: $path" }
    $hash = Get-Sha256 $path
    $assets[$name] = @{ Hash = $hash; Size = (Get-Item -LiteralPath $path).Length }
    $lines += "$hash  $name"
}
$sumsPath = Join-Path $ReleaseDir 'SHA256SUMS.txt'
$lines | Set-Content -LiteralPath $sumsPath -Encoding ASCII

if ($isDefaultReleaseDir -and (Test-Path -LiteralPath $pluginPackageOut)) {
    Write-Step "Registry entry draft"
    $registryDir = Join-Path $ReleaseDir 'registry'
    New-Item -ItemType Directory -Force -Path (Join-Path $registryDir 'plugins'), (Join-Path $registryDir 'publishers') | Out-Null
    $publisherPath = Join-Path $registryDir 'publishers\wjsxgd.toml'
    if (-not (Test-Path -LiteralPath $publisherPath)) {
        Write-Utf8 $publisherPath @'
name = "wjsxgd"
owners = ["wjsxgd-wj"]
keys = ["8ZpTbSmZ5BxR/que/aofT79jZfgOySc7UjqYWJZ5iVQ="]
revoked-keys = []
'@
    }
    $registryPluginPath = Join-Path $registryDir 'plugins\wjsxgd.embedded.toml'
    # Keep previously published versions when regenerating the draft; the
    # registry entry is cumulative and older IDE clients still need them.
    $preservedVersions = @()
    if (Test-Path -LiteralPath $registryPluginPath) {
        $existingRegistry = Read-Utf8 $registryPluginPath
        $parts = $existingRegistry -split '\[\[versions\]\]'
        if ($parts.Count -gt 1) {
            foreach ($part in $parts[1..($parts.Count - 1)]) {
                $block = $part.Trim()
                if (-not $block) { continue }
                if ($block -match ('(?m)^version\s*=\s*"' + [regex]::Escape($Version) + '"\s*$')) { continue }
                $preservedVersions += "[[versions]]`n$block"
            }
        }
    }
    $pluginToml = @"
repository = "https://github.com/wjsxgd-wj/openidea-embedded"
suggest = ["CMakePresets.json", "mcu-tools.toml", "Kconfig", "chips"]

[[versions]]
version = "$Version"
package = "https://github.com/wjsxgd-wj/openidea-embedded/releases/download/v$Version/$pluginPackageName"
sha256 = "$($assets[$pluginPackageName].Hash)"
"@
    if ($preservedVersions.Count -gt 0) {
        $pluginToml = $pluginToml.TrimEnd() + "`n`n" + ($preservedVersions -join "`n`n") + "`n"
    }
    Write-Utf8 $registryPluginPath $pluginToml
}

# 7) Local verification gate (only for the real release-out directory).
if (-not $SkipVerify -and $isDefaultReleaseDir) {
    Write-Step "scripts/verify.ps1"
    Invoke-Checked 'pwsh' @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'verify.ps1')) $repo
} elseif (-not $SkipVerify) {
    Write-Host "Skipping verify.ps1 because -ReleaseDir is not the default release-out directory."
}

Write-Step "Release staged in $ReleaseDir"
foreach ($name in $assetFiles) {
    $info = $assets[$name]
    Write-Host ("{0,-48} {1,10} bytes  {2}" -f $name, $info.Size, $info.Hash)
}
Write-Host ""
Write-Host "Next steps:"
Write-Host "  1. Update PUBLISHING.md sizes/hashes and release notes if the version changed."
Write-Host "  2. Commit the version/docs changes, then tag and push: git tag -a v$Version -m `"OpenIDEA Embedded $Version`"; git push origin main refs/tags/v$Version"
Write-Host "  3. Create the GitHub Release for v$Version and upload the files listed above (including SHA256SUMS.txt)."
Write-Host "  4. Update the registry PR/plugin entry with release-out/registry/plugins/wjsxgd.embedded.toml."
