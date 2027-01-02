# Repeatable pre-submission review for the OpenIDEA Embedded plugin.
# Checks manifest/contribution rules, security regressions, package/source
# consistency, release assets, registry draft, documentation and (optionally)
# runs the full pure-software verification gate.
#
# Usage:
#   pwsh -File scripts\pre_review.ps1
#   pwsh -File scripts\pre_review.ps1 -SkipVerify -SkipCargoCheck
#   pwsh -File scripts\pre_review.ps1 -ReleaseDir <dir> -AllowDirty -SkipVerify
param(
    [string]$ReleaseDir = '',
    [switch]$SkipVerify,
    [switch]$SkipWslCheck,
    [switch]$SkipCargoCheck,
    [switch]$AllowDirty
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$repo = Split-Path -Parent $PSScriptRoot
if (-not $ReleaseDir) { $ReleaseDir = Join-Path $repo 'release-out' }
$ReleaseDir = [System.IO.Path]::GetFullPath($ReleaseDir)
$defaultReleaseDir = [System.IO.Path]::GetFullPath((Join-Path $repo 'release-out'))
$pluginDir = Join-Path $repo 'plugin'

$passes = New-Object System.Collections.Generic.List[string]
$failures = New-Object System.Collections.Generic.List[string]
$warnings = New-Object System.Collections.Generic.List[string]

function Record-Pass([string]$Name) {
    $script:passes.Add($Name)
    Write-Host "PASS  $Name"
}
function Record-Fail([string]$Severity, [string]$Name, [string]$Detail) {
    $script:failures.Add("[$Severity] $Name : $Detail")
    Write-Host "FAIL  [$Severity] $Name" -ForegroundColor Red
    Write-Host "      $Detail" -ForegroundColor Red
}
function Record-Warn([string]$Name, [string]$Detail) {
    $script:warnings.Add("$Name : $Detail")
    Write-Host "WARN  $Name" -ForegroundColor Yellow
    Write-Host "      $Detail" -ForegroundColor Yellow
}
function Check([string]$Severity, [string]$Name, [scriptblock]$Body) {
    try {
        & $Body
        Record-Pass $Name
    } catch {
        Record-Fail $Severity $Name $_.Exception.Message
    }
}
function Warn([string]$Name, [string]$Detail) {
    Record-Warn $Name $Detail
}
function Read-Source([string]$path) {
    $parts = New-Object System.Collections.Generic.List[string]
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        $parts.Add((Get-Content -LiteralPath $path -Raw -Encoding UTF8))
    }
    if ($path -match '\.rs$') {
        $dir = $path -replace '\.rs$', ''
        if (Test-Path -LiteralPath $dir -PathType Container) {
            foreach ($f in (Get-ChildItem -LiteralPath $dir -Recurse -File -Filter *.rs | Sort-Object FullName)) {
                $parts.Add((Get-Content -LiteralPath $f.FullName -Raw -Encoding UTF8))
            }
        } elseif ($path -match '[\\/](lib|main)\.rs$') {
            $parent = Split-Path -Parent $path
            foreach ($f in (Get-ChildItem -LiteralPath $parent -Recurse -File -Filter *.rs | Sort-Object FullName)) {
                $parts.Add((Get-Content -LiteralPath $f.FullName -Raw -Encoding UTF8))
            }
        }
    }
    return ($parts -join "`n")
}
function Read-Page([string]$path) {
    $text = Get-Content -LiteralPath $path -Raw -Encoding UTF8
    $extra = New-Object System.Collections.Generic.List[string]
    foreach ($m in [regex]::Matches($text, '<script[^>]*\bsrc\s*=\s*"([^"]+)"')) {
        $rel = $m.Groups[1].Value
        if ($rel -match '^[a-zA-Z][a-zA-Z0-9+.-]*:') { continue }
        $js = Join-Path (Split-Path -Parent $path) ($rel -replace '/', '\')
        if (Test-Path -LiteralPath $js -PathType Leaf) {
            $extra.Add((Get-Content -LiteralPath $js -Raw -Encoding UTF8))
        }
    }
    return ($text + "`n" + ($extra -join "`n"))
}
function Invoke-Capture([scriptblock]$Body) {
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $output = & $Body 2>&1 | ForEach-Object { "$_" }
        return @{ Code = $LASTEXITCODE; Output = $output }
    } finally {
        $ErrorActionPreference = $previous
    }
}

