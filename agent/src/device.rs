//! Target/device metadata for the workbench and the new-project wizard.
//!
//! Agent keeps only a small fallback catalogue and a generic **external target
//! pack** loader. A pack is a directory with `target.json` plus an optional
//! probe-rs chip description YAML; adding a new MCU family means dropping a
//! pack into a pack directory, not rebuilding Agent. Nothing here touches a
//! probe or target.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::toolpath;

fn target(
    name: &str,
    core: &str,
    flash_start: u64,
    flash_size: u64,
    ram_start: u64,
    ram_size: u64,
) -> Value {
    json!({
        "id": name.to_ascii_lowercase(),
        "name": name,
        "core": core,
        "flashStart": format!("0x{flash_start:08X}"),
        "flashSize": flash_size,
        "ramStart": format!("0x{ram_start:08X}"),
        "ramSize": ram_size,
        "jlinkDevice": name,
        "probeRsChip": name,
        "hasBuiltinTarget": false,
        "source": "builtin",
    })
}

/// Small generic fallback catalogue. Vendor-specific families (HC32F460,
/// CIU32L0, ...) live in external target packs under `targets/` or the user's
/// pack directory.
pub fn catalog() -> Vec<Value> {
    vec![
        target("STM32F030F4", "cortex-m0", 0x0800_0000, 16 * 1024, 0x2000_0000, 4 * 1024),
        target("STM32F103C8", "cortex-m3", 0x0800_0000, 64 * 1024, 0x2000_0000, 20 * 1024),
        target("STM32F407VG", "cortex-m4", 0x0800_0000, 1024 * 1024, 0x2000_0000, 128 * 1024),
        target("STM32F429ZI", "cortex-m4", 0x0800_0000, 2048 * 1024, 0x2000_0000, 256 * 1024),
        target("STM32G071RB", "cortex-m0plus", 0x0800_0000, 128 * 1024, 0x2000_0000, 36 * 1024),
        target("STM32L432KC", "cortex-m4", 0x0800_0000, 256 * 1024, 0x2000_0000, 64 * 1024),
        target("STM32H743VI", "cortex-m7", 0x0800_0000, 2048 * 1024, 0x2000_0000, 1024 * 1024),
        target("nRF52832_xxAA", "cortex-m4", 0x0000_0000, 512 * 1024, 0x2000_0000, 64 * 1024),
        target("nRF52840_xxAA", "cortex-m4", 0x0000_0000, 1024 * 1024, 0x2000_0000, 256 * 1024),
        target("RP2040", "cortex-m0plus", 0x1000_0000, 2048 * 1024, 0x2000_0000, 264 * 1024),
        target("SAMD21G18A", "cortex-m0plus", 0x0000_0000, 256 * 1024, 0x2000_0000, 32 * 1024),
        target("LPC1768", "cortex-m3", 0x0000_0000, 512 * 1024, 0x1000_0000, 64 * 1024),
        target("GD32F303RC", "cortex-m4", 0x0800_0000, 256 * 1024, 0x2000_0000, 48 * 1024),
        target("ATSAM3X8E", "cortex-m3", 0x0008_0000, 512 * 1024, 0x2000_0000, 96 * 1024),
    ]
}

fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

fn user_target_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(value).join("openidea-embedded").join("targets"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|value| {
                PathBuf::from(value)
                    .join("Library")
                    .join("Application Support")
                    .join("openidea-embedded")
                    .join("targets")
            })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(xdg).join("openidea-embedded").join("targets"));
        }
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|value| {
                PathBuf::from(value)
                    .join(".config")
                    .join("openidea-embedded")
                    .join("targets")
            })
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

/// Collects target-pack directories in priority order: request `pack_dirs`,
/// env `OPENIDEA_EMBEDDED_TARGET_DIRS`, project-local `.openidea/embedded-targets`,
/// user config directory, and `targets/` next to the Agent executable.
pub fn pack_dirs_from_params(params: &Value) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(list) = params.get("pack_dirs").and_then(Value::as_array) {
        for item in list {
            if let Some(path) = item
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                dirs.push(PathBuf::from(path));
            }
        }
    }
    if let Ok(value) = std::env::var("OPENIDEA_EMBEDDED_TARGET_DIRS") {
        for path in std::env::split_paths(&value) {
            if !path.as_os_str().is_empty() {
                dirs.push(path);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join(".openidea").join("embedded-targets"));
    }
    if let Some(dir) = user_target_dir() {
        dirs.push(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("targets"));
    }
    let mut seen = HashSet::new();
    dirs.retain(|dir| {
        let key = dir.to_string_lossy().to_ascii_lowercase();
        seen.insert(key)
    });
    dirs
}

