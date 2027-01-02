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
    # U-series presence/continuity is validated by scripts/check_static.py (Portable static checks).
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
    $workbenchRaw = Get-Content (Join-Path $pluginDir "web\workbench.html") -Raw -Encoding UTF8
    foreach ($m in [regex]::Matches($workbenchRaw, '<script[^>]*\bsrc\s*=\s*"([^"]+)"')) {
        $src = $m.Groups[1].Value
        if ($src -match '^[a-zA-Z][a-zA-Z0-9+.-]*:') { continue }
        $linked = Join-Path $pluginDir ("web\" + ($src -replace '/', '\'))
        if (-not (Test-Path -LiteralPath $linked)) { throw "missing linked web script: $src" }
    }
    foreach ($packFile in @("targets\README.md", "targets\base\target.json", "targets\hc32f460\target.json", "targets\hc32f460\HC32F460-Series.yaml", "targets\ciu32l0\target.json", "targets\ciu32l0\CIU32L0_Series.yaml")) {
        if (-not (Test-Path (Join-Path $repo $packFile))) { throw "missing $packFile" }
    }
    foreach ($templateFile in @(
        "templates\README.md",
        "templates\generic-cortex-m\template.json",
        "templates\generic-cortex-m\CMakeLists.txt",
        "templates\generic-cortex-m\cmake\arm-gcc.cmake",
        "templates\generic-riscv32\template.json",
        "templates\generic-riscv32\cmake\riscv-gcc.cmake",
        "templates\generic-riscv64\template.json"
    )) {
        if (-not (Test-Path (Join-Path $repo $templateFile))) { throw "missing $templateFile" }
    }
    $iconSize = (Get-Item (Join-Path $pluginDir "icons\embedded.svg")).Length
    if ($iconSize -gt 16384) { throw "icon exceeds 16 KiB" }
    $desc = Get-Content (Join-Path $pluginDir "README.md") -Raw
    foreach ($cap in @("project.read", "storage", "process:openidea-embedded-agent", "project.write", "editor.read")) {
        if ($desc -notmatch [regex]::Escape($cap)) { throw "plugin README does not explain $cap" }
    }
}

Check "Portable static checks" {
    $py = Get-Command python -ErrorAction SilentlyContinue
    if (-not $py) { $py = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $py) { throw "python not found" }
    & $py.Source (Join-Path $PSScriptRoot "check_static.py")
    if ($LASTEXITCODE -ne 0) { throw "check_static.py failed" }
}

Check "Page script + element ids" {
    $py = Get-Command python -ErrorAction SilentlyContinue
    if (-not $py) { $py = Get-Command python3 -ErrorAction SilentlyContinue }
    if (-not $py) { throw "python not found" }
    & $py.Source (Join-Path $PSScriptRoot "check_workbench.py")
}

Check "Workbench UI smoke (headless browser)" {
    $node = Get-Command node -ErrorAction SilentlyContinue
    if (-not $node) { throw "node not found" }
    & $node.Source (Join-Path $PSScriptRoot "ui_smoke.mjs")
    if ($LASTEXITCODE -ne 0) { throw "ui_smoke.mjs failed" }
}

Check "Serial line settings wiring" {
    $agentSerial = Read-Source (Join-Path $repo "agent\src\serial.rs")
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    foreach ($needle in @("dataBits", "parity", "stopBits", "flowControl", "dtr_on_open", "write_data_terminal_ready", "write_request_to_send", '"warnings"')) {
        if ($agentSerial -notmatch [regex]::Escape($needle)) { throw "Agent serial line handling missing $needle" }
    }
    foreach ($needle in @("serial_data_bits", "serial_parity", "serial_stop_bits", "serial_flow_control", "serial_dtr", "serial_rts")) {
        if ($pluginConfig -notmatch [regex]::Escape($needle)) { throw "plugin config missing $needle" }
    }
    foreach ($needle in @("serial_framing_label", "apply_serial_connect_overrides", "serial_open_params", '"dataBits"', '"flowControl"', '"dtr"', '"rts"')) {
        if ($pluginLib -notmatch [regex]::Escape($needle)) { throw "plugin serial wiring missing $needle" }
    }
    foreach ($id in @("btn-serial-settings", "serial-settings", "serial-data-bits", "serial-parity", "serial-stop-bits", "serial-flow", "serial-dtr", "serial-rts", "serial-tx-gap", "serial-idle")) {
        if ($page -notmatch ('id="' + $id + '"')) { throw "workbench missing serial control $id" }
    }
    if ($page -match 'id="cfg-serial_command_gap_ms"' -or $page -match 'id="cfg-serial_idle_ms"') {
        throw "serial pacing fields must live in the serial pane, not Config"
    }
    if ($page -notmatch 'serialSettingsFromControls') { throw "workbench missing serial settings collector" }
}

