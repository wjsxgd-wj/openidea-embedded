//! Generic external-template renderer for the new-project wizard.
//!
//! No project template contents live in the plugin: external template packs
//! (loaded by Agent from `templates/<id>/template.json` + files) are rendered
//! here with `{{placeholder}}` substitution, validated, and then written into
//! the project by `project.write_file` after the user confirms the file list.

use serde_json::Value;
use std::collections::HashSet;

pub struct ScaffoldPlan {
    pub project_name: String,
    pub files: Vec<(String, String)>,
    pub probe_rs_chip: String,
    pub jlink_device: String,
    pub elf_file: String,
    pub flash_address: String,
    pub core_family: String,
}

/// OpenIDEA's native CMake integration needs the generated Debug preset enabled
/// in `.openidea/settings.toml`; the plugin supplies this file for every
/// generated project instead of requiring every template pack to carry a copy.
const IDE_SETTINGS_PATH: &str = ".openidea/settings.toml";
const IDE_SETTINGS_TOML: &str = "[cmake]\nprofiles = []\nenabledPresets = [\"Debug\"]\nactiveProfile = \"Debug\"\n";

fn parse_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => {
            let text = text.trim();
            if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).ok()
            } else {
                text.parse::<u64>().ok()
            }
        }
        _ => None,
    }
}

fn safe_ident(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("firmware_{out}")
    } else {
        out
    }
}

fn safe_chip(value: &str) -> Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        Ok(value.to_string())
    } else {
        Err("probe-rs chip/device may only contain letters, digits, '_', '-' and '.'".to_string())
    }
}

fn template_cores(template: &Value) -> Vec<(String, String)> {
    template
        .get("cores")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::String(id) => Some((id.trim().to_string(), id.trim().to_string())),
                    Value::Object(map) => {
                        let id = map.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        if id.is_empty() {
                            return None;
                        }
                        let label = map
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        Some((id, if label.is_empty() { map.get("id").and_then(Value::as_str).unwrap_or("").to_string() } else { label }))
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn render_text(template: &str, vars: &[(String, String)]) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let close = after
            .find("}}")
            .ok_or("unterminated {{placeholder}} in template file")?;
        let name = after[..close].trim();
        let Some((_, value)) = vars.iter().find(|(key, _)| key == name) else {
            return Err(format!("unknown template placeholder {{{{{name}}}}}"));
        };
        out.push_str(value);
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn safe_output_path(raw: &str) -> Result<String, String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("template file has an empty path".into());
    }
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(format!("template output path must be project-relative: {raw}"));
    }
    let clean: Vec<&str> = normalized
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if clean.is_empty() || clean.iter().any(|segment| *segment == "..") {
        return Err(format!("template output path must stay inside the project: {raw}"));
    }
    Ok(clean.join("/"))
}

