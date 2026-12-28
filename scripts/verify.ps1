# Automated verification for OpenIDEA Embedded before handing a build over.
# Checks: unit tests, wasm build, manifest/package files, page script syntax/ids,
# Agent JSON-RPC smoke test, release SHA256SUMS consistency, and (when available
# through WSL) openidea-plugin check on the signed package.
#
# Usage: pwsh -File scripts\verify.ps1
param(
    [switch]$SkipAgentSmoke,
    [switch]$SkipWslCheck
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot
$pluginDir = Join-Path $repo "plugin"
$releaseDir = Join-Path $repo "release-out"
$failures = New-Object System.Collections.Generic.List[string]
$results = New-Object System.Collections.Generic.List[string]

function Check($name, [scriptblock]$body) {
    Write-Host ""
    Write-Host "== $name =="
    try {
        & $body
        if ($LASTEXITCODE -ne $null -and $LASTEXITCODE -ne 0) {
            throw "command exited with $LASTEXITCODE"
        }
        $results.Add("PASS  $name")
    } catch {
        Write-Host "FAIL: $($_.Exception.Message)"
        $failures.Add("$name : $($_.Exception.Message)")
    }
}

Check "Agent + protocol unit tests" {
    Push-Location $repo
    try { cargo test --workspace } finally { Pop-Location }
}

Check "Agent release build" {
    Push-Location $repo
    try { cargo build --release -p openidea-embedded-agent } finally { Pop-Location }
}

Check "Plugin unit tests" {
    Push-Location $pluginDir
    try { cargo test --release } finally { Pop-Location }
}

Check "Plugin wasm build" {
    Push-Location $pluginDir
    try {
        cargo build --release --target wasm32-wasip2
        New-Item -ItemType Directory -Force (Join-Path $pluginDir "dist") | Out-Null
        Copy-Item "target\wasm32-wasip2\release\openidea_embedded_plugin.wasm" "dist\plugin.wasm" -Force
    } finally { Pop-Location }
}

Check "Docs issue checklist present" {
    foreach ($doc in @("docs\SPECIFICATION.md", "docs\IMPLEMENTATION_PLAN.md", "docs\VERIFICATION.md", "docs\STRESS.md", "docs\PRODUCTIZATION_PLAN.md", "docs\REVIEW_REMEDIATION_PLAN.md")) {
        if (-not (Test-Path (Join-Path $repo $doc))) { throw "missing $doc" }
    }
    $verification = Get-Content (Join-Path $repo "docs\VERIFICATION.md") -Raw -Encoding UTF8
    foreach ($id in @("U01", "U02", "U03", "U05", "U07", "U09", "U11", "U17", "U19", "U21", "U24", "U25", "U42", "U46", "U50", "U52", "U58", "U60", "U70", "U71", "U72", "U73", "U74", "U75", "U76", "U77", "U78")) {
        if ($verification -notmatch [regex]::Escape($id)) { throw "verification checklist missing $id" }
    }
}

Check "Manifest + package files" {
    $manifest = Get-Content (Join-Path $pluginDir "plugin.toml") -Raw
    if ($manifest -notmatch 'id\s*=\s*"wjsxgd\.embedded"') { throw "plugin id is not wjsxgd.embedded" }
    $versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $versionMatch.Success) { throw "plugin.toml version missing" }
    $pluginVersion = $versionMatch.Groups[1].Value
    if ($pluginVersion -notmatch '^\d+\.\d+\.\d+$') { throw "invalid plugin version '$pluginVersion'" }
    $pluginCargo = Get-Content (Join-Path $pluginDir "Cargo.toml") -Raw
    if ($pluginCargo -notmatch "(?m)^version\s*=\s*`"$([regex]::Escape($pluginVersion))`"") {
        throw "plugin/Cargo.toml version does not match plugin.toml ($pluginVersion)"
    }
    $rootCargo = Get-Content (Join-Path $repo "Cargo.toml") -Raw
    if ($rootCargo -notmatch "(?ms)\[workspace\.package\].*?^version\s*=\s*`"$([regex]::Escape($pluginVersion))`"") {
        throw "workspace version does not match plugin.toml ($pluginVersion)"
    }
    foreach ($sourceDir in @("agent\src", "plugin\src", "scripts")) {
        $privatePatterns = @(('D:/' + 'arm' + 'tools'), ('D:' + '\openidea'), ('G:' + '/work'), ('C:/Users/' + 'pei' + 'ga'))
        $hits = Get-ChildItem (Join-Path $repo $sourceDir) -Recurse -File -Include *.rs,*.ps1,*.py |
            Select-String -Pattern $privatePatterns -SimpleMatch
        if ($hits) { throw "private development path found in $sourceDir`: $($hits[0].Path):$($hits[0].LineNumber)" }
    }
    $pluginLock = Get-Content (Join-Path $pluginDir "Cargo.lock") -Raw
    if ($pluginLock -notmatch '(?ms)name = "openidea-plugin"\r?\nversion = "[^"]+"\r?\nsource = "git\+https://github\.com/l0ng-ai/openidea\?tag=') {
        throw "plugin/Cargo.lock must pin openidea-plugin from the OpenIDEA git tag (portable --locked builds)"
    }
    if ($pluginLock -notmatch ('(?ms)name = "openidea-embedded-plugin"\r?\nversion = "' + [regex]::Escape($pluginVersion) + '"')) {
        throw "plugin/Cargo.lock openidea-embedded-plugin version does not match plugin.toml ($pluginVersion)"
    }
    $rootLock = Get-Content (Join-Path $repo "Cargo.lock") -Raw
    foreach ($packageName in @("openidea-embedded-agent", "embedded-protocol")) {
        if ($rootLock -notmatch ('(?ms)name = "' + [regex]::Escape($packageName) + '"\r?\nversion = "' + [regex]::Escape($pluginVersion) + '"')) {
            throw "Cargo.lock $packageName version does not match workspace version ($pluginVersion)"
        }
    }
    if ($manifest -notmatch 'categories\s*=\s*\["tools"\]') { throw "categories missing" }
    if ($manifest -notmatch 'engines\.openidea\s*=\s*"\^1\.24"') { throw "engine pin missing" }
    if ($manifest -notmatch 'optional\s*=\s*\[[^\]]*"project\.read"[^\]]*"storage"[^\]]*"process:openidea-embedded-agent"[^\]]*\]') {
        throw "expected core optional capabilities"
    }
    if ($manifest -notmatch '"project\.write"') { throw "project.write capability missing" }
    if ($manifest -match '"ide\.commands"') { throw "unexpected ide.commands capability" }
    if ($manifest -match '"net:' -or $manifest -match '"events"') { throw "unexpected network/events capability in manifest" }
    $commandIds = @([regex]::Matches($manifest, '(?ms)^\[\[contributes\.commands\]\]\s*\r?\n\s*id\s*=\s*"([^"]+)"') | ForEach-Object { $_.Groups[1].Value })
    if ($commandIds.Count -eq 0) { throw "no contributed commands found" }
    foreach ($id in $commandIds) {
        if ($id -notmatch '^[a-z0-9][a-z0-9._-]{0,63}$') { throw "invalid command id '$id' (expected a-z 0-9 . - _, max 64)" }
    }
    foreach ($m in [regex]::Matches($manifest, '(?m)^\s*command\s*=\s*"([^"]+)"')) {
        $ref = $m.Groups[1].Value
        if ($commandIds -notcontains $ref) { throw "menu/keymap references undeclared command '$ref'" }
    }
    foreach ($m in [regex]::Matches($manifest, '(?m)^\s*icon\s*=\s*"(icons/[^"]+)"')) {
        $iconPath = Join-Path $pluginDir $m.Groups[1].Value
        if (-not (Test-Path $iconPath)) { throw "command icon missing: $($m.Groups[1].Value)" }
    }
    foreach ($rel in @("icons\embedded.svg", "web\workbench.html", "web\shared.js", "web\shared.css", "README.md", "LICENSE", "dist\plugin.wasm")) {
        if (-not (Test-Path (Join-Path $pluginDir $rel))) { throw "missing plugin/$rel" }
    }
    foreach ($packFile in @("targets\README.md", "targets\hc32f460\target.json", "targets\hc32f460\HC32F460-Series.yaml", "targets\ciu32l0\target.json", "targets\ciu32l0\CIU32L0_Series.yaml")) {
        if (-not (Test-Path (Join-Path $repo $packFile))) { throw "missing $packFile" }
    }
    $iconSize = (Get-Item (Join-Path $pluginDir "icons\embedded.svg")).Length
    if ($iconSize -gt 16384) { throw "icon exceeds 16 KiB" }
    $desc = Get-Content (Join-Path $pluginDir "README.md") -Raw
    foreach ($cap in @("project.read", "storage", "process:openidea-embedded-agent", "project.write", "editor.read")) {
        if ($desc -notmatch [regex]::Escape($cap)) { throw "plugin README does not explain $cap" }
    }
}

