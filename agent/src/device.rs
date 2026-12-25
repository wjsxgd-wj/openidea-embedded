//! Target/device metadata for the workbench and the new-project wizard.
//!
//! The built-in catalogue covers common Cortex-M targets so a fresh project
//! can be created without any local project files. When probe-rs is installed
//! its local `chip list` is merged in (names only), and an optional probe-rs
//! chip description YAML can supply a custom memory map. Nothing here touches
//! a probe or target.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::toolpath;

fn target(name: &str, core: &str, flash_start: u64, flash_size: u64, ram_start: u64, ram_size: u64) -> Value {
    json!({
        "id": name.to_ascii_lowercase(),
        "name": name,
        "core": core,
        "flashStart": format!("0x{flash_start:08X}"),
        "flashSize": flash_size,
        "ramStart": format!("0x{ram_start:08X}"),
        "ramSize": ram_size,
        "source": "builtin",
    })
}

/// Common Cortex-M devices. Kept generic: these are public MCU names, not
/// values from any particular user project.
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
    length: Option<u64>,
    access: String,
}

/// Minimal parser for the fields we need from a probe-rs chip description
/// YAML (`name`, `cores[].name`, `memory_map[].name/origin/length/access`).
/// It accepts both top-level and variant-nested memory maps.
pub fn parse_chip_yaml(text: &str) -> Value {
    let mut name = String::new();
    let mut core = String::new();
    let mut memory: Vec<MemoryEntry> = Vec::new();
    let mut in_memory = false;
    let mut memory_indent = 0usize;
    let mut in_cores = false;
    let mut cores_indent = 0usize;
    let mut current: Option<MemoryEntry> = None;

    fn finish(current: &mut Option<MemoryEntry>, memory: &mut Vec<MemoryEntry>) {
        if let Some(entry) = current.take() {
            if !entry.name.is_empty() || entry.origin.is_some() || entry.length.is_some() {
                memory.push(entry);
            }
        }
    }

    for raw in text.lines() {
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
            let is_new_item = trimmed.starts_with('-');
            if is_new_item {
                finish(&mut current, &mut memory);
                current = Some(MemoryEntry::default());
            }
            if current.is_some() {
                if let Some((key, value)) = item.split_once(':') {
                    let key = key.trim();
                    let value = value.trim();
                    if let Some(entry) = current.as_mut() {
                        match key {
                            "name" => entry.name = value.trim_matches(['"', '\'']).to_string(),
                            "origin" | "address" | "start" => entry.origin = parse_num(value),
                            "length" | "size" => entry.length = parse_num(value),
                            "access" => entry.access = value.trim_matches(['"', '\'']).to_string(),
                            _ => {}
                        }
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
                    if key.trim() == "name" && core.is_empty() {
                        let value = value.trim().trim_matches(['"', '\'']);
                        if !value.is_empty() {
                            core = value.to_string();
                        }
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
            if core.is_empty() {
                let value = rest.trim().trim_matches(['"', '\'']);
                if !value.is_empty() {
                    core = value.to_string();
                }
            }
        }
    }
    finish(&mut current, &mut memory);

    let has_origin_len = |entry: &MemoryEntry| entry.origin.is_some() && entry.length.is_some();
    let flash = memory
        .iter()
        .find(|entry| entry.name.to_ascii_lowercase().contains("flash") && has_origin_len(entry))
        .or_else(|| {
            memory.iter().find(|entry| {
                has_origin_len(entry)
                    && !entry.name.to_ascii_lowercase().contains("ram")
                    && entry.access.to_ascii_lowercase().contains('x')
            })
        });
    let ram = memory
        .iter()
        .find(|entry| {
            has_origin_len(entry)
                && (entry.name.to_ascii_lowercase().contains("ram")
                    || entry.name.to_ascii_lowercase().contains("sram"))
                && !entry.name.to_ascii_lowercase().contains("flash")
        })
        .or_else(|| {
            memory.iter().find(|entry| {
                has_origin_len(entry)
                    && !entry.name.to_ascii_lowercase().contains("flash")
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
fn read_yaml_target(path: &str) -> Result<Value, String> {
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
    let mut parsed = parse_chip_yaml(&text);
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

    if let Some(yaml) = params
        .get("chip_yaml")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        match read_yaml_target(yaml) {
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