$branch = (& git -C $repo rev-parse --abbrev-ref HEAD 2>$null)
$head = (& git -C $repo rev-parse --short HEAD 2>$null)
$status = @(& git -C $repo status --porcelain 2>$null)
$manifestPath = Join-Path $pluginDir 'plugin.toml'
$manifestRaw = Get-Content $manifestPath -Raw -Encoding UTF8
$versionMatch = [regex]::Match($manifestRaw, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) { throw "Cannot read plugin version from $manifestPath" }
$version = $versionMatch.Groups[1].Value

Write-Host "OpenIDEA Embedded pre-review"
Write-Host "repo: $repo"
Write-Host "branch: $branch  head: $head  version: $version"
Write-Host "release dir: $ReleaseDir"
Write-Host ""

# 1) Repository baseline / submission hygiene.
Check 'P0' 'Git working tree state' {
    if ($status.Count -gt 0) {
        if (-not $AllowDirty) {
            throw "working tree has $($status.Count) uncommitted/untracked path(s); commit before market submission (or pass -AllowDirty for a local preflight)"
        }
        Warn 'Git working tree' "dirty working tree allowed by -AllowDirty ($($status.Count) paths); a dirty local preflight never proves market release readiness"
    }
}
Check 'P1' 'Release tag points at HEAD' {
    $tags = @(& git -C $repo tag --points-at HEAD 2>$null)
    if ($tags -notcontains "v$version") {
        throw "HEAD is not tagged v$version (tags at HEAD: $(if ($tags.Count) { $tags -join ', ' } else { 'none' }))"
    }
}
Check 'P0' 'Workspace build matches release tag build' {
    $buildNumberPath = Join-Path $repo 'BUILD_NUMBER'
    if (-not (Test-Path -LiteralPath $buildNumberPath)) { throw 'BUILD_NUMBER missing' }
    $workspaceBuild = (Get-Content -Raw -LiteralPath $buildNumberPath).Trim()
    if ($workspaceBuild -notmatch '^\d{3}$') { throw "BUILD_NUMBER must be exactly 3 digits, got '$workspaceBuild'" }
    $tagRef = "v$version"
    $tagExists = @(& git -C $repo tag --list $tagRef 2>$null)
    if ($tagExists -notcontains $tagRef) { throw "release tag $tagRef does not exist yet" }
    $tagBuild = @(& git -C $repo show "${tagRef}:BUILD_NUMBER" 2>$null | Select-Object -First 1)
    if ($tagBuild.Count -eq 0 -or $tagBuild[0].Trim() -notmatch '^\d{3}$') {
        throw "cannot read BUILD_NUMBER from release tag $tagRef"
    }
    $tagBuild = $tagBuild[0].Trim()
    if ($workspaceBuild -ne $tagBuild) {
        throw "release tag $tagRef is build $tagBuild but workspace BUILD_NUMBER is $workspaceBuild; commit the final build, move/retag $tagRef and replace the release assets before market submission"
    }
}