/// Renders one external template (manifest + files as returned by Agent's
/// `template.list`) with the wizard parameters. Paths and placeholders are
/// validated; no chip/template data is embedded in the plugin.
pub fn plan_from_template(
    template: &Value,
    params: &Value,
    root_name: &str,
) -> Result<ScaffoldPlan, String> {
    let template_id = template
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if template_id.is_empty() {
        return Err("Template has no id".into());
    }
    let template_name = template
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&template_id)
        .trim()
        .to_string();
    let core_family = template
        .get("core_family")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if core_family.is_empty() {
        return Err(format!("Template `{template_id}` has no core_family"));
    }
    let cores = template_cores(template);
    if cores.is_empty() {
        return Err(format!("Template `{template_id}` has no cores"));
    }
    let requested_core = params
        .get("core")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let core_label = if requested_core.is_empty() {
        let default_core = template
            .get("default_core")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let core = if default_core.is_empty() {
            cores[0].clone()
        } else {
            cores
                .iter()
                .find(|(id, _)| id.eq_ignore_ascii_case(&default_core))
                .cloned()
                .ok_or_else(|| format!("Template `{template_id}` default_core `{default_core}` is not in cores"))?
        };
        core.0
    } else {
        cores
            .iter()
            .find(|(id, _)| id.eq_ignore_ascii_case(&requested_core))
            .map(|(id, _)| id.clone())
            .ok_or_else(|| format!("Core `{requested_core}` is not supported by template `{template_id}`"))?
    };
    let _ = core_label;

    let name_param = params.get("name").and_then(Value::as_str).unwrap_or("").trim();
    let project_name = safe_ident(if name_param.is_empty() { root_name } else { name_param });
    let Some(flash_start) = parse_u64(params.get("flashStart")) else {
        return Err("flashStart is required and must be a number or 0x... string".into());
    };
    let Some(flash_size) = parse_u64(params.get("flashSize")) else {
        return Err("flashSize is required and must be a number or 0x... string".into());
    };
    let Some(ram_start) = parse_u64(params.get("ramStart")) else {
        return Err("ramStart is required and must be a number or 0x... string".into());
    };
    let Some(ram_size) = parse_u64(params.get("ramSize")) else {
        return Err("ramSize is required and must be a number or 0x... string".into());
    };
    if flash_size < 1024 || ram_size < 1024 {
        return Err("Flash and RAM size must be at least 1024 bytes".to_string());
    }
    if flash_size % 4 != 0 || ram_size % 4 != 0 || flash_start % 4 != 0 || ram_start % 4 != 0 {
        return Err("Flash/RAM start and size must be 4-byte aligned".to_string());
    }
    let chip = safe_chip(params.get("chip").and_then(Value::as_str).unwrap_or(""))?;
    let device = safe_chip(params.get("device").and_then(Value::as_str).unwrap_or(""))?;
    let jlink_device = device.clone();
    let probe_rs_chip = chip.clone();
    let elf_file = format!("build/Debug/{project_name}.elf");

    let mut vars: Vec<(String, String)> = Vec::new();
    let mut set = |key: &str, value: String| {
        if let Some(existing) = vars.iter_mut().find(|(k, _)| k == key) {
            existing.1 = value;
        } else {
            vars.push((key.to_string(), value));
        }
    };
    if let Some(map) = template.get("variables").and_then(Value::as_object) {
        for (key, value) in map {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => continue,
            };
            set(key.trim(), text);
        }
    }
    set("project_name", project_name.clone());
    set("core", core_label.clone());
    set("core_family", core_family.clone());
    set("flash_start", format!("0x{flash_start:08X}"));
    set("flash_size", flash_size.to_string());
    set("flash_size_hex", format!("0x{flash_size:08X}"));
    set("ram_start", format!("0x{ram_start:08X}"));
    set("ram_size", ram_size.to_string());
    set("ram_size_hex", format!("0x{ram_size:08X}"));
    set("chip", chip.clone());
    set("device", device.clone());
    set("jlink_device", jlink_device.clone());
    set("probe_rs_chip", probe_rs_chip.clone());
    set("elf_file", elf_file.clone());
    set("template_id", template_id.clone());
    set("template_name", template_name.clone());

    let file_list = template
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Template `{template_id}` has no files array"))?;
    if file_list.is_empty() {
        return Err(format!("Template `{template_id}` has no files"));
    }
    let mut seen_paths = HashSet::new();
    let mut files = Vec::new();
    for item in file_list {
        let raw_path = item
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Template `{template_id}` has a file without path"))?;
        let path = safe_output_path(raw_path)?;
        if !seen_paths.insert(path.to_ascii_lowercase()) {
            return Err(format!("Template `{template_id}` has duplicate file `{path}`"));
        }
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Template `{template_id}` file `{path}` has no text"))?;
        let rendered = render_text(text, &vars)?;
        files.push((path, rendered));
    }
    // The plugin owns `.openidea/settings.toml` so every generated project
    // has the Debug preset enabled consistently; replace any template copy.
    files.retain(|(path, _)| !path.eq_ignore_ascii_case(IDE_SETTINGS_PATH));
    files.push((IDE_SETTINGS_PATH.to_string(), IDE_SETTINGS_TOML.to_string()));

    Ok(ScaffoldPlan {
        project_name,
        files,
        probe_rs_chip,
        jlink_device,
        elf_file,
        flash_address: format!("0x{flash_start:08X}"),
        core_family,
    })
}

