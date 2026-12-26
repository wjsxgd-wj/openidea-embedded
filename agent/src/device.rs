//! Target/device metadata for the workbench and the new-project wizard.
//!
//! The built-in catalogue covers common Cortex-M targets so a fresh project
//! can be created without any local project files. When probe-rs is installed
//! its local `chip list` is merged in (names only), and an optional probe-rs
//! chip description YAML can supply a custom memory map. HC32F460 includes an
//! embedded family description so probe-rs works without a per-project YAML.
//! Nothing here touches a probe or target.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::toolpath;

/// probe-rs target description from `probe-rs/probe-rs` master
/// (`probe-rs/targets/HC32F460-Series.yaml`), covering all 9 variants and
/// their flash algorithms.
const HC32F460_TARGET_YAML: &str = include_str!("../resources/targets/HC32F460-Series.yaml");
const HC32F460_TARGET_FILE_STEM: &str = "HC32F460-Series";

/// All HC32F460 ordering codes carried by the embedded probe-rs description.
/// 512 KB parts map to the `HC32F460xE` J-Link device name; 256 KB parts to
/// `HC32F460xC`.
const HC32F460_VARIANTS: &[(&str, u64, &str)] = &[
    ("HC32F460JCTA", 256 * 1024, "HC32F460xC"),
    ("HC32F460JETA", 512 * 1024, "HC32F460xE"),
    ("HC32F460JEUA", 512 * 1024, "HC32F460xE"),
    ("HC32F460KCTA", 256 * 1024, "HC32F460xC"),
    ("HC32F460KETA", 512 * 1024, "HC32F460xE"),
    ("HC32F460KEUA", 512 * 1024, "HC32F460xE"),
    ("HC32F460PCTB", 256 * 1024, "HC32F460xC"),
    ("HC32F460PEHB", 512 * 1024, "HC32F460xE"),
    ("HC32F460PETB", 512 * 1024, "HC32F460xE"),
];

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

fn hc32f460_target(name: &str, flash_size: u64, jlink_device: &str) -> Value {
    let mut value = target(
        name,
        "cortex-m4",
        0x0000_0000,
        flash_size,
        0x1FFF_8000,
        0x2F000,
    );
    value["jlinkDevice"] = json!(jlink_device);
    value["probeRsChip"] = json!(name);
    value["hasBuiltinTarget"] = json!(true);
    value["builtinTarget"] = json!("hc32f460");
    value["vendor"] = json!("HDSC/XHSC");
    value
}

/// Common Cortex-M devices. Kept generic: these are public MCU names, not
/// values from any particular user project. Vendor catalogue entries carry
/// their own tool names/memory layout; user overrides still win.
pub fn catalog() -> Vec<Value> {
    let mut targets = vec![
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
    ];
    for (name, flash_size, jlink_device) in HC32F460_VARIANTS {
        targets.push(hc32f460_target(name, *flash_size, jlink_device));
    }
    targets
}

/// Returns the embedded probe-rs target description for a supported chip.
pub fn embedded_target_yaml_for_chip(chip: &str) -> Option<(&'static str, &'static str)> {
    let chip = chip.trim();
    if HC32F460_VARIANTS
        .iter()
        .any(|(name, _, _)| name.eq_ignore_ascii_case(chip))
    {
        Some((HC32F460_TARGET_FILE_STEM, HC32F460_TARGET_YAML))
    } else {
        None
    }
}