fn variant_names_from_yaml(text: &str) -> Vec<String> {
    let mut in_variants = false;
    let mut item_indent: Option<usize> = None;
    let mut names = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if trimmed == "variants:" {
            in_variants = true;
            continue;
        }
        if !in_variants || trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if indent == 0 && trimmed == "flash_algorithms:" {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("- name:") {
            let expected = *item_indent.get_or_insert(indent);
            if indent == expected {
                let name = rest.trim().trim_matches(['"', '\'']);
                if !name.is_empty() {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

fn manifest_jlink_device(manifest: &Value, variant: &str) -> String {
    if let Some(map) = manifest.get("jlink_devices").and_then(Value::as_object) {
        for (key, value) in map {
            if key.eq_ignore_ascii_case(variant)
                && let Some(device) = value.as_str().map(str::trim).filter(|v| !v.is_empty())
            {
                return device.to_string();
            }
        }
    }
    variant.to_string()
}

fn pitch(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn pack_target(
    manifest: &Value,
    pack_id: &str,
    pack_name: &str,
    pack_vendor: &str,
    pack_dir: &Path,
    variant: &str,
    parsed: &Value,
    yaml_path: Option<&Path>,
) -> Value {
    let jlink = manifest_jlink_device(manifest, variant);
    json!({
        "id": variant.to_ascii_lowercase(),
        "name": variant,
        "core": parsed["core"].as_str().unwrap_or(""),
        "flashStart": parsed["flashStart"],
        "flashSize": parsed["flashSize"],
        "ramStart": parsed["ramStart"],
        "ramSize": parsed["ramSize"],
        "jlinkDevice": jlink,
        "probeRsChip": variant,
        "hasBuiltinTarget": false,
        "source": "pack",
        "pack": {
            "id": pack_id,
            "name": pack_name,
            "vendor": pack_vendor,
            "dir": forward_slashes(&pack_dir.to_string_lossy()),
        },
        "packYamlPath": yaml_path
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
    })
}

fn apply_variant_overrides(target: &mut Value, overrides: &Value) {
    for field in [
        "core",
        "flashStart",
        "flashSize",
        "ramStart",
        "ramSize",
        "jlinkDevice",
        "probeRsChip",
    ] {
        if let Some(value) = overrides.get(field)
            && !value.is_null()
        {
            target[field] = value.clone();
        }
    }
}

fn read_target_pack(dir: &Path) -> Result<(Vec<Value>, Value), String> {
    let manifest_path = dir.join("target.json");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|error| format!("cannot read `{}`: {error}", manifest_path.display()))?;
    let manifest: Value = serde_json::from_str(&text)
        .map_err(|error| format!("invalid target.json: {error}"))?;
    if let Some(schema) = manifest.get("schema")
        && schema.as_u64() != Some(1)
    {
        return Err(format!(
            "unsupported target pack schema {} (only schema 1 is supported)",
            schema
        ));
    }
    let pack_id = pitch(&manifest, "id").ok_or("target.json needs a non-empty `id`")?;
    let pack_name = pitch(&manifest, "name").unwrap_or_else(|| pack_id.clone());
    let pack_vendor = pitch(&manifest, "vendor").unwrap_or_default();

    let yaml_rel = pitch(&manifest, "probe_rs_yaml").unwrap_or_default();
    let mut yaml_path: Option<PathBuf> = None;
    let mut yaml_text = String::new();
    if !yaml_rel.is_empty() {
        let relative = Path::new(&yaml_rel);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err("probe_rs_yaml must stay inside the pack directory".into());
        }
        let path = dir.join(relative);
        yaml_text = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        yaml_path = Some(path);
    }

    let mut targets: Vec<Value> = Vec::new();
    if !yaml_text.is_empty() {
        for variant in variant_names_from_yaml(&yaml_text) {
            let parsed = parse_chip_yaml_for(&yaml_text, Some(&variant));
            targets.push(pack_target(
                &manifest,
                &pack_id,
                &pack_name,
                &pack_vendor,
                dir,
                &variant,
                &parsed,
                yaml_path.as_deref(),
            ));
        }
    }

    if let Some(list) = manifest.get("variants").and_then(Value::as_array) {
        for item in list {
            let Some(variant) = pitch(item, "name") else {
                continue;
            };
            if let Some(existing) = targets.iter_mut().find(|target| {
                target["name"]
                    .as_str()
                    .map(|name| name.eq_ignore_ascii_case(&variant))
                    .unwrap_or(false)
            }) {
                apply_variant_overrides(existing, item);
            } else {
                let parsed = json!({
                    "core": item.get("core").cloned().unwrap_or(Value::Null),
                    "flashStart": item.get("flashStart").cloned().unwrap_or(Value::Null),
                    "flashSize": item.get("flashSize").cloned().unwrap_or(Value::Null),
                    "ramStart": item.get("ramStart").cloned().unwrap_or(Value::Null),
                    "ramSize": item.get("ramSize").cloned().unwrap_or(Value::Null),
                });
                let mut target = pack_target(
                    &manifest,
                    &pack_id,
                    &pack_name,
                    &pack_vendor,
                    dir,
                    &variant,
                    &parsed,
                    yaml_path.as_deref(),
                );
                apply_variant_overrides(&mut target, item);
                targets.push(target);
            }
        }
    }

    if targets.is_empty() {
        return Err("target pack defines no variants (need probe_rs_yaml or variants[])".into());
    }

    // Reject incomplete/invalid variants instead of letting them appear in the
    // selector (where selecting one could silently keep a previous layout).
    let mut seen_variants: HashSet<String> = HashSet::new();
    for target in &targets {
        let name = target["name"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            return Err("target pack variant has an empty name".into());
        }
        if !seen_variants.insert(name.to_ascii_lowercase()) {
            return Err(format!("target pack defines duplicate variant `{name}`"));
        }
        let core = target["core"].as_str().unwrap_or("").trim();
        if core.is_empty() {
            return Err(format!(
                "variant `{name}` has no core (add a core in probe-rs YAML or target.json variants[])"
            ));
        }
        let flash_start = target["flashStart"]
            .as_str()
            .and_then(|value| parse_num(value))
            .ok_or_else(|| format!("variant `{name}` has no valid flashStart"))?;
        let flash_size = target["flashSize"]
            .as_u64()
            .filter(|size| *size >= 1024)
            .ok_or_else(|| format!("variant `{name}` has no valid flashSize (>= 1024)"))?;
        let ram_start = target["ramStart"]
            .as_str()
            .and_then(|value| parse_num(value))
            .ok_or_else(|| format!("variant `{name}` has no valid ramStart"))?;
        let ram_size = target["ramSize"]
            .as_u64()
            .filter(|size| *size >= 256)
            .ok_or_else(|| format!("variant `{name}` has no valid ramSize (>= 256)"))?;
        if flash_start.checked_add(flash_size).is_none()
            || ram_start.checked_add(ram_size).is_none()
        {
            return Err(format!("variant `{name}` memory range overflows"));
        }
    }

    // Optional preferred chip per ambiguous J-Link device name. Every target
    // must exist in this pack so a typo cannot send probe-rs an unknown chip.
    let mut jlink_defaults = serde_json::Map::new();
    if let Some(map) = manifest.get("jlink_defaults").and_then(Value::as_object) {
        for (device, chip) in map {
            let device = device.trim();
            let Some(chip) = chip
                .as_str()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Err(format!(
                    "jlink_defaults entry `{device}` needs a non-empty chip name"
                ));
            };
            let known = targets.iter().any(|target| {
                target["name"]
                    .as_str()
                    .map(|name| name.eq_ignore_ascii_case(chip))
                    .unwrap_or(false)
                    || target["probeRsChip"]
                        .as_str()
                        .map(|value| value.eq_ignore_ascii_case(chip))
                        .unwrap_or(false)
            });
            if !known {
                return Err(format!(
                    "jlink_defaults entry `{device}` references unknown variant `{chip}`"
                ));
            }
            jlink_defaults.insert(device.to_string(), json!(chip));
        }
    }

    let summary = json!({
        "id": pack_id,
        "name": pack_name,
        "vendor": pack_vendor,
        "dir": forward_slashes(&dir.to_string_lossy()),
        "yaml": yaml_path
            .as_ref()
            .map(|path| forward_slashes(&path.to_string_lossy()))
            .unwrap_or_default(),
        "variantCount": targets.len(),
        "jlinkDefaults": jlink_defaults,
    });
    Ok((targets, summary))
}

/// Scans pack directories (each immediate subdirectory with `target.json`) and
/// returns `(targets, pack summaries, warnings)`.
pub fn scan_packs(pack_dirs: &[PathBuf]) -> (Vec<Value>, Vec<Value>, Vec<String>) {
    let mut targets: Vec<Value> = Vec::new();
    let mut packs: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for root in pack_dirs {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root) else {
            warnings.push(format!("cannot read target pack directory `{}`", root.display()));
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && path.join("target.json").is_file())
            .collect();
        children.sort();
        for dir in children {
            match read_target_pack(&dir) {
                Ok((pack_targets, summary)) => {
                    let id = summary["id"].as_str().unwrap_or("").to_ascii_lowercase();
                    if !id.is_empty() && !seen_ids.insert(id) {
                        warnings.push(format!(
                            "target pack `{}` in `{}` is ignored (same id already loaded)",
                            summary["id"].as_str().unwrap_or("?"),
                            forward_slashes(&dir.to_string_lossy())
                        ));
                        continue;
                    }
                    targets.extend(pack_targets);
                    packs.push(summary);
                }
                Err(error) => warnings.push(format!(
                    "target pack `{}`: {error}",
                    forward_slashes(&dir.to_string_lossy())
                )),
            }
        }
    }
    (targets, packs, warnings)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedProbeRsChip {
    pub chip: String,
    pub yaml_path: String,
}

fn resolved_target(target: &Value) -> Result<ResolvedProbeRsChip, String> {
    let name = target["name"].as_str().unwrap_or("").trim();
    let chip = target["probeRsChip"]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| target["name"].as_str().filter(|value| !value.trim().is_empty()))
        .ok_or_else(|| "target pack variant has no name".to_string())?
        .trim()
        .to_string();
    let yaml_path = target["packYamlPath"]
        .as_str()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or("")
        .to_string();
    if !yaml_path.is_empty() && !Path::new(&yaml_path).is_file() {
        return Err(format!(
            "target pack YAML for `{}` is missing: {yaml_path}",
            if name.is_empty() { &chip } else { name }
        ));
    }
    Ok(ResolvedProbeRsChip { chip, yaml_path })
}

/// Resolves a requested probe-rs chip / J-Link device alias through external
/// target packs. Handles:
/// - exact probe-rs variant names and `probeRsChip` overrides;
/// - `jlink_defaults` for ambiguous J-Link device names (e.g. HC32F460xE -> KETA);
/// - a unique variant sharing a J-Link device name.
/// Unknown names (built-in probe-rs targets) are returned unchanged with no YAML.
pub fn resolve_probe_rs_chip(
    requested: &str,
    params: Option<&Value>,
) -> Result<ResolvedProbeRsChip, String> {
    let requested = requested.trim();
    if requested.is_empty() {
        return Ok(ResolvedProbeRsChip { chip: String::new(), yaml_path: String::new() });
    }
    let dirs = if let Some(params) = params {
        pack_dirs_from_params(params)
    } else {
        pack_dirs_from_params(&json!({}))
    };
    let (targets, packs, _warnings) = scan_packs(&dirs);
    let find_target = |value: &str| {
        targets.iter().find(|target| {
            ["name", "probeRsChip"].iter().any(|key| {
                target[*key]
                    .as_str()
                    .map(|candidate| candidate.eq_ignore_ascii_case(value))
                    .unwrap_or(false)
            })
        })
    };
    if let Some(target) = find_target(requested) {
        let mut resolved = resolved_target(target)?;
        if resolved.chip.is_empty() {
            resolved.chip = requested.to_string();
        }
        return Ok(resolved);
    }
    for pack in &packs {
        if let Some(defaults) = pack.get("jlinkDefaults").and_then(Value::as_object) {
            for (device, chip) in defaults {
                if device.eq_ignore_ascii_case(requested)
                    && let Some(chip) = chip.as_str()
                {
                    if let Some(target) = find_target(chip) {
                        let mut resolved = resolved_target(target)?;
                        if resolved.chip.is_empty() {
                            resolved.chip = chip.to_string();
                        }
                        return Ok(resolved);
                    }
                    return Err(format!(
                        "jlink_defaults maps `{requested}` to `{chip}`, but that variant is not loaded"
                    ));
                }
            }
        }
    }
    let candidates: Vec<&Value> = targets
        .iter()
        .filter(|target| {
            target["jlinkDevice"]
                .as_str()
                .map(|device| device.eq_ignore_ascii_case(requested))
                .unwrap_or(false)
        })
        .collect();
    let mut chips: Vec<String> = Vec::new();
    for target in &candidates {
        if let Ok(resolved) = resolved_target(target)
            && !chips.iter().any(|chip| chip.eq_ignore_ascii_case(&resolved.chip))
        {
            chips.push(resolved.chip);
        }
    }
    if chips.len() == 1 {
        if let Some(target) = candidates.iter().find(|target| {
            resolved_target(target)
                .map(|resolved| resolved.chip.eq_ignore_ascii_case(&chips[0]))
                .unwrap_or(false)
        }) {
            return resolved_target(target);
        }
    } else if chips.len() > 1 {
        return Err(format!(
            "J-Link device `{requested}` matches multiple probe-rs variants ({}); select the exact target/chip in Config or add jlink_defaults to the target pack",
            chips.join(", ")
        ));
    }
    Ok(ResolvedProbeRsChip { chip: requested.to_string(), yaml_path: String::new() })
}

/// Resolves a probe-rs `--chip-description-path`: explicit user YAML wins;
/// otherwise resolve the chip/alias through target packs and return its YAML.
#[cfg(test)]
pub fn resolve_probe_rs_chip_yaml(
    chip: &str,
    provided: &str,
    params: Option<&Value>,
) -> Result<String, String> {
    let provided = provided.trim();
    if !provided.is_empty() {
        return Ok(provided.to_string());
    }
    resolve_probe_rs_chip(chip, params).map(|resolved| resolved.yaml_path)
}

/// Parses the output of `probe-rs chip list` (indented variant names under
/// each family). Returns an empty list if the text is not in that format.
pub fn parse_probe_rs_chip_list(text: &str, limit: usize) -> Vec<String> {
    let mut chips = Vec::new();
    let mut in_variants = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("available chips:") {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("variants:") {
            in_variants = true;
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if indented && in_variants && !trimmed.ends_with(':') {
            if !chips.iter().any(|chip| chip == trimmed) {
                chips.push(trimmed.to_string());
                if chips.len() >= limit {
                    break;
                }
            }
        } else if !indented {
            // Next family header.
            in_variants = false;
        }
    }
    chips
}

fn parse_num(value: &str) -> Option<u64> {
    let text = value
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .replace('_', "");
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        text.parse::<u64>().ok()
    }
}

#[derive(Default, Clone)]
struct MemoryEntry {
    name: String,
    origin: Option<u64>,
    end: Option<u64>,
    length: Option<u64>,
    access: String,
    boot: bool,
}

fn core_from_type(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "armv6m" => Some("cortex-m0plus"),
        "armv7m" => Some("cortex-m3"),
        "armv7em" => Some("cortex-m4"),
        "armv8m" | "armv8m_main" => Some("cortex-m33"),
        _ => None,
    }
}

/// Extracts one variant block from a probe-rs target family YAML so files with
/// multiple variants report the requested part's memory map.
fn extract_variant_block<'a>(text: &'a str, chip: &str) -> Option<String> {
    let mut in_variants = false;
    let mut capturing = false;
    let mut found = false;
    let mut out = String::new();
    for line in text.lines() {
        let top_level = !line.starts_with(' ') && !line.starts_with('\t');
        let trimmed = line.trim();
        if trimmed == "variants:" {
            in_variants = true;
            continue;
        }
        if !in_variants {
            continue;
        }
        if top_level && trimmed == "flash_algorithms:" {
            break;
        }
        if top_level
            && let Some(rest) = trimmed.strip_prefix("- name:")
        {
            if capturing {
                break;
            }
            if rest.trim().eq_ignore_ascii_case(chip) {
                capturing = true;
                found = true;
                out.push_str(&format!("name: {}\n", rest.trim()));
                continue;
            }
        }
        if capturing {
            out.push_str(line);
            out.push('\n');
        }
    }
    if found { Some(out) } else { None }
}