# 2) Plugin manifest, contribution graph and package layout.
Check 'P0' 'Plugin manifest and package requirements' {
    if ($manifestRaw -notmatch '(?m)^id\s*=\s*"wjsxgd\.embedded"') { throw 'plugin.toml id must be wjsxgd.embedded' }
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "invalid plugin version: $version" }
    $catMatch = [regex]::Match($manifestRaw, '(?m)^categories\s*=\s*\[([^\]]*)\]')
    if (-not $catMatch.Success) { throw 'plugin.toml categories missing' }
    $categories = @([regex]::Matches($catMatch.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    $allowedCategories = @('languages','themes','icon-themes','linters','vcs','ai','frameworks','tools','other')
    if ($categories.Count -lt 1 -or $categories.Count -gt 3) { throw "categories must contain 1-3 entries, got $($categories.Count)" }
    foreach ($cat in $categories) {
        if ($allowedCategories -notcontains $cat) { throw "unknown category: $cat" }
    }
    if ($manifestRaw -notmatch '(?m)^engines\.openidea\s*=\s*"\^[0-9]+\.[0-9]+"') {
        throw 'plugin.toml engines.openidea must pin an OpenIDEA API range (e.g. ^1.24)'
    }
    $requiredFiles = @('plugin.toml', 'dist\plugin.wasm', 'web\workbench.html', 'web\shared.js', 'web\shared.css', 'README.md', 'LICENSE', 'icons\embedded.svg')
    foreach ($rel in $requiredFiles) {
        if (-not (Test-Path -LiteralPath (Join-Path $pluginDir $rel))) { throw "plugin package file missing: $rel" }
    }
    $workbenchRaw = Get-Content (Join-Path $pluginDir 'web\workbench.html') -Raw -Encoding UTF8
    foreach ($m in [regex]::Matches($workbenchRaw, '<script[^>]*\bsrc\s*=\s*"([^"]+)"')) {
        $src = $m.Groups[1].Value
        if ($src -match '^[a-zA-Z][a-zA-Z0-9+.-]*:') { continue }
        if (-not (Test-Path -LiteralPath (Join-Path $pluginDir ('web\' + ($src -replace '/', '\'))))) {
            throw "linked web script missing: $src"
        }
    }
    $wasmMatch = [regex]::Match($manifestRaw, '(?m)^wasm\s*=\s*"([^"]+)"')
    $webMatch = [regex]::Match($manifestRaw, '(?m)^web\s*=\s*"([^"]+)"')
    $iconMatch = [regex]::Match($manifestRaw, '(?m)^icon\s*=\s*"([^"]+)"')
    if (-not $wasmMatch.Success -or $wasmMatch.Groups[1].Value -notmatch '^dist/') { throw 'plugin.toml wasm must point at dist/plugin.wasm' }
    if (-not $webMatch.Success -or $webMatch.Groups[1].Value -notmatch '^web/') { throw 'plugin.toml web must point at web/workbench.html' }
    if (-not $iconMatch.Success -or -not (Test-Path -LiteralPath (Join-Path $pluginDir ($iconMatch.Groups[1].Value -replace '/', '\')))) { throw 'plugin.toml icon file missing' }
    if ($manifestRaw -notmatch '(?m)^activation\s*=\s*\[[^\]]*"on-view:embedded\.workbench"') { throw 'plugin.toml activation must include on-view:embedded.workbench' }

    $commandIds = @([regex]::Matches($manifestRaw, '(?ms)^\[\[contributes\.commands\]\]\s*\r?\n\s*id\s*=\s*"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    if ($commandIds.Count -eq 0) { throw 'plugin.toml declares no commands' }
    if (($commandIds | Select-Object -Unique).Count -ne $commandIds.Count) { throw 'plugin.toml has duplicate command ids' }
    foreach ($id in $commandIds) {
        if ($id -notmatch '^[a-z0-9][a-z0-9._-]{0,63}$') { throw "invalid command id: $id" }
    }
    foreach ($m in [regex]::Matches($manifestRaw, '(?m)^\s*command\s*=\s*"([^"]+)"')) {
        $ref = $m.Groups[1].Value
        if ($commandIds -notcontains $ref) { throw "menu/keymap references undeclared command: $ref" }
    }

    $optMatch = [regex]::Match($manifestRaw, '(?ms)^\[capabilities\]\s*\r?\n.*?optional\s*=\s*\[([^\]]*)\]')
    if (-not $optMatch.Success) { throw 'plugin.toml optional capabilities missing' }
    $optional = @([regex]::Matches($optMatch.Groups[1].Value, '"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    foreach ($cap in $optional) {
        if ($cap -match '^net:') { throw "unexpected network capability declared: $cap" }
        if ($manifestRaw -notmatch ('(?m)^\s*"' + [regex]::Escape($cap) + '"\s*=')) {
            throw "capability reason missing for $cap"
        }
        $pluginReadme = Get-Content (Join-Path $pluginDir 'README.md') -Raw -Encoding UTF8
        if ($pluginReadme -notmatch [regex]::Escape($cap)) {
            throw "plugin README does not explain capability $cap"
        }
    }
    if ($manifestRaw -match '"ide\.commands"') { throw 'unexpected ide.commands capability' }
    if ($manifestRaw -match '"net:') { throw 'unexpected network capability in manifest' }
    if ($manifestRaw -notmatch '(?m)^\[\[contributes\.views\]\]') { throw 'plugin.toml view contribution missing' }
}

# 3) Source hygiene and security regression markers.
Check 'P0' 'No private development paths in source/scripts' {
    $privatePatterns = @(('D:/' + 'arm' + 'tools'), ('D:' + '\openidea'), ('G:' + '/work'), ('C:/Users/' + 'pei' + 'ga'))
    foreach ($sourceDir in @('agent\src', 'plugin\src', 'plugin\web', 'scripts')) {
        $hits = Get-ChildItem (Join-Path $repo $sourceDir) -Recurse -File -Include *.rs,*.ps1,*.py,*.html,*.js |
            Select-String -Pattern $privatePatterns -SimpleMatch
        if ($hits) { throw "private development path found in ${sourceDir}: $($hits[0].Path):$($hits[0].LineNumber)" }
    }
}
Check 'P0' 'Security review regressions still guarded' {
    $artifact = Read-Source (Join-Path $repo "agent\src\artifact.rs")
    foreach ($needle in @('pub fn resolve_project_artifact', 'pub fn canonical_project_path', 'canonicalize', 'starts_with', 'outside the project root')) {
        if ($artifact -notmatch [regex]::Escape($needle)) { throw "agent artifact containment missing $needle" }
    }
    $inspectSrc = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    $memorySrc = Read-Source (Join-Path $repo "agent\src\memory.rs")
    if ($inspectSrc -notmatch 'canonical_project_path' -or $inspectSrc -notmatch 'file_glob_and_inspection_do_not_follow_external_symlinks') {
        throw 'agent project scan/glob missing canonical symlink containment or regression test'
    }
    foreach ($needle in @('struct ProjectFs', 'ProjectFs::new(root)', 'project_inspect_ignores_external_symlink_metadata', 'fn read_debug_hints(root: &Path, fs: &ProjectFs)', 'fn read_mcu_tools(root: &Path, fs: &ProjectFs)', 'fn read_ide_settings(root: &Path, fs: &ProjectFs)', 'fn read_presets(root: &Path, fs: &ProjectFs, file: &Path)', 'fn read_build_presets(root: &Path, fs: &ProjectFs, file: &Path)', 'fn read_toolchain_dirs(root: &Path, fs: &ProjectFs, file: &Path)')) {
        if ($inspectSrc -notmatch [regex]::Escape($needle)) { throw "agent inspect metadata containment wiring missing: $needle" }
    }
    if ($inspectSrc -match 'std::fs::read_to_string\(root\.join\(' -or $inspectSrc -match 'std::fs::read_to_string\(&root\.join\(' -or $inspectSrc -match 'std::fs::read_dir\(root\.join\(') {
        throw 'agent inspect must read automatic project metadata through ProjectFs containment'
    }
    if ($memorySrc -notmatch 'resolve_project_artifact' -or $memorySrc -notmatch 'analyze_rejects_file_and_directory_symlinks_outside_project') {
        throw 'agent memory.analyze missing canonical containment or symlink regression test'
    }
    $flash = Read-Source (Join-Path $repo "agent\src\flash.rs")
    foreach ($needle in @('fn validate_jlink_token', 'resolve_project_artifact', 'build_command_for_root')) {
        if ($flash -notmatch [regex]::Escape($needle)) { throw "flash security guard missing $needle" }
    }
    $debug = Read-Source (Join-Path $repo "agent\src\debug.rs")
    foreach ($needle in @('resolve_project_artifact', '-LocalhostOnly', 'fn jlink_gdbserver_args')) {
        if ($debug -notmatch [regex]::Escape($needle)) { throw "debug security guard missing $needle" }
    }
    $pluginConfig = Read-Source (Join-Path $repo "plugin\src\config.rs")
    $pluginLib = Read-Source (Join-Path $repo "plugin\src\lib.rs")
    if ($pluginConfig -notmatch 'pub fn build_command' -or $pluginConfig -notmatch 'split_command\(template') {
        throw 'build_command must split template before substitution'
    }
    if ($pluginConfig -notmatch 'pub fn is_safe_project_path') { throw 'plugin safe project path helper missing' }
    if ($pluginLib -notmatch 'is_safe_project_path\(explicit\)' -or $pluginLib -notmatch 'is_safe_project_path\(&pattern\)') {
        throw 'debug_elf/flash_artifact must fail closed on unsafe paths'
    }
    if ($pluginLib -notmatch 'external_symlink_metadata_never_reaches_saved_config') {
        throw 'plugin missing external-symlink metadata saved-config regression test'
    }
    $agentMain = Read-Source (Join-Path $repo "agent\src\main.rs")
    if ($agentMain -notmatch 'detect_toolchain_never_executes_project_supplied_toolchain_hint' -or $agentMain -notmatch 'RecordingProber') {
        throw 'agent toolchain detection missing mock-runner regression test'
    }
    if ($agentMain -match 'extra_tool_dirs') { throw 'agent must not scan project-supplied extra tool directories automatically' }
    if ($pluginLib -notmatch 'toolchain_detect_params' -or $pluginLib -notmatch 'toolchain_detect_does_not_forward_project_toolchain_hints') {
        throw 'plugin toolchain detection missing no-project-hint regression test'
    }
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    if ($page -match '[\u4e00-\u9fff]') { throw 'workbench.html contains non-English UI text' }
    if ($page -notmatch 'id="project-toolchain-hints"' -or $page -notmatch 'toolchainHints') {
        throw 'workbench missing project toolchain hint approval UI'
    }
    $flash = Read-Source (Join-Path $repo "agent\src\flash.rs")
    $debug = Read-Source (Join-Path $repo "agent\src\debug.rs")
    if ($flash -notmatch 'cJTAG' -or $flash -notmatch 'JTAGConf' -or $debug -notmatch 'cJTAG' -or $debug -notmatch 'JTAGConf') {
        throw 'J-Link cJTAG/probe-rs rejection guards missing'
    }
    if ($flash -notmatch 'probe-rs does not support cJTAG' -or $debug -notmatch 'probe-rs does not support cJTAG') {
        throw 'probe-rs cJTAG must fail explicitly instead of falling back to SWD'
    }
    if ($page -notmatch '<option value="cjtag">cJTAG') { throw 'workbench missing cJTAG protocol option' }
    $inspect = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    if ($inspect -notmatch 'debugProtocol' -or $inspect -notmatch 'flashBackend' -or $inspect -notmatch 'flashAddress') {
        throw 'mcu-tools.toml debug/flash metadata parsing missing'
    }
}

# 4) Pure-software compile checks (warnings are treated as failures).
if (-not $SkipCargoCheck) {
    Check 'P1' 'cargo check workspace (no warnings)' {
        Push-Location $repo
        try {
            $r = Invoke-Capture { & cargo check --workspace --all-targets }
            if ($r.Code -ne 0) { throw "cargo check workspace failed:`n$($r.Output | Select-Object -Last 12 | Out-String)" }
            $warn = @($r.Output | Where-Object { $_ -match '^warning:' })
            if ($warn.Count) { throw "cargo check workspace produced warnings: $($warn -join ' | ')" }
        } finally { Pop-Location }
    }
    Check 'P1' 'cargo check plugin (no warnings)' {
        Push-Location $pluginDir
        try {
            $r = Invoke-Capture { & cargo check --release --all-targets }
            if ($r.Code -ne 0) { throw "cargo check plugin failed:`n$($r.Output | Select-Object -Last 12 | Out-String)" }
            $warn = @($r.Output | Where-Object { $_ -match '^warning:' })
            if ($warn.Count) { throw "cargo check plugin produced warnings: $($warn -join ' | ')" }
        } finally { Pop-Location }
    }
}

# 5) Full automated verification gate.
if (-not $SkipVerify) {
    Check 'P0' 'scripts/verify.ps1 gate' {
        $verifyArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'verify.ps1'))
        if ($SkipWslCheck) { $verifyArgs += '-SkipWslCheck' }
        $r = Invoke-Capture { & pwsh @verifyArgs }
        if ($r.Code -ne 0) { throw "verify.ps1 failed:`n$($r.Output | Select-Object -Last 20 | Out-String)" }
    }
}

# 6) Release assets, signed package/source match, bundles and sums.
$requiredAssets = @(
    "wjsxgd.embedded-$version.oiplugin",
    "openidea-embedded-targets-$version.zip",
    "openidea-embedded-templates-$version.zip",
    'openidea-embedded-agent-windows-x86_64.exe',
    'openidea-embedded-agent-linux-x86_64',
    "openidea-embedded-bundle-$version-windows-x64.zip",
    "openidea-embedded-bundle-$version-linux-x64.zip"
)
$assetHashes = @{}

Check 'P0' 'Release package matches workspace source' {
    $pkg = Join-Path $ReleaseDir "wjsxgd.embedded-$version.oiplugin"
    if (-not (Test-Path -LiteralPath $pkg)) { throw "release package missing: $pkg" }
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("embedded-pre-review-" + [guid]::NewGuid().ToString('N'))
    try {
        Expand-Archive -LiteralPath $pkg -DestinationPath $tmp -Force
        $files = @('plugin.toml', 'dist/plugin.wasm', 'web/workbench.html', 'web/shared.js', 'web/shared.css', 'README.md', 'LICENSE', 'SIGNATURE.json')
        foreach ($rel in $files) {
            $src = Join-Path $pluginDir ($rel -replace '/', '\')
            $got = Join-Path $tmp ($rel -replace '/', '\')
            if (-not (Test-Path -LiteralPath $got)) { throw "release package missing $rel" }
            if ($rel -eq 'SIGNATURE.json') { continue }
            if (-not (Test-Path -LiteralPath $src)) { throw "workspace file missing: plugin/$rel" }
            $srcHash = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash.ToLower()
            $gotHash = (Get-FileHash -LiteralPath $got -Algorithm SHA256).Hash.ToLower()
            if ($srcHash -ne $gotHash) {
                throw "release package is stale: $rel does not match workspace source; rebuild the release package"
            }
        }
        $webSrc = Join-Path $pluginDir 'web'
        foreach ($file in (Get-ChildItem -LiteralPath $webSrc -Recurse -File)) {
            $rel = $file.FullName.Substring($pluginDir.Length + 1) -replace '\\', '/'
            $got = Join-Path $tmp ($rel -replace '/', '\')
            if (-not (Test-Path -LiteralPath $got)) { throw "release package missing $rel" }
            $srcHash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLower()
            $gotHash = (Get-FileHash -LiteralPath $got -Algorithm SHA256).Hash.ToLower()
            if ($srcHash -ne $gotHash) {
                throw "release package is stale: $rel does not match workspace source; rebuild the release package"
            }
        }
    } finally {
        Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Check 'P0' 'Release assets, bundles and SHA256SUMS consistency' {
    $sumsPath = Join-Path $ReleaseDir 'SHA256SUMS.txt'
    if (-not (Test-Path -LiteralPath $sumsPath)) { throw "SHA256SUMS.txt missing in $ReleaseDir" }
    $sumsText = Get-Content -LiteralPath $sumsPath -Raw
    foreach ($asset in $requiredAssets) {
        $path = Join-Path $ReleaseDir $asset
        if (-not (Test-Path -LiteralPath $path)) { throw "required release asset missing: $asset" }
        if ($sumsText -notmatch ('(?m)^([0-9a-fA-F]{64})\s+' + [regex]::Escape($asset) + '\s*$')) {
            throw "SHA256SUMS.txt is missing $asset"
        }
        $expected = $Matches[1].ToLowerInvariant()
        $actual = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) { throw "SHA-256 mismatch for $asset" }
        $assetHashes[$asset] = $actual
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $bundles = @(
        @{ Name = "openidea-embedded-bundle-$version-windows-x64.zip"; Agent = 'openidea-embedded-agent-windows-x86_64.exe' },
        @{ Name = "openidea-embedded-bundle-$version-linux-x64.zip"; Agent = 'openidea-embedded-agent-linux-x86_64' }
    )
    foreach ($bundle in $bundles) {
        $path = Join-Path $ReleaseDir $bundle.Name
        $zip = [System.IO.Compression.ZipFile]::OpenRead($path)
        try {
            $entries = @($zip.Entries | ForEach-Object { $_.FullName -replace '\\', '/' })
            foreach ($required in @(
                $bundle.Agent,
                "wjsxgd.embedded-$version.oiplugin",
                'INSTALL.md',
                'targets/base/target.json',
                'targets/hc32f460/target.json',
                'targets/ciu32l0/target.json',
                'templates/generic-cortex-m/template.json',
                'templates/generic-riscv32/template.json',
                'templates/generic-riscv64/template.json'
            )) {
                if ($entries -notcontains $required) { throw "$($bundle.Name) missing $required" }
            }
            if ($entries -match '^(docs/|\.git|plugin/|agent/)') { throw "$($bundle.Name) contains unexpected source paths" }
        } finally {
            $zip.Dispose()
        }
    }
}

# 7) Registry draft + PUBLISHING sync (for the real release-out directory).
$isDefaultRelease = ($ReleaseDir.TrimEnd('\', '/') -ieq $defaultReleaseDir.TrimEnd('\', '/'))
if ($isDefaultRelease) {
    Check 'P0' 'Registry draft matches release package' {
        $regPlugin = Join-Path $ReleaseDir 'registry\plugins\wjsxgd.embedded.toml'
        $regPublisher = Join-Path $ReleaseDir 'registry\publishers\wjsxgd.toml'
        if (-not (Test-Path -LiteralPath $regPlugin)) { throw "registry plugin entry missing: $regPlugin" }
        if (-not (Test-Path -LiteralPath $regPublisher)) { throw "registry publisher entry missing: $regPublisher" }
        $regText = Get-Content -LiteralPath $regPlugin -Raw -Encoding UTF8
        $pkgHash = $assetHashes["wjsxgd.embedded-$version.oiplugin"]
        if ($regText -notmatch ('(?m)^version\s*=\s*"' + [regex]::Escape($version) + '"\s*$')) {
            throw "registry entry missing current version $version"
        }
        if ($regText -notmatch [regex]::Escape("wjsxgd.embedded-$version.oiplugin")) {
            throw "registry entry missing package URL for $version"
        }
        if ($pkgHash -and $regText -notmatch [regex]::Escape($pkgHash)) {
            throw "registry entry sha256 does not match release package ($pkgHash)"
        }
    }
    Check 'P1' 'PUBLISHING.md assets and hashes match release' {
        $publishing = Get-Content (Join-Path $repo 'PUBLISHING.md') -Raw -Encoding UTF8
        foreach ($asset in $requiredAssets) {
            if ($publishing -notmatch [regex]::Escape($asset)) { throw "PUBLISHING.md does not list $asset" }
            $hash = $assetHashes[$asset]
            if ($hash -and $publishing -notmatch [regex]::Escape($hash)) {
                throw "PUBLISHING.md is missing the current SHA-256 for $asset; update sizes/hashes"
            }
        }
        if ($publishing -notmatch [regex]::Escape($version)) { throw "PUBLISHING.md does not mention version $version" }
    }
} else {
    Warn 'Registry/PUBLISHING checks' 'skipped because -ReleaseDir is not the default release-out directory'
}

# 8) Documentation / install guidance / release notes consistency.
Check 'P1' 'Marketplace documentation and install guidance' {
    $readme = Get-Content (Join-Path $repo 'README.md') -Raw -Encoding UTF8
    $readmeZh = Get-Content (Join-Path $repo 'README.zh-CN.md') -Raw -Encoding UTF8
    $pluginReadme = Get-Content (Join-Path $pluginDir 'README.md') -Raw -Encoding UTF8
    $bundleGuide = Join-Path $repo 'docs\BUNDLE_INSTALL.md'
    if (-not (Test-Path -LiteralPath $bundleGuide)) { throw 'docs/BUNDLE_INSTALL.md missing' }
    $bundleText = Get-Content -LiteralPath $bundleGuide -Raw -Encoding UTF8
    foreach ($needle in @('openidea-embedded-bundle-<version>', 'targets/', 'templates/')) {
        if ($readme -notmatch [regex]::Escape($needle)) { throw "README.md missing $needle" }
        if ($readmeZh -notmatch [regex]::Escape($needle)) { throw "README.zh-CN.md missing $needle" }
    }
    if ($readme -notmatch 'Settings\s*(->|>)\s*Plugins') { throw 'README.md missing plugin install path Settings -> Plugins' }
    if ($readmeZh -notmatch '设置\s*→\s*插件') { throw 'README.zh-CN.md missing plugin install path 设置 → 插件' }
    foreach ($needle in @('INSTALL.md', 'Settings > Plugins', 'Refresh')) {
        if ($bundleText -notmatch [regex]::Escape($needle)) { throw "BUNDLE_INSTALL.md missing $needle" }
    }
    foreach ($needle in @('process:openidea-embedded-agent', 'project.write', 'editor.read', 'project.read', 'storage')) {
        if ($pluginReadme -notmatch [regex]::Escape($needle)) { throw "plugin/README.md missing capability explanation: $needle" }
    }
    if ($pluginReadme -notmatch 'Intentionally deferred') { throw 'plugin/README.md missing deferred scope note' }
    if ($readme -notmatch [regex]::Escape($version)) { throw "README.md does not mention current version $version" }
    if ($readmeZh -notmatch [regex]::Escape($version)) { throw "README.zh-CN.md does not mention current version $version" }
    $verification = Get-Content (Join-Path $repo 'docs\VERIFICATION.md') -Raw -Encoding UTF8
    if ($verification -notmatch 'U94') { throw 'docs/VERIFICATION.md missing U94 security containment record' }
    $releaseScript = Get-Content (Join-Path $repo 'scripts\release.ps1') -Raw -Encoding UTF8
    if ($releaseScript -notmatch 'openidea-embedded-bundle') { throw 'scripts/release.ps1 missing combined bundle generation' }
}

Write-Host ''
Write-Host '================ PRE-REVIEW SUMMARY ================'
Write-Host ("PASS: {0}  FAIL: {1}  WARN: {2}" -f $passes.Count, $failures.Count, $warnings.Count)
foreach ($warning in $warnings) { Write-Host "WARN  $warning" -ForegroundColor Yellow }
foreach ($failure in $failures) { Write-Host "FAIL  $failure" -ForegroundColor Red }
if ($failures.Count -gt 0) {
    Write-Host ''
    Write-Host 'PRE-REVIEW FAILED: fix the FAIL items before marketplace submission.' -ForegroundColor Red
    exit 1
}
Write-Host 'PRE-REVIEW PASSED: no blocking findings.' -ForegroundColor Green