Check "Page script + element ids" {
    $py = Get-Command python -ErrorAction SilentlyContinue
    if (-not $py) { $py = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $py) { throw "python not found" }
    & $py.Source (Join-Path $PSScriptRoot "check_workbench.py")
}

Check "RISC-V toolchain detection wiring" {
    $agentMain = Get-Content (Join-Path $repo "agent\src\main.rs") -Raw
    $page = Get-Content (Join-Path $pluginDir "web\workbench.html") -Raw
    $pluginLib = Get-Content (Join-Path $pluginDir "src\lib.rs") -Raw
    foreach ($needle in @("riscvGcc", "riscvGdb", "riscvReady")) {
        if ($agentMain -notmatch $needle) { throw "Agent toolchain detection missing $needle" }
        if ($page -notmatch $needle) { throw "workbench toolchain output missing $needle" }
    }
    if ($pluginLib -notmatch "apply_toolchain_hints") { throw "plugin missing toolchain hint handling" }
    if ($page -notmatch 'id="cfg-preset"[^>]*type="text"') { throw "preset field must be manually editable" }
    if ($page -notmatch 'id="cfg-target-select"[^>]*type="text"') { throw "target field must support manual input" }
    if ($page -notmatch 'id="target-profiles"') { throw "target datalist missing" }
    $pluginConfig = Get-Content (Join-Path $pluginDir "src\config.rs") -Raw
    if ($pluginConfig -notmatch "target_profile") { throw "config missing target_profile persistence" }
}