/// Minimal parser for the fields we need from a probe-rs chip description
/// YAML (`name`, core, memory map with origin/length or range start/end).
pub fn parse_chip_yaml_for(text: &str, chip: Option<&str>) -> Value {
    let extracted = chip.and_then(|chip| extract_variant_block(text, chip));
    let source = extracted.as_deref().unwrap_or(text);
    let mut name = chip.unwrap_or("").trim().to_string();
    let mut core_name = String::new();
    let mut core_type = String::new();
    let mut memory: Vec<MemoryEntry> = Vec::new();
    let mut in_memory = false;
    let mut memory_indent = 0usize;
    let mut item_indent = 0usize;
    let mut in_cores = false;
    let mut cores_indent = 0usize;
    let mut current: Option<MemoryEntry> = None;

    fn finish(current: &mut Option<MemoryEntry>, memory: &mut Vec<MemoryEntry>) {
        if let Some(mut entry) = current.take() {
            if entry.length.is_none()
                && let (Some(origin), Some(end)) = (entry.origin, entry.end)
            {
                entry.length = Some(end.saturating_sub(origin));
            }
            if !entry.name.is_empty()
                || entry.origin.is_some()
                || entry.length.is_some()
            {
                memory.push(entry);
            }
        }
    }

    for raw in source.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();

        if trimmed.starts_with("memory_map:") {
            in_memory = true;
            memory_indent = indent;
            current = None;
            continue;
        }
        if in_memory && indent <= memory_indent && !trimmed.starts_with('-') {
            finish(&mut current, &mut memory);
            in_memory = false;
        }
        if in_memory {
            let item = trimmed.strip_prefix('-').map(str::trim).unwrap_or(trimmed);
            if trimmed.starts_with('-') {
                // A `-` at the item level starts a new memory entry; a more
                // indented `- main` (cores list) is a nested list and ignored.
                if current.is_none() || indent <= item_indent {
                    finish(&mut current, &mut memory);
                    current = Some(MemoryEntry::default());
                    item_indent = indent;
                } else {
                    continue;
                }
            }
            if let Some(entry) = current.as_mut() {
                if let Some((key, value)) = item.split_once(':') {
                    let key = key.trim();
                    let value = value.trim();
                    match key {
                        "name" => entry.name = value.trim_matches(['"', '\'']).to_string(),
                        "origin" | "address" | "start" => entry.origin = parse_num(value),
                        "end" => entry.end = parse_num(value),
                        "length" | "size" => entry.length = parse_num(value),
                        "access" => entry.access = value.trim_matches(['"', '\'']).to_string(),
                        "boot" => entry.boot = value.eq_ignore_ascii_case("true"),
                        _ => {}
                    }
                }
            }
            continue;
        }

        if trimmed.starts_with("cores:") {
            in_cores = true;
            cores_indent = indent;
            continue;
        }
        if in_cores {
            if indent <= cores_indent && !trimmed.starts_with('-') {
                in_cores = false;
            } else {
                let item = trimmed.strip_prefix('-').map(str::trim).unwrap_or(trimmed);
                if let Some((key, value)) = item.split_once(':') {
                    let key = key.trim();
                    let value = value.trim().trim_matches(['"', '\'']);
                    if key == "name" && core_name.is_empty() && !value.is_empty() {
                        core_name = value.to_string();
                    } else if key == "type" && core_type.is_empty() && !value.is_empty() {
                        core_type = value.to_string();
                    }
                }
                continue;
            }
        }

        if let Some(rest) = trimmed.strip_prefix("name:") {
            if name.is_empty() {
                let value = rest.trim().trim_matches(['"', '\'']);
                if !value.is_empty() {
                    name = value.to_string();
                }
            }
        }
        if let Some(rest) = trimmed.strip_prefix("core:") {
            if core_type.is_empty() && core_name.is_empty() {
                let value = rest.trim().trim_matches(['"', '\'']);
                if !value.is_empty() {
                    core_name = value.to_string();
                }
            }
        }
    }
    finish(&mut current, &mut memory);

    let core = core_from_type(&core_type)
        .map(str::to_owned)
        .or_else(|| if core_name.is_empty() { None } else { Some(core_name.clone()) })
        .unwrap_or_default();
    let has_origin_len = |entry: &MemoryEntry| entry.origin.is_some() && entry.length.is_some();
    let lower_name = |entry: &MemoryEntry| entry.name.to_ascii_lowercase();
    let flash = memory
        .iter()
        .find(|entry| {
            has_origin_len(entry)
                && (lower_name(entry).contains("flash") || lower_name(entry).contains("irom1"))
        })
        .or_else(|| memory.iter().find(|entry| has_origin_len(entry) && entry.boot))
        .or_else(|| {
            memory.iter().find(|entry| {
                has_origin_len(entry)
                    && !lower_name(entry).contains("ram")
                    && !lower_name(entry).contains("irom2")
                    && entry.access.to_ascii_lowercase().contains('x')
            })
        });
    let ram = memory
        .iter()
        .find(|entry| {
            has_origin_len(entry)
                && (lower_name(entry).contains("iram1")
                    || lower_name(entry).contains("sram1")
                    || lower_name(entry).contains("ram"))
                && !lower_name(entry).contains("flash")
        })
        .or_else(|| {
            memory.iter().find(|entry| {
                has_origin_len(entry)
                    && !lower_name(entry).contains("flash")
                    && entry.access.to_ascii_lowercase().contains('w')
            })
        });

    json!({
        "name": name,
        "core": core,
        "flashStart": flash.and_then(|entry| entry.origin).map(|v| format!("0x{v:08X}")),
        "flashSize": flash.and_then(|entry| entry.length),
        "ramStart": ram.and_then(|entry| entry.origin).map(|v| format!("0x{v:08X}")),
        "ramSize": ram.and_then(|entry| entry.length),
    })
}

