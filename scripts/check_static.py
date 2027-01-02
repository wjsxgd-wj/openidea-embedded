#!/usr/bin/env python3
"""Portable static checks (no PowerShell/WSL required).

Covers the release-independent part of scripts/verify.ps1 so Linux/CI can run
it: required docs, version + lockfile consistency, manifest/permissions/command
references, target/template files, build number wiring, private paths, and the
VERIFICATION U-series continuity. It does NOT verify release assets (release-out),
wasm builds, unit tests or the signed plugin package.
"""
import re
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
PLUGIN = ROOT / "plugin"
errors: list[str] = []


def check(condition: bool, message: str) -> None:
    if not condition:
        errors.append(message)


def text(path: Path, label: str | None = None) -> str:
    label = label or str(path.relative_to(ROOT))
    if not path.is_file():
        errors.append(f"missing {label}")
        return ""
    return path.read_text(encoding="utf-8")


def toml(path: Path, label: str | None = None) -> dict:
    raw = text(path, label)
    if not raw:
        return {}
    try:
        return tomllib.loads(raw)
    except tomllib.TOMLDecodeError as exc:
        errors.append(f"invalid TOML in {label or path.relative_to(ROOT)}: {exc}")
        return {}


# 1. Required docs and files -------------------------------------------------
required_docs = [
    "docs/SPECIFICATION.md",
    "docs/IMPLEMENTATION_PLAN.md",
    "docs/VERIFICATION.md",
    "docs/STRESS.md",
    "docs/PRODUCTIZATION_PLAN.md",
    "docs/REVIEW_REMEDIATION_PLAN.md",
    "targets/README.md",
    "templates/README.md",
]
for rel in required_docs:
    check((ROOT / rel).is_file(), f"missing {rel}")

# 2. Version consistency -----------------------------------------------------
manifest = toml(PLUGIN / "plugin.toml")
plugin_cargo = toml(PLUGIN / "Cargo.toml")
root_cargo = toml(ROOT / "Cargo.toml")
plugin_version = manifest.get("version", "")
check(
    isinstance(plugin_version, str) and re.fullmatch(r"\d+\.\d+\.\d+", plugin_version or "") is not None,
    f"plugin.toml version invalid: {plugin_version!r}",
)
check(plugin_cargo.get("package", {}).get("version") == plugin_version,
      "plugin/Cargo.toml version does not match plugin.toml")
check(root_cargo.get("workspace", {}).get("package", {}).get("version") == plugin_version,
      "workspace Cargo.toml version does not match plugin.toml")

root_lock = toml(ROOT / "Cargo.lock")
root_versions = {p.get("name"): p.get("version") for p in root_lock.get("package", [])}
for pkg in ("openidea-embedded-agent", "embedded-protocol"):
    check(root_versions.get(pkg) == plugin_version,
          f"Cargo.lock {pkg} version does not match workspace version ({plugin_version})")

plugin_lock = toml(PLUGIN / "Cargo.lock")
plugin_pkgs = plugin_lock.get("package", [])
check(any(p.get("name") == "openidea-embedded-plugin" and p.get("version") == plugin_version
          for p in plugin_pkgs),
      "plugin/Cargo.lock openidea-embedded-plugin version does not match plugin.toml")
check(any(p.get("name") == "openidea-plugin" and
          str(p.get("source", "")).startswith("git+https://github.com/l0ng-ai/openidea?tag=")
          for p in plugin_pkgs),
      "plugin/Cargo.lock must pin openidea-plugin from the OpenIDEA git tag")

# 3. Manifest / capabilities / command references ---------------------------
raw_manifest = text(PLUGIN / "plugin.toml")
check(manifest.get("id") == "wjsxgd.embedded", "plugin id is not wjsxgd.embedded")
check(manifest.get("categories") == ["tools"], "manifest categories must be [\"tools\"]")
check(manifest.get("engines", {}).get("openidea") == "^1.24", "engines.openidea pin missing")

optional = manifest.get("capabilities", {}).get("optional", [])
for cap in ("project.read", "storage", "process:openidea-embedded-agent", "project.write", "editor.read"):
    check(cap in optional, f"optional capability missing: {cap}")
reasons = manifest.get("capabilities", {}).get("reasons", {})
for cap in optional:
    check(cap in reasons and bool(str(reasons[cap]).strip()),
          f"capability reason missing for {cap}")
check('"ide.commands"' not in raw_manifest, "unexpected ide.commands capability")
check('"net:' not in raw_manifest, "unexpected network capability in manifest")
check('"events"' not in raw_manifest, "unexpected events capability in manifest")

commands = manifest.get("contributes", {}).get("commands", [])
command_ids = [c.get("id", "") for c in commands]
check(len(command_ids) > 0, "plugin.toml declares no commands")
check(len(set(command_ids)) == len(command_ids), "plugin.toml has duplicate command ids")
for cid in command_ids:
    check(re.fullmatch(r"[a-z0-9][a-z0-9._-]{0,63}", cid) is not None, f"invalid command id: {cid!r}")