Check "Deferred scope documented" {
    $spec = Get-Content (Join-Path $repo "docs\SPECIFICATION.md") -Raw -Encoding UTF8
    $plan = Get-Content (Join-Path $repo "docs\PRODUCTIZATION_PLAN.md") -Raw -Encoding UTF8
    $verification = Get-Content (Join-Path $repo "docs\VERIFICATION.md") -Raw -Encoding UTF8
    $readme = Get-Content (Join-Path $repo "README.md") -Raw -Encoding UTF8
    $readmeZh = Get-Content (Join-Path $repo "README.zh-CN.md") -Raw -Encoding UTF8
    $pluginReadme = Get-Content (Join-Path $pluginDir "README.md") -Raw -Encoding UTF8
    $pluginReadmeZh = Get-Content (Join-Path $pluginDir "README.zh-CN.md") -Raw -Encoding UTF8
    foreach ($doc in @($spec, $plan, $verification, $readmeZh, $pluginReadmeZh)) {
        if ($doc -notmatch '暂不实现') { throw "deferred scope note missing '暂不实现'" }
    }
    foreach ($doc in @($readme, $pluginReadme)) {
        if ($doc -notmatch 'Intentionally deferred for now') { throw "deferred scope note missing 'Intentionally deferred for now'" }
    }
    if ($spec -notmatch 'Keil MDK / IAR' -or $plan -notmatch 'Keil/IAR' -or $verification -notmatch '暂不实现范围') {
        throw "deferred items list is incomplete in SPEC / PRODUCTIZATION / VERIFICATION"
    }
    if ($readme -notmatch 'PR #1219.*merged' -or $readmeZh -notmatch 'PR #1219.*已合并') {
        throw "README version status must reflect that marketplace PR #1219 is merged"
    }
    $armTemplate = Get-Content (Join-Path $repo "templates\generic-cortex-m\template.json") -Raw
    $riscvTemplate = Get-Content (Join-Path $repo "templates\generic-riscv32\template.json") -Raw
    if ($armTemplate -notmatch 'generic-cortex-m' -or $riscvTemplate -notmatch 'RISC-V' -or $readme -notmatch 'templates/<id>/template\.json' -or $readmeZh -notmatch 'templates/<id>/template\.json') {
        throw "external template docs are out of sync"
    }
    if ($verification -notmatch '默认 60ms，可在串口面板 ⚙ 参数 调整') {
        throw "VERIFICATION serial pacing location/default is stale"
    }
}