#[cfg(test)]
fn parse_chip_yaml(text: &str) -> Value {
    parse_chip_yaml_for(text, None)
}

async fn list_probe_rs_chips(program: &str) -> Result<Vec<String>, String> {
    let (path_key, path_value) = toolpath::path_env();
    let mut command = tokio::process::Command::new(program);
    command
        .arg("chip")
        .arg("list")
        .env(path_key, path_value)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(6), command.output())
        .await
        .map_err(|_| format!("`{program} chip list` timed out"))?
        .map_err(|error| format!("cannot run `{program} chip list`: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{program} chip list` exited with {}: {}",
            output.status,
            stderr.trim().chars().take(240).collect::<String>()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_probe_rs_chip_list(&text, 4000))
}

/// Reads a chip YAML path relative to the project root (current dir) or
/// absolute. Missing/invalid files are ignored with a warning.
fn read_yaml_target(path: &str, chip: Option<&str>) -> Result<Value, String> {
    let candidate = PathBuf::from(path);
    let path = if candidate.is_absolute() {
        candidate
    } else {
        let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        root.join(&candidate)
    };
    let display = path.to_string_lossy().into_owned();
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("cannot read chip YAML `{display}`: {error}"))?;
    let mut parsed = parse_chip_yaml_for(&text, chip);
    let label = parsed["name"]
        .as_str()
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            Path::new(path.file_name().unwrap_or_default())
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("custom")
                .to_string()
        });
    parsed["id"] = json!(format!("yaml:{}", label.to_ascii_lowercase()));
    parsed["name"] = json!(label);
    parsed["source"] = json!("yaml");
    parsed["yamlPath"] = json!(path.to_string_lossy());
    Ok(parsed)
}