contrib = manifest.get("contributes", {})
for section in ("menus", "keymaps"):
    for entry in contrib.get(section, []):
        ref = entry.get("command")
        check(ref in command_ids, f"{section} references undeclared command: {ref!r}")
for c in commands:
    icon = c.get("icon")
    if icon:
        check((PLUGIN / icon).is_file(), f"command icon missing: {icon}")
icon = manifest.get("icon")
if icon:
    check((PLUGIN / icon).is_file(), f"plugin icon missing: {icon}")
    icon_path = PLUGIN / icon
    if icon_path.is_file():
        check(icon_path.stat().st_size <= 16384, "plugin icon exceeds 16 KiB")
views = contrib.get("views", [])
check(len(views) > 0, "plugin.toml view contribution missing")
for view in views:
    web = view.get("web")
    if web:
        check((PLUGIN / web).is_file(), f"view web file missing: {web}")

for rel in ("icons/embedded.svg", "web/workbench.html", "web/shared.js", "web/shared.css", "README.md", "LICENSE"):
    check((PLUGIN / rel).is_file(), f"missing plugin/{rel}")

plugin_readme = text(PLUGIN / "README.md")
for cap in ("project.read", "storage", "process:openidea-embedded-agent", "project.write", "editor.read"):
    check(cap in plugin_readme, f"plugin README does not explain {cap}")

workbench = text(PLUGIN / "web" / "workbench.html")
workbench_text = workbench
for src in re.findall(r'<script\b[^>]*\bsrc="([^"]+)"', workbench):
    if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", src):
        continue
    script_path = PLUGIN / "web" / src
    if script_path.is_file():
        workbench_text += "\n" + script_path.read_text(encoding="utf-8")
check(re.search(r"[\u4e00-\u9fff]", workbench_text) is None,
      "workbench page scripts contain non-English UI text")

# 4. External packs / templates ----------------------------------------------
for rel in (
    "targets/base/target.json",
    "targets/hc32f460/target.json",
    "targets/hc32f460/HC32F460-Series.yaml",
    "targets/ciu32l0/target.json",
    "targets/ciu32l0/CIU32L0_Series.yaml",
    "templates/generic-cortex-m/template.json",
    "templates/generic-cortex-m/CMakeLists.txt",
    "templates/generic-cortex-m/cmake/arm-gcc.cmake",
    "templates/generic-riscv32/template.json",
    "templates/generic-riscv32/cmake/riscv-gcc.cmake",
    "templates/generic-riscv64/template.json",
):
    check((ROOT / rel).is_file(), f"missing {rel}")

# 5. BUILD_NUMBER wiring -----------------------------------------------------
build_number = text(ROOT / "BUILD_NUMBER").strip()
check(re.fullmatch(r"\d{3}", build_number) is not None, "BUILD_NUMBER must be 3 digits")
for rel in ("agent/src/main.rs", "plugin/src/lib.rs"):
    check('include_str!("../../BUILD_NUMBER")' in text(ROOT / rel),
          f"{rel} does not include BUILD_NUMBER")

# 6. Private development paths ----------------------------------------------
private_patterns = [
    "D:/" + "arm" + "tools",
    "D:" + "\\openidea",
    "G:" + "/work",
    "C:/Users/" + "pei" + "ga",
]
for source_dir in ("agent/src", "plugin/src", "scripts"):
    base = ROOT / source_dir
    for path in sorted(base.rglob("*")):
        if path.suffix not in {".rs", ".ps1", ".py"} or not path.is_file():
            continue
        content = path.read_text(encoding="utf-8", errors="replace")
        for pattern in private_patterns:
            check(pattern not in content, f"private development path in {path.relative_to(ROOT)}")

# 7. VERIFICATION U-series and README scope ----------------------------------
verification = text(ROOT / "docs/VERIFICATION.md")
u_ids = {int(m) for m in re.findall(r"\bU(\d+)\b", verification)}
check(bool(u_ids), "docs/VERIFICATION.md has no U-series items")
if u_ids:
    expected = set(range(1, max(u_ids) + 1))
    missing = sorted(expected - u_ids)
    check(not missing, f"docs/VERIFICATION.md missing U ids: {missing[:10]}")
    check(max(u_ids) >= 114, "docs/VERIFICATION.md U series unexpectedly short")

for rel in ("README.md", "README.zh-CN.md"):
    readme_text = text(ROOT / rel)
    for stale in ("U01–U91", "U01-U91"):
        check(stale not in readme_text, f"{rel} still contains stale U range {stale}")
    latest = max(u_ids) if u_ids else 0
    check(f"U01–U{latest}" in readme_text or f"U01–U{latest}" in readme_text,
          f"{rel} directory tree should mention current U range U01–U{latest}")

if errors:
    print("check_static: FAILED")
    for err in errors:
        print(f"  - {err}")
    sys.exit(1)
print(f"check_static: ok ({len(u_ids)} U items, plugin {plugin_version}, build {build_number})")