Check "P2 tools, serial UX and RISC-V scaffold wiring" {
    $agentMain = Read-Source (Join-Path $repo "agent\src\main.rs")
    $agentMemory = Read-Source (Join-Path $repo "agent\src\memory.rs")
    $agentSerial = Read-Source (Join-Path $repo "agent\src\serial.rs")
    $agentInspect = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    $pluginScaffold = Read-Source (Join-Path $pluginDir "src\scaffold.rs")
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    if ($agentMain -notmatch 'memory\.analyze' -or $agentMain -notmatch 'file\.read' -or $agentMain -notmatch 'cppcheck' -or $agentMain -notmatch 'clangTidy') {
        throw "Agent missing memory.analyze / file.read / static-analysis detection"
    }
    foreach ($needle in @("ELF32", "ELF64", "symbols", "sections")) {
        if ($agentMemory -notmatch [regex]::Escape($needle)) { throw "Agent memory analyzer missing $needle" }
    }
    foreach ($needle in @("serialNumber", "manufacturer", "product")) {
        if ($agentSerial -notmatch [regex]::Escape($needle)) { throw "Agent serial.list missing USB metadata $needle" }
    }
    if ($agentInspect -notmatch 'pub fn file_read') { throw "Agent inspect missing file_read" }
    foreach ($needle in @("analyze_cmd", "serial_auto_reconnect", "export_quick_commands_json", "merge_quick_commands")) {
        if ($pluginConfig -notmatch [regex]::Escape($needle)) { throw "plugin config missing $needle" }
    }
    foreach ($needle in @("Pending::MemoryAnalyze", "Pending::QuickCommandsRead", "Pending::TemplateList", '"memory.analyze"', '"analyze.run"', '"serial.quickExport"', '"serial.quickImport"', '"template.list"', '"template.refresh"', 'plan_from_template', 'template_metadata')) {
        if ($pluginLib -notmatch [regex]::Escape($needle)) { throw "plugin missing $needle" }
    }
    foreach ($needle in @("plan_from_template", "render_text", "safe_output_path", "IDE_SETTINGS_PATH", "IDE_SETTINGS_TOML", "enabledPresets")) {
        if ($pluginScaffold -notmatch [regex]::Escape($needle)) { throw "plugin scaffold missing generic template renderer: $needle" }
    }
    if ($pluginScaffold -match 'let cmake = format!' -or $pluginScaffold -match 'ENTRY\(Reset_Handler\)' -or $pluginScaffold -match 'MCU_FLAGS -mcpu') {
        throw "plugin scaffold must not embed project template contents"
    }
    foreach ($tplManifest in @("templates\generic-cortex-m\template.json", "templates\generic-riscv32\template.json", "templates\generic-riscv64\template.json")) {
        $tplText = Get-Content (Join-Path $repo $tplManifest) -Raw -Encoding UTF8
        if ($tplText -match '\.openidea/settings\.toml') {
            throw "$tplManifest must not ship .openidea/settings.toml (plugin injects it)"
        }
    }
    if (Test-Path (Join-Path $repo "templates\generic-cortex-m\.openidea\settings.toml")) {
        throw "template packs must not contain .openidea/settings.toml"
    }
    $agentTemplate = Read-Source (Join-Path $repo "agent\src\template.rs")
    foreach ($needle in @("template_dirs_from_params", "scan_templates", "pub fn list")) {
        if ($agentTemplate -notmatch [regex]::Escape($needle)) { throw "Agent template loader missing $needle" }
    }
    if ($agentMain -notmatch 'template\.list' -or $agentMain -notmatch 'mod template;') { throw "Agent main missing template.list dispatch" }
    $agentDevice = Read-Source (Join-Path $repo "agent\src\device.rs")
    if ($agentDevice -match 'pub fn catalog' -or $agentDevice -match 'fn target\(') {
        throw "Agent device.rs must not contain a built-in MCU target catalog"
    }
    if ($agentDevice -notmatch 'let mut targets: Vec<Value> = Vec::new\(\)') {
        throw "Agent device.list must start from an empty external-pack target list"
    }
    $basePack = Get-Content (Join-Path $repo "targets\base\target.json") -Raw -Encoding UTF8
    if ($basePack -notmatch '"id":\s*"base"' -or $basePack -notmatch '"variants"') {
        throw "targets/base/target.json must provide the external starter pack"
    }
    foreach ($id in @("cfg-analyze_cmd", "btn-analyze-run", "btn-memory-analyze", "memory-report", "btn-quick-export", "btn-quick-import", "serial-auto-reconnect", "serial-port-info", "onb-template", "btn-template-refresh", "onb-template-info")) {
        if ($page -notmatch ('id="' + $id + '"')) { throw "workbench missing element $id" }
    }
    if ($page -notmatch 'data-cfg-tab="tools"') { throw "workbench missing Tools config tab" }
    if ($page -match 'id="onb-core"><option' -or $page -match '<option value="cortex-m0">') {
        throw "workbench must not hardcode onboarding core options"
    }
    foreach ($needle in @("renderMemoryReport", "recallSerialHistory", "scheduleSerialReconnect", "serial.quickExport", "serial.quickImport", 'case "templates"', "fillOnbTemplateOptions", "templateId")) {
        if ($page -notmatch [regex]::Escape($needle)) { throw "workbench missing $needle" }
    }
    if ($page -match 'STM32F407VG|HC32F460|CIU32L0') {
        throw "workbench page must not hardcode MCU model names"
    }
}