#[cfg(test)]
mod tests {
    use super::plan_from_template;
    use serde_json::{json, Value};
    use std::path::Path;

    fn load_repo_template(id: &str) -> Value {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("templates").join(id);
        let text = std::fs::read_to_string(dir.join("template.json")).unwrap();
        let mut manifest: Value = serde_json::from_str(&text).unwrap();
        let files: Vec<Value> = manifest["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item.as_str())
            .map(|relative| {
                json!({
                    "path": relative,
                    "text": std::fs::read_to_string(dir.join(relative)).unwrap(),
                })
            })
            .collect();
        manifest["files"] = Value::Array(files);
        manifest
    }

    fn params(core: &str, chip: &str) -> Value {
        json!({
            "core": core,
            "flashStart": "0x08000000",
            "flashSize": 1048576,
            "ramStart": "0x20000000",
            "ramSize": 131072,
            "debugBackend": "probe-rs",
            "chip": chip,
            "device": chip
        })
    }

    #[test]
    fn renders_external_cortex_m_template_without_hardcoding() {
        let template = load_repo_template("generic-cortex-m");
        let result = plan_from_template(&template, &params("cortex-m4", "DEMOCHIP"), "demo-board").unwrap();
        assert_eq!(result.project_name, "demo-board");
        assert_eq!(result.core_family, "arm");
        let names: Vec<&str> = result.files.iter().map(|(path, _)| path.as_str()).collect();
        assert!(names.contains(&"CMakeLists.txt"));
        assert!(names.contains(&"CMakePresets.json"));
        assert!(names.contains(&"cmake/arm-gcc.cmake"));
        assert!(names.contains(&".openidea/settings.toml"));
        assert!(names.contains(&"startup/startup.s"));
        assert!(names.contains(&"linker.ld"));
        assert!(names.contains(&"src/main.c"));
        let file = |name: &str| &result.files.iter().find(|(path, _)| path == name).unwrap().1;
        let settings = file(".openidea/settings.toml");
        assert!(settings.contains("enabledPresets = [\"Debug\"]"));
        assert!(settings.contains("activeProfile = \"Debug\""));
        assert!(!names.iter().any(|path| path.contains("debug") || path.contains("probe_rs_dap")));

        // A template-provided copy is replaced by the plugin's canonical file.
        let mut with_settings = template.clone();
        with_settings["files"].as_array_mut().unwrap().push(json!({
            "path": ".openidea/settings.toml",
            "text": "old = true\n"
        }));
        let overridden = plan_from_template(&with_settings, &params("cortex-m4", "DEMOCHIP"), "demo-board").unwrap();
        let settings = &overridden.files.iter().find(|(path, _)| path == ".openidea/settings.toml").unwrap().1;
        assert!(settings.contains("enabledPresets = [\"Debug\"]"));
        assert!(!settings.contains("old = true"));
        let cmake = file("CMakeLists.txt");
        assert!(cmake.contains("project(demo-board"));
        assert!(cmake.contains("-mcpu=cortex-m4"));
        assert!(!cmake.contains("{{"));
        assert!(!cmake.contains("probe-rs download"));
        let linker = file("linker.ld");
        assert!(linker.contains("ORIGIN = 0x08000000, LENGTH = 0x00100000"));
        assert!(linker.contains("ORIGIN = 0x20000000, LENGTH = 0x00020000"));
        assert_eq!(result.probe_rs_chip, "DEMOCHIP");
        assert_eq!(result.elf_file, "build/Debug/demo-board.elf");
        assert_eq!(result.flash_address, "0x08000000");
    }

    #[test]
    fn renders_external_riscv_templates() {
        let rv32 = plan_from_template(
            &load_repo_template("generic-riscv32"),
            &params("riscv", "demo-rv"),
            "rv-demo",
        )
        .unwrap();
        assert_eq!(rv32.core_family, "riscv");
        let names: Vec<&str> = rv32.files.iter().map(|(path, _)| path.as_str()).collect();
        assert!(names.contains(&"cmake/riscv-gcc.cmake"));
        assert!(!names.contains(&"cmake/arm-gcc.cmake"));
        let file = |name: &str| &rv32.files.iter().find(|(path, _)| path == name).unwrap().1;
        assert!(file("CMakeLists.txt").contains("-march=rv32imac"));
        assert!(file("CMakeLists.txt").contains("-mabi=ilp32"));
        assert!(file("CMakePresets.json").contains("cmake/riscv-gcc.cmake"));
        assert!(file("linker.ld").contains("ENTRY(_start)"));
        assert!(file("startup/startup.s").contains("call main"));

        let rv64 = plan_from_template(
            &load_repo_template("generic-riscv64"),
            &params("riscv64", "demo-rv64"),
            "rv64-demo",
        )
        .unwrap();
        let cmake = &rv64.files.iter().find(|(path, _)| path == "CMakeLists.txt").unwrap().1;
        assert!(cmake.contains("-march=rv64imac"));
        assert!(cmake.contains("-mabi=lp64"));
    }

    #[test]
    fn rejects_unsafe_chip_unknown_core_missing_memory_and_unknown_placeholder() {
        let template = load_repo_template("generic-cortex-m");
        assert!(plan_from_template(&template, &params("cortex-m4", "bad;chip"), "p").is_err());
        assert!(plan_from_template(&template, &params("unknown-core", "DEMO"), "p").is_err());
        let missing_memory = json!({"core": "cortex-m4", "flashStart": "0x08000000", "flashSize": 1000, "ramStart": "0x20000000", "ramSize": 131072});
        assert!(plan_from_template(&template, &missing_memory, "p").is_err());
        let bad_template = json!({
            "id": "bad", "core_family": "arm", "cores": [{"id": "cortex-m4", "label": "Cortex-M4"}],
            "default_core": "cortex-m4", "files": [{"path": "a.txt", "text": "{{unknown_var}}"}]
        });
        assert!(plan_from_template(&bad_template, &params("cortex-m4", "DEMO"), "p").is_err());
        let traversal = json!({
            "id": "bad", "core_family": "arm", "cores": [{"id": "cortex-m4", "label": "Cortex-M4"}],
            "default_core": "cortex-m4", "files": [{"path": "../escape.txt", "text": "x"}]
        });
        assert!(plan_from_template(&traversal, &params("cortex-m4", "DEMO"), "p").is_err());
    }

    #[test]
    fn external_cortex_m_template_configures_and_builds_when_toolchain_is_available() {
        let Ok(probe) = std::process::Command::new("cmake").arg("--version").output() else { return };
        if !probe.status.success() {
            return;
        }
        let Ok(gcc) = std::process::Command::new("arm-none-eabi-gcc").arg("--version").output() else { return };
        if !gcc.status.success() {
            return;
        }
        let template = load_repo_template("generic-cortex-m");
        let plan = plan_from_template(&template, &params("cortex-m4", "DEMO"), "demo").unwrap();
        let dir = std::env::temp_dir().join(format!("openidea-template-build-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in &plan.files {
            let full = dir.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, text).unwrap();
        }
        let settings = &plan.files.iter().find(|(path, _)| path == ".openidea/settings.toml").unwrap().1;
        assert!(settings.contains("enabledPresets = [\"Debug\"]"));
        let configure = std::process::Command::new("cmake")
            .args(["--preset", "Debug", "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            configure.status.success(),
            "configure failed:\n{}\n{}",
            String::from_utf8_lossy(&configure.stdout),
            String::from_utf8_lossy(&configure.stderr)
        );
        let build = std::process::Command::new("cmake")
            .args(["--build", "--preset", "Debug"])
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "build failed:\n{}\n{}",
            String::from_utf8_lossy(&build.stdout),
            String::from_utf8_lossy(&build.stderr)
        );
        assert!(dir.join("build/Debug/demo.elf").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