if (-not $SkipAgentSmoke) {
    Check "Agent JSON-RPC smoke test" {
        $agent = Join-Path $repo "target\release\openidea-embedded-agent.exe"
        if (-not (Test-Path $agent)) {
            $agent = Join-Path $releaseDir "openidea-embedded-agent-windows-x86_64.exe"
        }
        if (-not (Test-Path $agent)) { throw "agent executable not found" }
        $tmp = Join-Path ([IO.Path]::GetTempPath()) ("embedded-verify-" + [guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force (Join-Path $tmp "src") | Out-Null
        try {
            Set-Content (Join-Path $tmp "CMakeLists.txt") "cmake_minimum_required(VERSION 3.20)`nproject(t C)`nadd_executable(t src/main.c)`n" -Encoding ascii
            Set-Content (Join-Path $tmp "src\main.c") "int main(void){return 0;}`n" -Encoding ascii
            Set-Content (Join-Path $tmp "CMakePresets.json") '{"version":3,"configurePresets":[{"name":"debug","generator":"Ninja"}]}' -Encoding ascii
            Set-Content (Join-Path $tmp "Kconfig") "" -Encoding ascii

            $psi = New-Object System.Diagnostics.ProcessStartInfo
            $psi.FileName = $agent
            $psi.WorkingDirectory = $tmp
            $psi.UseShellExecute = $false
            $psi.RedirectStandardInput = $true
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true
            $psi.CreateNoWindow = $true
            $proc = [System.Diagnostics.Process]::Start($psi)
            $requests = @(
                '{"jsonrpc":"2.0","id":1,"method":"system.ping","params":{}}',
                '{"jsonrpc":"2.0","id":2,"method":"system.info","params":{}}',
                '{"jsonrpc":"2.0","id":3,"method":"toolchain.detect","params":{}}',
                '{"jsonrpc":"2.0","id":4,"method":"project.inspect","params":{}}',
                '{"jsonrpc":"2.0","id":5,"method":"file.stat","params":{"path":"CMakeLists.txt"}}',
                '{"jsonrpc":"2.0","id":6,"method":"file.glob","params":{"pattern":"src/*.c"}}',
                '{"jsonrpc":"2.0","id":7,"method":"serial.list","params":{}}',
                '{"jsonrpc":"2.0","id":8,"method":"job.start","params":{"kind":"build","program":"cmd","args":["/C","echo","hello-out"]}}'
            )
            foreach ($r in $requests) { $proc.StandardInput.WriteLine($r) }
            $proc.StandardInput.Flush()
            Start-Sleep -Milliseconds 1500
            $proc.StandardInput.Close()
            $out = $proc.StandardOutput.ReadToEnd()
            $proc.WaitForExit(5000) | Out-Null
            foreach ($needle in @(
                '"protocolVersion":"1.0"', 'platform":"windows"', '"ready":true', 'riscvGcc', 'riscvGdb', '"presets":[', 'CMakeLists.txt',
                'src/main.c', '"ports":[', '"jobId":1', '"method":"job.output"', '"method":"job.exit"', '"success":true'
            )) {
                if ($out -notmatch [regex]::Escape($needle)) { throw "smoke output missing $needle" }
            }
        } finally {
            Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

Check "Agent concurrency + serial-list stress (no hardware)" {
    $agent = Join-Path $repo "target\release\openidea-embedded-agent.exe"
    if (-not (Test-Path $agent)) { throw "built agent not found" }
    $py = Get-Command python -ErrorAction SilentlyContinue
    if (-not $py) { $py = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $py) { throw "python not found" }
    & $py.Source (Join-Path $PSScriptRoot "stress_agent.py") basic --agent $agent
    if ($LASTEXITCODE -ne 0) { throw "stress_agent basic failed" }
}

Check "Agent simulated integration stress (no hardware)" {
    $agent = Join-Path $repo "target\release\openidea-embedded-agent.exe"
    if (-not (Test-Path $agent)) { throw "built agent not found" }
    Push-Location $repo
    try {
        cargo build --locked -p openidea-embedded-agent --example sim_debug_tool
        if ($LASTEXITCODE -ne 0) { throw "sim_debug_tool example build failed" }
    } finally { Pop-Location }
    $helper = Join-Path $repo "target\debug\examples\sim_debug_tool.exe"
    if (-not (Test-Path $helper)) { throw "sim_debug_tool helper not found: $helper" }
    $py = Get-Command python -ErrorAction SilentlyContinue
    if (-not $py) { $py = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $py) { throw "python not found" }
    & $py.Source (Join-Path $PSScriptRoot "stress_agent.py") sim-debug --agent $agent --helper $helper --cycles 2
    if ($LASTEXITCODE -ne 0) { throw "stress_agent sim-debug failed" }
    & $py.Source (Join-Path $PSScriptRoot "stress_agent.py") job-cancel --agent $agent --cycles 2
    if ($LASTEXITCODE -ne 0) { throw "stress_agent job-cancel failed" }
}

Check "Release script + CI audit gate" {
    $releaseScript = Join-Path $repo "scripts\release.ps1"
    if (-not (Test-Path $releaseScript)) { throw "missing scripts\release.ps1" }
    $tokens = $null
    $parseErrors = $null
    [System.Management.Automation.Language.Parser]::ParseFile($releaseScript, [ref]$tokens, [ref]$parseErrors) | Out-Null
    if ($parseErrors -and $parseErrors.Count -gt 0) {
        throw "scripts/release.ps1 parse error: $($parseErrors[0].Message)"
    }
    $releaseText = Get-Content $releaseScript -Raw
    foreach ($needle in @("wasm32-wasip2", "SHA256SUMS.txt", "registry", "verify.ps1")) {
        if ($releaseText -notmatch [regex]::Escape($needle)) { throw "release.ps1 missing expected step: $needle" }
    }
    $workflow = Join-Path $repo ".github\workflows\ci.yml"
    if (-not (Test-Path $workflow)) { throw "missing .github\workflows\ci.yml" }
    $workflowText = Get-Content $workflow -Raw
    foreach ($needle in @(
        "cargo test --workspace --locked",
        "cargo test --release --locked",
        "cargo audit --file Cargo.lock",
        "cargo audit --file plugin/Cargo.lock",
        "scripts/stress_agent.py sim-debug",
        "scripts/stress_agent.py job-cancel"
    )) {
        if ($workflowText -notmatch [regex]::Escape($needle)) { throw "CI workflow missing expected step: $needle" }
    }
}

$cargoAudit = Get-Command cargo-audit -ErrorAction SilentlyContinue
if ($cargoAudit) {
    Check "Dependency audit (cargo audit)" {
        Push-Location $repo
        try {
            cargo audit --file Cargo.lock
            cargo audit --file plugin/Cargo.lock
        } finally { Pop-Location }
    }
} else {
    Write-Host ""
    Write-Host "== Dependency audit (cargo audit) =="
    Write-Host "SKIP: cargo-audit not installed locally; CI job 'Dependency audit (RustSec)' enforces it."
}

Check "Release SHA256SUMS consistency" {
    $manifest = Get-Content (Join-Path $pluginDir "plugin.toml") -Raw
    $versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $versionMatch.Success) { throw "plugin.toml version missing" }
    $pluginVersion = $versionMatch.Groups[1].Value
    $sums = Join-Path $releaseDir "SHA256SUMS.txt"
    if (-not (Test-Path $sums)) { throw "release-out/SHA256SUMS.txt missing" }
    $sumsText = Get-Content $sums -Raw
    $requiredAssets = @(
        "wjsxgd.embedded-$pluginVersion.oiplugin",
        "openidea-embedded-targets-$pluginVersion.zip",
        "openidea-embedded-agent-windows-x86_64.exe",
        "openidea-embedded-agent-linux-x86_64"
    )
    foreach ($asset in $requiredAssets) {
        if ($sumsText -notmatch "(?m)^[0-9a-fA-F]{64}\s+$([regex]::Escape($asset))\s*$") {
            throw "SHA256SUMS.txt is missing required asset $asset"
        }
    }
    foreach ($line in Get-Content $sums) {
        if (-not $line.Trim()) { continue }
        $parts = $line -split '\s+', 2
        $path = Join-Path $releaseDir $parts[1].Trim()
        if (-not (Test-Path $path)) { throw "missing release asset $($parts[1])" }
        $actual = (Get-FileHash $path -Algorithm SHA256).Hash.ToLower()
        if ($actual -ne $parts[0].Trim().ToLower()) { throw "hash mismatch for $($parts[1])" }
    }
}

if (-not $SkipWslCheck) {
    $manifest = Get-Content (Join-Path $pluginDir "plugin.toml") -Raw
    $versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    $pluginVersion = $versionMatch.Groups[1].Value
    $pkgName = "wjsxgd.embedded-$pluginVersion.oiplugin"
    $pkg = Join-Path $releaseDir $pkgName
    if (Test-Path $pkg) {
        Check "openidea-plugin check (WSL)" {
            $wsl = Get-Command wsl -ErrorAction SilentlyContinue
            if (-not $wsl) { throw "wsl not found" }
            $env:WSL_UTF8 = "1"
            $repoWsl = "/mnt/" + $repo.Substring(0, 1).ToLower() + ($repo.Substring(2) -replace '\\', '/')
            $pkgWsl = "$repoWsl/release-out/$pkgName"
            $cliGz = Join-Path ([IO.Path]::GetTempPath()) "opencode\openidea-plugin-linux-x86_64.gz"
            $setup = "test -x /tmp/openidea-plugin-linux-x86_64"
            if (Test-Path $cliGz) {
                $gzWsl = "/mnt/" + $cliGz.Substring(0, 1).ToLower() + ($cliGz.Substring(2) -replace '\\', '/')
                $setup = "$setup || { cp '$gzWsl' /tmp/ && gunzip -f /tmp/openidea-plugin-linux-x86_64.gz && chmod +x /tmp/openidea-plugin-linux-x86_64; }"
            }
            $output = wsl -d Debian -u root -e sh -lc "$setup; /tmp/openidea-plugin-linux-x86_64 check '$pkgWsl'" 2>$null
            if ($LASTEXITCODE -ne 0) { throw "check failed: $output" }
            if (($output -join "`n") -notmatch '(?m)^ok\s*$') { throw "check did not print ok: $output" }
        }
    }
}

Write-Host ""
Write-Host "================ SUMMARY ================"
foreach ($r in $results) { Write-Host $r }
if ($failures.Count -gt 0) {
    Write-Host ""
    foreach ($f in $failures) { Write-Host "FAIL  $f" -ForegroundColor Red }
    exit 1
}
Write-Host "ALL AUTOMATED CHECKS PASSED"