/// Writes the embedded target YAML to a stable temp cache when needed and
/// returns its path. Used for probe-rs commands when the user did not supply
/// `probe_rs_chip_yaml`. The cache is content-compared, so concurrent jobs and
/// debug sessions share the same file safely.
pub fn materialize_embedded_target(chip: &str) -> Result<Option<String>, String> {
    let Some((stem, yaml)) = embedded_target_yaml_for_chip(chip) else {
        return Ok(None);
    };
    let dir = std::env::temp_dir().join("openidea-embedded-targets");
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create embedded target cache `{}`: {error}", dir.display()))?;
    let path = dir.join(format!("{stem}.yaml"));
    let needs_write = std::fs::read_to_string(&path)
        .map(|existing| existing != yaml)
        .unwrap_or(true);
    if needs_write {
        std::fs::write(&path, yaml)
            .map_err(|error| format!("cannot write embedded target `{}`: {error}", path.display()))?;
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Resolves the probe-rs `--chip-description-path` value: an explicit user
/// YAML wins; otherwise supported built-in chips fall back to embedded data.
pub fn resolve_probe_rs_chip_yaml(chip: &str, provided: &str) -> Result<String, String> {
    let provided = provided.trim();
    if !provided.is_empty() {
        return Ok(provided.to_string());
    }
    Ok(materialize_embedded_target(chip)?.unwrap_or_default())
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
/// multiple variants (for example HC32F460-Series.yaml) report the requested
/// part's memory map rather than the first variant.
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

pub fn parse_chip_yaml(text: &str) -> Value {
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
        "warnings": warnings,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn hc32f460_family_is_built_in_with_all_nine_variants() {
        let list = catalog();
        for (name, flash_size, jlink_device) in HC32F460_VARIANTS {
            let item = list
                .iter()
                .find(|item| item["name"] == *name)
                .unwrap_or_else(|| panic!("missing HC32F460 profile {name}"));
            assert_eq!(item["core"], "cortex-m4");
            assert_eq!(item["flashStart"], "0x00000000");
            assert_eq!(item["flashSize"], *flash_size);
            assert_eq!(item["ramStart"], "0x1FFF8000");
            assert_eq!(item["ramSize"], 0x2F000);
            assert_eq!(item["jlinkDevice"], *jlink_device);
            assert_eq!(item["probeRsChip"], *name);
            assert_eq!(item["hasBuiltinTarget"], true);
        }
        assert_eq!(
            list.iter().filter(|item| item["builtinTarget"] == "hc32f460").count(),
            9
        );
    }

    #[test]
    fn serializes_all_variants_from_the_embedded_target_yaml() {
        let mut found = Vec::new();
        for (name, _, _) in HC32F460_VARIANTS {
            assert!(
                extract_variant_block(HC32F460_TARGET_YAML, name).is_some(),
                "embedded YAML missing variant {name}"
            );
            found.push(*name);
        }
        assert_eq!(found.len(), 9);
        assert!(HC32F460_TARGET_YAML.contains("hc32f460_512k"));
        assert!(HC32F460_TARGET_YAML.contains("hc32f460_256k"));
    }

    #[test]
    fn embedded_yaml_resolves_for_hc32f460_only_and_caches_file() {
        let path = materialize_embedded_target("HC32F460KETA").unwrap().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("name: HC32F460KETA"));
        assert!(text.contains("hc32f460_512k"));
        assert_eq!(
            resolve_probe_rs_chip_yaml("HC32F460KETA", "").unwrap(),
            path
        );
        assert_eq!(
            resolve_probe_rs_chip_yaml("HC32F460KETA", "custom.yaml").unwrap(),
            "custom.yaml"
        );
        assert!(materialize_embedded_target("STM32F407VG").unwrap().is_none());
    }

    #[test]
    fn parses_hc32f460_variant_memory_and_core() {
        let parsed = parse_chip_yaml_for(HC32F460_TARGET_YAML, Some("HC32F460KETA"));
        assert_eq!(parsed["name"], "HC32F460KETA");
        assert_eq!(parsed["core"], "cortex-m4");
        assert_eq!(parsed["flashStart"], "0x00000000");
        assert_eq!(parsed["flashSize"], 0x80000);
        assert_eq!(parsed["ramStart"], "0x1FFF8000");
        assert_eq!(parsed["ramSize"], 0x2F000);

        let small = parse_chip_yaml_for(HC32F460_TARGET_YAML, Some("HC32F460KCTA"));
        assert_eq!(small["flashSize"], 0x40000);
        assert_eq!(small["ramSize"], 0x2F000);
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
    fn chip_yaml_without_memory_map_returns_partial_metadata() {
        let parsed = parse_chip_yaml("name: Minimal\ncores:\n  - name: cortex-m0plus\n");
        assert_eq!(parsed["name"], "Minimal");
        assert_eq!(parsed["core"], "cortex-m0plus");
        assert!(parsed["flashStart"].is_null());
        assert!(parsed["ramStart"].is_null());
    }
}