Check "Workbench English UI and config layout" {
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    if ($page -match '[\u4e00-\u9fff]') { throw "workbench.html contains Chinese UI text; the workbench UI must stay English" }
    $serialBar = [regex]::Match($page, '(?s)<header id="serial-bar">(.*?)</header>').Groups[1].Value
    if ($serialBar -notmatch 'id="serial-position"') { throw "serial-position selector must live in the serial bar" }
    $tabsRow = [regex]::Match($page, '(?s)<div class="tabs">(.*?)</div>').Groups[1].Value
    if ($tabsRow -match 'id="serial-position"') { throw "serial-position selector must not sit in the main tab bar" }
    $presetPane = [regex]::Match($page, '(?s)data-cfg-pane="preset">(.*?)<div class="cfg-pane').Groups[1].Value
    if ($presetPane -notmatch 'id="btn-redetect"') { throw "Re-detect button must live in the Preset pane" }
    $buildPane = [regex]::Match($page, '(?s)data-cfg-pane="build">(.*?)<div class="cfg-pane').Groups[1].Value
    if ($buildPane -notmatch 'id="btn-toolchain"' -or $buildPane -notmatch 'id="toolchain-out"') { throw "Toolchain controls must stay in the Build pane" }
    if ($buildPane -match 'id="btn-redetect"|id="btn-perms"|id="btn-diag"|id="btn-devices"') { throw "Build pane still mixes unrelated project/maintenance controls" }
    $debugPane = [regex]::Match($page, '(?s)data-cfg-pane="debug">(.*?)<div class="cfg-pane').Groups[1].Value
    if ($debugPane -notmatch 'id="btn-devices"') { throw "Target refresh must live in the Debug pane" }
    $toolsStart = $page.IndexOf('data-cfg-pane="tools"')
    $toolsEnd = $page.IndexOf('id="tab-serialpane"', $toolsStart)
    if ($toolsStart -lt 0 -or $toolsEnd -le $toolsStart) { throw "cannot locate Tools pane" }
    $toolsPane = $page.Substring($toolsStart, $toolsEnd - $toolsStart)
    if ($toolsPane -notmatch 'id="btn-perms"' -or $toolsPane -notmatch 'id="btn-reload"' -or $toolsPane -notmatch 'id="btn-diag"') { throw "Maintenance controls must live in the Tools pane" }
}

Check "Project artifact containment wiring" {
    $artifact = Read-Source (Join-Path $repo "agent\src\artifact.rs")
    foreach ($needle in @("pub fn resolve_project_artifact", "pub fn canonical_project_path", "canonicalize", "starts_with", "outside the project root")) {
        if ($artifact -notmatch [regex]::Escape($needle)) { throw "agent artifact containment missing $needle" }
    }
    $flash = Read-Source (Join-Path $repo "agent\src\flash.rs")
    $debug = Read-Source (Join-Path $repo "agent\src\debug.rs")
    $agentInspect = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    $agentMemory = Read-Source (Join-Path $repo "agent\src\memory.rs")
    if ($flash -notmatch 'resolve_project_artifact') { throw "flash command builder must validate project containment" }
    if ($debug -notmatch 'resolve_project_artifact') { throw "debug start must validate project containment" }
    if ($agentInspect -notmatch 'canonical_project_path' -or $agentInspect -notmatch 'file_glob_and_inspection_do_not_follow_external_symlinks') {
        throw "agent inspect/glob missing canonical project containment or symlink regression test"
    }
    foreach ($needle in @('struct ProjectFs', 'ProjectFs::new(root)', 'project_inspect_ignores_external_symlink_metadata', 'fn read_debug_hints(root: &Path, fs: &ProjectFs)', 'fn read_mcu_tools(root: &Path, fs: &ProjectFs)', 'fn read_ide_settings(root: &Path, fs: &ProjectFs)', 'fn read_presets(root: &Path, fs: &ProjectFs, file: &Path)', 'fn read_build_presets(root: &Path, fs: &ProjectFs, file: &Path)', 'fn read_toolchain_dirs(root: &Path, fs: &ProjectFs, file: &Path)')) {
        if ($agentInspect -notmatch [regex]::Escape($needle)) { throw "agent inspect metadata containment wiring missing: $needle" }
    }
    if ($agentInspect -match 'std::fs::read_to_string\(root\.join\(' -or $agentInspect -match 'std::fs::read_to_string\(&root\.join\(' -or $agentInspect -match 'std::fs::read_dir\(root\.join\(') {
        throw "agent inspect must read automatic project metadata through ProjectFs containment"
    }
    if ($agentMemory -notmatch 'resolve_project_artifact' -or $agentMemory -notmatch 'analyze_rejects_file_and_directory_symlinks_outside_project') {
        throw "agent memory.analyze missing project artifact containment or symlink regression test"
    }
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    if ($pluginLib -notmatch 'external_symlink_metadata_never_reaches_saved_config') {
        throw "plugin missing external-symlink metadata saved-config regression test"
    }
    if ($pluginConfig -notmatch 'pub fn is_safe_project_path') { throw "plugin config missing safe project path helper" }
    if ($pluginConfig -notmatch 'is_safe_project_path\(s\)') { throw "apply_detected must reject unsafe mcu-tools elfPattern" }
    if ($pluginLib -notmatch 'is_safe_project_path\(explicit\)' -or $pluginLib -notmatch 'is_safe_project_path\(&pattern\)') {
        throw "debug_elf/flash_artifact must fail closed on unsafe paths"
    }
    foreach ($testName in @("rejects_project_external_artifact_before_command_build", "rejects_external_elf_before_starting_server", "external_elf_pattern_fails_closed_for_debug_and_flash", "unsafe_detected_elf_pattern_is_not_adopted")) {
        $found = ($flash -match $testName) -or ($debug -match $testName) -or ($pluginLib -match $testName) -or ($pluginConfig -match $testName)
        if (-not $found) { throw "missing regression test: $testName" }
    }
}