pub async fn list(params: &Value) -> Result<Value, (i32, String)> {
    let mut targets = catalog();
    let mut probe_rs_chips = Vec::new();
    let mut warnings = Vec::new();
    let mut jlink_defaults: serde_json::Map<String, Value> = serde_json::Map::new();
    let pack_dirs = pack_dirs_from_params(params);
    let (pack_targets, packs, pack_warnings) = scan_packs(&pack_dirs);
    warnings.extend(pack_warnings);
    for pack in &packs {
        if let Some(defaults) = pack.get("jlinkDefaults").and_then(Value::as_object) {
            for (device, chip) in defaults {
                let existing = jlink_defaults
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(device))
                    .map(|(_, value)| value.as_str().unwrap_or("").to_string());
                if let Some(existing) = existing {
                    if !existing.eq_ignore_ascii_case(chip.as_str().unwrap_or("")) {
                        warnings.push(format!(
                            "jlink_defaults for `{device}` ignored from pack `{}` (already set to `{existing}`)",
                            pack["id"].as_str().unwrap_or("?")
                        ));
                    }
                    continue;
                }
                jlink_defaults.insert(device.clone(), chip.clone());
            }
        }
    }
    let mut pack_target_sources: HashSet<String> = HashSet::new();
    for pack_target in pack_targets {
        let name = pack_target["name"].as_str().unwrap_or("").to_string();
        if let Some(existing) = targets.iter_mut().find(|target| {
            target["source"] != "pack"
                && target["name"]
                    .as_str()
                    .map(|candidate| candidate.eq_ignore_ascii_case(&name))
                    .unwrap_or(false)
        }) {
            *existing = pack_target;
        } else if !pack_target_sources.insert(name.to_ascii_lowercase()) {
            warnings.push(format!(
                "target `{name}` from pack `{}` is ignored (same variant name already loaded)",
                pack_target["pack"]["id"].as_str().unwrap_or("?")
            ));
        } else {
            targets.push(pack_target);
        }
    }

    let program = params
        .get("probe_rs")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("probe-rs");
    match list_probe_rs_chips(program).await {
        Ok(chips) => probe_rs_chips = chips,
        Err(error) => warnings.push(error),
    }

    let chip = params
        .get("chip")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(yaml) = params
        .get("chip_yaml")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        match read_yaml_target(yaml, chip) {
            Ok(target) => targets.push(target),
            Err(error) => warnings.push(error),
        }
    }

    Ok(json!({
        "targets": targets,
        "probeRsChips": probe_rs_chips,
        "packs": packs,
        "jlinkDefaults": jlink_defaults,
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_targets_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("targets")
    }

    #[test]
    fn builtin_catalog_has_common_cortex_m_targets_with_memory() {
        let list = catalog();
        assert!(list.len() >= 10);
        let stm32 = list.iter().find(|item| item["name"] == "STM32F407VG").unwrap();
        assert_eq!(stm32["core"], "cortex-m4");
        assert_eq!(stm32["flashStart"], "0x08000000");
        assert_eq!(stm32["flashSize"], 1_048_576);
        assert_eq!(stm32["ramStart"], "0x20000000");
        assert_eq!(stm32["ramSize"], 131_072);
        assert_eq!(stm32["jlinkDevice"], "STM32F407VG");
        assert_eq!(stm32["probeRsChip"], "STM32F407VG");
    }

    #[test]
    fn external_packs_load_hc32f460_and_ciu32l0_families() {
        let (targets, packs, warnings) = scan_packs(&[repo_targets_dir()]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let ids: Vec<&str> = packs.iter().filter_map(|pack| pack["id"].as_str()).collect();
        assert!(ids.contains(&"hc32f460"), "{ids:?}");
        assert!(ids.contains(&"ciu32l0"), "{ids:?}");
        assert_eq!(targets.len(), 9 + 18);

        let hc = targets.iter().find(|item| item["name"] == "HC32F460KETA").unwrap();
        assert_eq!(hc["source"], "pack");
        assert_eq!(hc["core"], "cortex-m4");
        assert_eq!(hc["flashStart"], "0x00000000");
        assert_eq!(hc["flashSize"], 0x80000);
        assert_eq!(hc["ramStart"], "0x1FFF8000");
        assert_eq!(hc["ramSize"], 0x2F000);
        assert_eq!(hc["jlinkDevice"], "HC32F460xE");
        assert_eq!(hc["probeRsChip"], "HC32F460KETA");
        assert!(Path::new(hc["packYamlPath"].as_str().unwrap()).is_file());

        let small = targets.iter().find(|item| item["name"] == "HC32F460KCTA").unwrap();
        assert_eq!(small["flashSize"], 0x40000);
        assert_eq!(small["jlinkDevice"], "HC32F460xC");

        let ciu = targets.iter().find(|item| item["name"] == "CIU32L051K8Ux").unwrap();
        assert_eq!(ciu["source"], "pack");
        assert_eq!(ciu["core"], "cortex-m0plus");
        assert_eq!(ciu["flashStart"], "0x08000000");
        assert_eq!(ciu["flashSize"], 0x10000);
        assert_eq!(ciu["ramStart"], "0x20000000");
        assert_eq!(ciu["ramSize"], 0x4000);
        assert_eq!(ciu["jlinkDevice"], "CIU32L051K8Ux");
        assert!(ciu["packYamlPath"].as_str().unwrap().ends_with("CIU32L0_Series.yaml"));

        let l071 = targets.iter().find(|item| item["name"] == "CIU32L071CCTx").unwrap();
        assert_eq!(l071["flashSize"], 0x40000);
        assert_eq!(l071["ramSize"], 0x7000);

        let hc_pack = packs.iter().find(|pack| pack["id"] == "hc32f460").unwrap();
        assert_eq!(hc_pack["jlinkDefaults"]["HC32F460xE"], "HC32F460KETA");
        assert_eq!(hc_pack["jlinkDefaults"]["HC32F460xC"], "HC32F460KCTA");
    }

    #[test]
    fn resolves_jlink_device_aliases_and_defaults_to_probe_rs_chip() {
        let params = json!({ "pack_dirs": [repo_targets_dir()] });
        let hc = resolve_probe_rs_chip("HC32F460xE", Some(&params)).unwrap();
        assert_eq!(hc.chip, "HC32F460KETA");
        assert!(hc.yaml_path.ends_with("HC32F460-Series.yaml"), "{}", hc.yaml_path);
        assert!(Path::new(&hc.yaml_path).is_file());
        let xc = resolve_probe_rs_chip("HC32F460xC", Some(&params)).unwrap();
        assert_eq!(xc.chip, "HC32F460KCTA");
        let exact = resolve_probe_rs_chip("HC32F460KETA", Some(&params)).unwrap();
        assert_eq!(exact.chip, "HC32F460KETA");
        let builtin = resolve_probe_rs_chip("STM32F407VG", Some(&params)).unwrap();
        assert_eq!(builtin.chip, "STM32F407VG");
        assert!(builtin.yaml_path.is_empty());
    }

    #[test]
    fn resolves_pack_yaml_for_probe_rs_chip_override() {
        let dir = std::env::temp_dir().join(format!("openidea-pack-chip-{}", std::process::id()));
        let pack_dir = dir.join("custom");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(
            pack_dir.join("Demo.yaml"),
            "name: Demo\nvariants:\n- name: DEMO_A\n  cores:\n  - name: main\n    type: armv7em\n  memory_map:\n  - name: IROM1\n    range:\n      start: 0x08000000\n      end: 0x08010000\n  - name: IRAM1\n    range:\n      start: 0x20000000\n      end: 0x20004000\n",
        )
        .unwrap();
        std::fs::write(
            pack_dir.join("target.json"),
            r#"{
              "schema": 1,
              "id": "demo",
              "probe_rs_yaml": "Demo.yaml",
              "variants": [
                {"name": "DEMO_A", "probeRsChip": "DEMO_ALIAS", "jlinkDevice": "DEMO_JLINK"}
              ]
            }"#,
        )
        .unwrap();
        let params = json!({ "pack_dirs": [dir.clone()] });
        let resolved = resolve_probe_rs_chip_yaml("DEMO_ALIAS", "", Some(&params)).unwrap();
        assert!(resolved.ends_with("Demo.yaml"), "{resolved}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_probe_rs_yaml_from_packs_and_prefers_explicit_path() {
        let params = json!({ "pack_dirs": [repo_targets_dir()] });
        let hc = resolve_probe_rs_chip_yaml("HC32F460KETA", "", Some(&params)).unwrap();
        assert!(hc.ends_with("HC32F460-Series.yaml"), "{hc}");
        assert!(Path::new(&hc).is_file());
        let ciu = resolve_probe_rs_chip_yaml("CIU32L051R8Tx", "", Some(&params)).unwrap();
        assert!(ciu.ends_with("CIU32L0_Series.yaml"), "{ciu}");
        assert_eq!(
            resolve_probe_rs_chip_yaml("HC32F460KETA", "custom.yaml", Some(&params)).unwrap(),
            "custom.yaml"
        );
        assert!(resolve_probe_rs_chip_yaml("STM32F407VG", "", Some(&params)).unwrap().is_empty());
    }

    #[test]
    fn manifest_variants_can_override_or_add_targets_without_yaml() {
        let dir = std::env::temp_dir().join(format!("openidea-pack-test-{}", std::process::id()));
        let pack_dir = dir.join("demo");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(
            pack_dir.join("target.json"),
            r#"{
              "schema": 1,
              "id": "demo",
              "name": "Demo Family",
              "vendor": "Demo",
              "variants": [
                {"name": "DEMO128", "core": "cortex-m0plus", "flashStart": "0x08000000", "flashSize": 131072, "ramStart": "0x20000000", "ramSize": 16384, "jlinkDevice": "DEMOx"}
              ]
            }"#,
        )
        .unwrap();
        let (targets, packs, warnings) = scan_packs(&[dir.clone()]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(packs[0]["id"], "demo");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0]["name"], "DEMO128");
        assert_eq!(targets[0]["flashSize"], 131072);
        assert_eq!(targets[0]["jlinkDevice"], "DEMOx");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_packs_produce_warnings_without_stopping_other_packs() {
        let dir = std::env::temp_dir().join(format!("openidea-pack-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bad = dir.join("bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("target.json"), "{ not json").unwrap();
        std::fs::create_dir_all(dir.join("good")).unwrap();
        std::fs::write(
            dir.join("good").join("target.json"),
            r#"{"id":"good","variants":[{"name":"GOOD","core":"cortex-m0plus","flashStart":"0x08000000","flashSize":1024,"ramStart":"0x20000000","ramSize":1024}]}"#,
        )
        .unwrap();
        let (targets, packs, warnings) = scan_packs(&[dir.clone()]);
        assert_eq!(packs.len(), 1);
        assert_eq!(targets.len(), 1);
        assert!(warnings.iter().any(|warning| warning.contains("invalid target.json")), "{warnings:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_schema_and_incomplete_or_duplicate_pack_variants() {
        let dir = std::env::temp_dir().join(format!("openidea-pack-invalid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write_pack = |name: &str, manifest: &str| {
            let pack = dir.join(name);
            std::fs::create_dir_all(&pack).unwrap();
            std::fs::write(pack.join("target.json"), manifest).unwrap();
        };
        write_pack("schema", r#"{"schema":2,"id":"s","variants":[{"name":"S","core":"cortex-m4","flashStart":"0x0","flashSize":1024,"ramStart":"0x20000000","ramSize":256}]}"#);
        write_pack("partial", r#"{"id":"p","variants":[{"name":"P","core":"cortex-m4"}]}"#);
        let duplicate_yaml = "name: Dup\nvariants:\n- name: X\n  cores:\n  - name: main\n    type: armv7em\n  memory_map:\n  - name: FLASH\n    origin: 0x0\n    length: 0x400\n  - name: RAM\n    origin: 0x20000000\n    length: 0x100\n- name: x\n  cores:\n  - name: main\n    type: armv7em\n  memory_map:\n  - name: FLASH\n    origin: 0x0\n    length: 0x400\n  - name: RAM\n    origin: 0x20000000\n    length: 0x100\n";
        std::fs::create_dir_all(dir.join("dup")).unwrap();
        std::fs::write(dir.join("dup").join("Demo.yaml"), duplicate_yaml).unwrap();
        write_pack("dup", r#"{"id":"d","probe_rs_yaml":"Demo.yaml"}"#);
        write_pack("default", r#"{"id":"b","jlink_defaults":{"JL":"MISSING"},"variants":[{"name":"B","core":"cortex-m4","flashStart":"0x0","flashSize":1024,"ramStart":"0x20000000","ramSize":256}]}"#);
        let (targets, packs, warnings) = scan_packs(&[dir.clone()]);
        assert!(targets.is_empty(), "{targets:?}");
        assert!(packs.is_empty(), "{packs:?}");
        assert!(warnings.iter().any(|warning| warning.contains("unsupported target pack schema")), "{warnings:?}");
        assert!(warnings.iter().any(|warning| warning.contains("no valid flashStart")), "{warnings:?}");
        assert!(warnings.iter().any(|warning| warning.contains("duplicate variant")), "{warnings:?}");
        assert!(warnings.iter().any(|warning| warning.contains("references unknown variant")), "{warnings:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_probe_rs_chip_list_variants_only() {
        let text = "Available chips:\nSTM32F4 Series\n    Variants:\n        STM32F405RG\n        STM32F407VG\nnRF Series\n    Variants:\n        nRF52840_xxAA\n";
        let chips = parse_probe_rs_chip_list(text, 100);
        assert_eq!(chips, vec!["STM32F405RG", "STM32F407VG", "nRF52840_xxAA"]);
        assert!(parse_probe_rs_chip_list("garbage\n", 100).is_empty());
    }

    #[test]
    fn parses_probe_rs_chip_yaml_memory_and_core() {
        let yaml = r#"
name: DemoMCU
variants:
  - name: DemoMCU
    cores:
      - name: cortex-m4
        type: armv7em
    memory_map:
      - name: FLASH
        origin: 0x08000000
        length: 0x00100000
        access: rx
      - name: RAM
        origin: 0x20000000
        length: 0x00020000
        access: rwx
"#;
        let parsed = parse_chip_yaml(yaml);
        assert_eq!(parsed["name"], "DemoMCU");
        assert_eq!(parsed["core"], "cortex-m4");
        assert_eq!(parsed["flashStart"], "0x08000000");
        assert_eq!(parsed["flashSize"], 0x0010_0000);
        assert_eq!(parsed["ramStart"], "0x20000000");
        assert_eq!(parsed["ramSize"], 0x0002_0000);
    }

    #[test]
    fn parses_generated_yaml_variant_memory_and_core() {
        let path = repo_targets_dir().join("hc32f460").join("HC32F460-Series.yaml");
        let yaml = std::fs::read_to_string(path).unwrap();
        let parsed = parse_chip_yaml_for(&yaml, Some("HC32F460KETA"));
        assert_eq!(parsed["name"], "HC32F460KETA");
        assert_eq!(parsed["core"], "cortex-m4");
        assert_eq!(parsed["flashStart"], "0x00000000");
        assert_eq!(parsed["flashSize"], 0x80000);
        assert_eq!(parsed["ramStart"], "0x1FFF8000");
        assert_eq!(parsed["ramSize"], 0x2F000);

        let path = repo_targets_dir().join("ciu32l0").join("CIU32L0_Series.yaml");
        let yaml = std::fs::read_to_string(path).unwrap();
        let parsed = parse_chip_yaml_for(&yaml, Some("CIU32L051C8Tx"));
        assert_eq!(parsed["name"], "CIU32L051C8Tx");
        assert_eq!(parsed["core"], "cortex-m0plus");
        assert_eq!(parsed["flashStart"], "0x08000000");
        assert_eq!(parsed["flashSize"], 0x10000);
        assert_eq!(parsed["ramStart"], "0x20000000");
        assert_eq!(parsed["ramSize"], 0x4000);
    }

    #[test]
    fn chip_yaml_without_memory_map_returns_partial_metadata() {
        let parsed = parse_chip_yaml("name: Minimal\ncores:\n  - name: cortex-m0plus\n");
        assert_eq!(parsed["name"], "Minimal");
        assert_eq!(parsed["core"], "cortex-m0plus");
        assert!(parsed["flashStart"].is_null());
        assert!(parsed["ramStart"].is_null());
    }
}