Check "CMake build preset and toolchain hint wiring" {
    $agentInspect = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    foreach ($needle in @("read_build_presets", '"buildPresets"', "read_toolchain_dirs", '"toolchainDirs"', "read_toolchain_hints", '"toolchainHints"')) {
        if ($agentInspect -notmatch [regex]::Escape($needle)) { throw "Agent inspect missing $needle" }
    }
    $agentMain = Read-Source (Join-Path $repo "agent\src\main.rs")
    foreach ($needle in @("riscv-nuclei-elf", "automatic_toolchain_path_dirs", "detect_toolchain_with", "ToolchainProber", "detect_toolchain_never_executes_project_supplied_toolchain_hint", "RecordingProber")) {
        if ($agentMain -notmatch [regex]::Escape($needle)) { throw "Agent toolchain detection missing $needle" }
    }
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    foreach ($needle in @("configure_preset", "effective_configure_preset", "buildPresets", "use_build_profiles")) {
        if ($pluginConfig -notmatch [regex]::Escape($needle)) { throw "plugin config missing buildPreset support: $needle" }
    }
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    foreach ($needle in @("effective_configure_preset", '"configure_preset"', "toolchain_detect_params", "toolchain_detect_does_not_forward_project_toolchain_hints", "selected_preset_prefers_matching_artifact_among_multiple_matches")) {
        if ($pluginLib -notmatch [regex]::Escape($needle)) { throw "plugin missing $needle handling" }
    }
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    if ($page -notmatch 'id="cfg-configure_preset"') { throw "workbench missing configure preset field" }
    if ($page -notmatch 'd\.buildPresets') { throw "workbench missing buildPresets detection handling" }
    foreach ($needle in @('id="project-toolchain-hints"', "renderToolchainHints", "applyToolchainHint", "toolchainHints", "not executed automatically")) {
        if ($page -notmatch [regex]::Escape($needle)) { throw "workbench missing project toolchain hint UI: $needle" }
    }
}

Check "cJTAG and mcu-tools metadata wiring" {
    $agentFlash = Read-Source (Join-Path $repo "agent\src\flash.rs")
    $agentDebug = Read-Source (Join-Path $repo "agent\src\debug.rs")
    $agentInspect = Read-Source (Join-Path $repo "agent\src\inspect.rs")
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    foreach ($needle in @("cJTAG", "-JTAGConf", "probe-rs does not support cJTAG", "jlink_cjtag_flash_uses_jtagconf_and_cjtag_script", "probe_rs_rejects_cjtag_flash_instead_of_falling_back_to_swd")) {
        if ($agentFlash -notmatch [regex]::Escape($needle)) { throw "Agent flash missing cJTAG support/test: $needle" }
    }
    foreach ($needle in @("cjtag", "probe-rs does not support cJTAG", "jlink_gdbserver_cjtag_uses_jtagconf_and_probe_rs_rejects_cjtag")) {
        if ($agentDebug -notmatch [regex]::Escape($needle)) { throw "Agent debug missing cJTAG support/test: $needle" }
    }
    foreach ($needle in @("debugProtocol", "debugDevice", "debugSpeed", "debugProbeRsChip", "flashBackend", "flashFile", "flashAddress", "flashErase", "flashReset", "flashRun")) {
        if ($agentInspect -notmatch $needle) { throw "Agent inspect missing mcu-tools metadata field: $needle" }
    }
    foreach ($needle in @("cjtag", "debugProtocol", "debugDevice", "debugSpeed", "flashBackend", "mcu_tools_metadata_prefills_cjtag_jlink_and_flash_settings")) {
        if ($pluginConfig -notmatch [regex]::Escape($needle)) { throw "plugin config missing cJTAG/mcu-tools handling: $needle" }
    }
    if ($page -notmatch '<option value="cjtag">cJTAG') { throw "workbench missing cJTAG protocol option" }
}

Check "RISC-V toolchain detection wiring" {
    $agentMain = Read-Source (Join-Path $repo "agent\src\main.rs")
    $page = Read-Page (Join-Path $pluginDir "web\workbench.html")
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    foreach ($needle in @("riscvGcc", "riscvGdb", "riscvReady", "toolchains", "toolchain_profiles")) {
        if ($agentMain -notmatch $needle) { throw "Agent toolchain detection missing $needle" }
    }
    foreach ($needle in @("riscvGcc", "riscvGdb", "riscvReady", "toolchain_gcc", "toolchain_family", "gcc-options")) {
        if ($page -notmatch $needle) { throw "workbench toolchain output missing $needle" }
    }
    foreach ($needle in @("apply_toolchain_hints", "toolchain_candidates_from_result", "sibling_gdb_from_gcc", "sibling_tool_from_gcc", '"cc"', '"cxx"', '"gdb"')) {
        if ($pluginLib -notmatch [regex]::Escape($needle)) { throw "plugin missing toolchain handling: $needle" }
    }
    foreach ($id in @("btn-preset-clear", "btn-toolchain-reset", "btn-target-clear", "btn-gdb-reset", "btn-flash-probe", "toolchain-summary", "device-warnings")) {
        if ($page -notmatch ('id="' + $id + '"')) { throw "workbench missing element $id" }
    }
    if ($page -notmatch 'id="cfg-preset"[^>]*type="text"') { throw "preset field must be manually editable" }
    if ($page -notmatch 'id="preset-saved-list"') { throw "saved preset list missing" }
    if ($page -notmatch 'id="btn-preset-save"') { throw "save preset button missing" }
    if ($page -notmatch 'saved_presets') { throw "workbench missing saved_presets handling" }
    if ($page -notmatch 'id="cfg-target-select"[^>]*type="text"') { throw "target field must support manual input" }
    if ($page -notmatch 'id="target-profiles"') { throw "target datalist missing" }
    if ($page -notmatch 'id="cfg-toolchain_family"') { throw "toolchain_family selector missing" }
    if ($page -notmatch 'id="cfg-toolchain_gcc"') { throw "toolchain_gcc input missing" }
    if ($page -notmatch 'id="config-tabs"') { throw "Config left tab bar missing" }
    foreach ($tab in @("preset", "build", "flash", "debug")) {
        if ($page -notmatch ('data-cfg-tab="' + $tab + '"')) { throw "Config tab missing: $tab" }
    }
    if ($page -notmatch '(?s)data-tab="config".*?data-tab="debug".*?data-tab="output"') {
        throw "top tabs must be ordered Config, Debug, Output"
    }
    if ($page -notmatch 'grid-template-columns:\s*minmax\(') {
        throw "Config field labels must render to the left of controls"
    }
    $manifest = Get-Content (Join-Path $pluginDir "plugin.toml") -Raw
    if ($manifest -notmatch '(?ms)\[\[contributes\.views\]\].*?id\s*=\s*"embedded\.workbench".*?header\s*=\s*"none"') {
        throw "workbench view must use header = none to render its own inline Embedded header"
    }
    if ($page -notmatch 'id="view-title">Embedded<' -or $page -notmatch 'id="output-context-menu"' -or $page -notmatch 'id="ctx-clear-output"' -or $page -notmatch 'function clearBuildOutput') {
        throw "workbench missing inline Embedded title or Output Clear-context menu"
    }
    if ($page -notmatch 'function classifyLogLine' -or $page -notmatch 'function appendBuildLogChunk' -or $page -notmatch 'function setLogLineElement' -or $page -notmatch '\.log-line\.log-error::before' -or $page -notmatch '\.log-line\.log-warn::before' -or $page -notmatch '\.log-line\.log-ok::before') {
        throw "workbench output log must highlight error/warn/ok lines with icons incrementally"
    }
    if ($page -match 'renderBuildLogHtml' -or $page -match '\.innerHTML\s*=\s*renderBuild') {
        throw "workbench output log must not rebuild the whole HTML on every append"
    }
    if ($page -notmatch 'details\.hint\s*\{' -or $page -notmatch 'button\.small\s*\{') {
        throw "workbench missing highlighted interactive control styles"
    }
    if ($page -match 'type="number"') { throw "workbench numeric fields must be directly editable text inputs" }
    foreach ($needle in @('function clampBoundedNumeric', 'data-min="100"', 'data-max="50000"', 'data-min="0"', 'data-max="65535"', 'data-max="5000"', 'data-min="300"', 'data-max="4000000"', 'id="btn-baud-presets"', 'id="baud-menu"', 'id="version-info"', 'id="version-detail"', 'agentVersionMissing', 'function selectCopyAreaContents', 'function copyPlainText', 'id="tab-output" class="tabpane" tabindex="0"', 'id="serial-log-wrap" tabindex="0"', 'function recentValues', 'function rememberRecent', 'preset_history', 'target_history', 'dataset.applied', 'Probe speed kHz (100–50000; Flash &amp; Debug)', 'id="protocol-hint"', 'id="flash-protocol-hint"', 'id="btn-apply-metadata"', 'config.applyMetadata', 'function renderProtocolHint', 'function hasProjectMetadata', 'function syncMetadataButton', 'No mcu-tools.toml metadata', 'mcu-tools.toml specifies')) {
        if ($page -notmatch [regex]::Escape($needle)) { throw "workbench numeric/version/copy/recent wiring missing: $needle" }
    }
    if ($page -match 'baud-options') { throw "serial baud must not use a redundant native datalist" }
    $buildNumberPath = Join-Path $repo 'BUILD_NUMBER'
    if (-not (Test-Path -LiteralPath $buildNumberPath)) { throw "BUILD_NUMBER missing" }
    if ((Get-Content -Raw -LiteralPath $buildNumberPath).Trim() -notmatch '^\d{3}$') { throw "BUILD_NUMBER must be exactly 3 digits" }
    $agentMain = Read-Source (Join-Path $repo "agent\src\main.rs")
    if ($agentMain -notmatch 'fn agent_version\(\)' -or $agentMain -notmatch 'include_str!\("\.\./\.\./BUILD_NUMBER"\)' -or $agentMain -notmatch '"agentVersion": agent_version\(\)' -or $agentMain -notmatch 'job_timeout_terminates_a_hung_process' -or $agentMain -notmatch 'flash_output_flood_is_collapsed_and_aborted') {
        throw "Agent build version or job-timeout wiring missing"
    }
    $agentJobs = Read-Source (Join-Path $repo "agent\src\jobs.rs")
    if ($agentJobs -notmatch 'timeoutMs' -or $agentJobs -notmatch 'timedOut' -or $agentJobs -notmatch 'kill_process_tree' -or $agentJobs -notmatch 'FlashOutputGuard' -or $agentJobs -notmatch 'outputFlood' -or $agentJobs -notmatch 'forward_job_output') {
        throw "Agent job timeout/tree-kill/flood-guard wiring missing"
    }
    $agentFlash = Read-Source (Join-Path $repo "agent\src\flash.rs")
    if ($agentFlash -notmatch 'timeoutMs' -or $agentFlash -notmatch '120_000') {
        throw "Agent flash timeout wiring missing"
    }
    if ($agentFlash -match 'exec SetCompareMode 0' -or $agentFlash -notmatch 'jlink_script_keeps_standard_pre_flash_compare') {
        throw "Agent J-Link standard pre-flash compare guard missing (must not force SetCompareMode 0)"
    }
    $pluginConfig = Read-Source (Join-Path $pluginDir "src\config.rs")
    foreach ($needle in @("target_profile", "target_history", "preset_history", "toolchain_family", "toolchain_gcc", "saved_presets", "serial_baud_history", "mcu_tools_prefilled")) {
        if ($pluginConfig -notmatch $needle) { throw "config missing $needle persistence" }
    }
    if ($page -notmatch 'serial_baud_history' -or $page -notmatch 'customBaudHistory') {
        throw "workbench missing saved custom baud history wiring"
    }
    $pluginLib = Read-Source (Join-Path $pluginDir "src\lib.rs")
    foreach ($needle in @("fn on_agent_stopped", "stale_agent_handle_is_replaced_on_next_event", "agent_write_failure_clears_session_and_next_event_restarts_agent", "mcu_tools_metadata_prefills_only_once_and_preserves_user_choices", "metadata_fills_empty_fields_and_apply_button_restores_protocol", "partial_empty_metadata_fields_preserve_explicit_jlink_protocol", "apply_metadata_reports_error_when_project_has_no_metadata", "version_state_clears_on_agent_stop_and_ping_failure", "native_flash_rejects_protocol_mismatch_before_launch", "flash_protocol_mismatch", "apply_mcu_tools_metadata", "fill_empty_mcu_metadata", "op_apply_metadata", "mcu_tools_prefilled", "fn plugin_version()", "Pending::Version", "agent_version_missing", "speed={}")) {
        if ($pluginLib -notmatch [regex]::Escape($needle)) { throw "plugin missing stale-Agent recovery or version wiring/test: $needle" }
    }
    if ($pluginLib -notmatch [regex]::Escape('include_str!("../../BUILD_NUMBER")')) {
        throw "plugin missing BUILD_NUMBER include"
    }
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
                '"protocolVersion":"1.0"', 'platform":"windows"', '"ready":true', 'riscvGcc', 'riscvGdb', '"toolchains":', '"presets":[', 'CMakeLists.txt',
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
    foreach ($needle in @("wasm32-wasip2", "SHA256SUMS.txt", "registry", "verify.ps1", "openidea-embedded-bundle", "BUNDLE_INSTALL.md")) {
        if ($releaseText -notmatch [regex]::Escape($needle)) { throw "release.ps1 missing expected step: $needle" }
    }
    $preReviewScript = Join-Path $repo "scripts\pre_review.ps1"
    if (-not (Test-Path $preReviewScript)) { throw "missing scripts\pre_review.ps1" }
    $preTokens = $null
    $preErrors = $null
    [System.Management.Automation.Language.Parser]::ParseFile($preReviewScript, [ref]$preTokens, [ref]$preErrors) | Out-Null
    if ($preErrors -and $preErrors.Count -gt 0) {
        throw "scripts/pre_review.ps1 parse error: $($preErrors[0].Message)"
    }
    $preText = Get-Content $preReviewScript -Raw
    foreach ($needle in @("Plugin manifest and package requirements", "Security review regressions", "Release package matches workspace source", "Release assets, bundles and SHA256SUMS", "Registry draft matches release", "Marketplace documentation")) {
        if ($preText -notmatch [regex]::Escape($needle)) { throw "pre_review.ps1 missing expected check: $needle" }
    }
    $bundleGuide = Join-Path $repo "docs\BUNDLE_INSTALL.md"
    if (-not (Test-Path $bundleGuide)) { throw "missing docs\BUNDLE_INSTALL.md" }
    $bundleGuideText = Get-Content $bundleGuide -Raw -Encoding UTF8
    foreach ($needle in @("openidea-embedded-agent", "wjsxgd.embedded-", "targets/", "templates/", "Settings > Plugins", "Refresh targets", "Refresh")) {
        if ($bundleGuideText -notmatch [regex]::Escape($needle)) { throw "BUNDLE_INSTALL.md missing expected guidance: $needle" }
    }
    $readmeText = Get-Content (Join-Path $repo "README.md") -Raw -Encoding UTF8
    $readmeZhText = Get-Content (Join-Path $repo "README.zh-CN.md") -Raw -Encoding UTF8
    if ($readmeText -notmatch 'openidea-embedded-bundle-<version>' -or $readmeZhText -notmatch 'openidea-embedded-bundle-<version>') {
        throw "README installation docs must mention the combined bundle asset"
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

Check "Combined installation bundle contents" {
    $manifest = Get-Content (Join-Path $pluginDir "plugin.toml") -Raw
    $versionMatch = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $versionMatch.Success) { throw "plugin.toml version missing" }
    $pluginVersion = $versionMatch.Groups[1].Value
    $bundles = @(
        @{ Name = "openidea-embedded-bundle-$pluginVersion-windows-x64.zip"; Agent = "openidea-embedded-agent-windows-x86_64.exe" },
        @{ Name = "openidea-embedded-bundle-$pluginVersion-linux-x64.zip"; Agent = "openidea-embedded-agent-linux-x86_64" }
    )
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $checked = 0
    foreach ($bundle in $bundles) {
        $path = Join-Path $releaseDir $bundle.Name
        if (-not (Test-Path -LiteralPath $path)) { continue }
        $checked++
        $zip = [System.IO.Compression.ZipFile]::OpenRead($path)
        try {
            $entries = @($zip.Entries | ForEach-Object { $_.FullName -replace '\\', '/' })
            foreach ($required in @(
                $bundle.Agent,
                "wjsxgd.embedded-$pluginVersion.oiplugin",
                "INSTALL.md",
                "targets/base/target.json",
                "targets/hc32f460/target.json",
                "targets/ciu32l0/target.json",
                "templates/generic-cortex-m/template.json",
                "templates/generic-riscv32/template.json",
                "templates/generic-riscv64/template.json"
            )) {
                if ($entries -notcontains $required) { throw "$($bundle.Name) missing $required" }
            }
            if ($entries -match '^(docs/|\.git|plugin/|agent/)') { throw "$($bundle.Name) contains unexpected source paths" }
        } finally {
            $zip.Dispose()
        }
    }
    if ($checked -eq 0) {
        Write-Host "No combined bundle staged in release-out yet (generated by release.ps1)."
    }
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
        "openidea-embedded-templates-$pluginVersion.zip",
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
