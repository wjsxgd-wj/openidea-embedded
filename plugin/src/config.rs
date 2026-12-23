//! Workbench configuration: everything project-specific is either detected
//! from the open project or edited by the user, never hard-coded.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ELF_PATTERN_WITH_PRESET: &str = "{build_dir}/{preset}/*.elf";
pub const ELF_PATTERN_PLAIN: &str = "{build_dir}/*.elf";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    /// Preset used for the next task. Empty when the project does not use presets.
    pub preset: String,
    /// Preset remembered as the project default (the star in the workbench).
    pub default_preset: String,
    pub build_dir: String,
    pub elf_pattern: String,
    pub configure_cmd: String,
    /// Optional Kconfig task (e.g. RT-Thread `menuconfig`). Empty hides the button.
    pub menuconfig_cmd: String,
    pub build_cmd: String,
    pub rebuild_cmd: String,
    pub clean_cmd: String,
    pub flash_cmd: String,
    /// Program used for "detect probe" (`<program> list`).
    pub probe_rs_program: String,
    pub serial_port: String,
    pub serial_baud: u32,
    /// Appended to every line sent to the serial port: "\r\n", "\n", "\r" or "".
    pub serial_line_ending: String,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            preset: String::new(),
            default_preset: String::new(),
            build_dir: "build".into(),
            elf_pattern: ELF_PATTERN_PLAIN.into(),
            configure_cmd: "cmake -S . -B {build_dir}".into(),
            menuconfig_cmd: String::new(),
            build_cmd: "cmake --build {build_dir}".into(),
            rebuild_cmd: "cmake --build {build_dir} --clean-first".into(),
            clean_cmd: "cmake --build {build_dir} --target clean".into(),
            flash_cmd: "cmake --build {build_dir} --target flash".into(),
            probe_rs_program: "probe-rs".into(),
            serial_port: String::new(),
            serial_baud: 115200,
            serial_line_ending: "\r\n".into(),
        }
    }
}

/// Preset-based CMake templates used when the project has `CMakePresets.json` presets.
pub fn preset_commands() -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    (
        "cmake --preset {preset}",
        "cmake --build --preset {preset}",
        "cmake --build --preset {preset} --clean-first",
        "cmake --build --preset {preset} --target clean",
        "cmake --build --preset {preset} --target flash",
    )
}

fn plain_commands() -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    (
        "cmake -S . -B {build_dir}",
        "cmake --build {build_dir}",
        "cmake --build {build_dir} --clean-first",
        "cmake --build {build_dir} --target clean",
        "cmake --build {build_dir} --target flash",
    )
}

/// Returns the configured commands clamped to sane values (called on every save).
pub fn sanitize(mut config: ProjectConfig) -> ProjectConfig {
    let clean = |s: String, max: usize| s.trim().chars().take(max).collect::<String>();
    config.preset = clean(config.preset, 128);
    config.default_preset = clean(config.default_preset, 128);
    config.build_dir = clean(config.build_dir, 260);
    if config.build_dir.is_empty() {
        config.build_dir = "build".into();
    }
    config.elf_pattern = clean(config.elf_pattern, 260);
    for command in [
        &mut config.configure_cmd,
        &mut config.menuconfig_cmd,
        &mut config.build_cmd,
        &mut config.rebuild_cmd,
        &mut config.clean_cmd,
        &mut config.flash_cmd,
    ] {
        *command = clean(std::mem::take(command), 1000);
    }
    config.probe_rs_program = clean(config.probe_rs_program, 260);
    if config.probe_rs_program.is_empty() {
        config.probe_rs_program = "probe-rs".into();
    }
    config.serial_port = clean(config.serial_port, 64);
    config.serial_baud = config.serial_baud.clamp(300, 4_000_000);
    config.serial_line_ending = match config.serial_line_ending.as_str() {
        "\\n" | "\n" => "\n".into(),
        "\\r" | "\r" => "\r".into(),
        "" => String::new(),
        _ => "\r\n".into(),
    };
    config
}

/// Fills a fresh (or untouched) configuration with what was detected in the
/// project. Templates the user already changed are never overwritten.
pub fn apply_detected(mut config: ProjectConfig, detected: &Value, has_kconfig: bool) -> ProjectConfig {
    let presets: Vec<String> = detected["presets"]
        .as_array()
        .map(|items| items.iter().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let active = detected["activeProfile"].as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let has_presets = !presets.is_empty();

    if has_presets {
        let pick = active.filter(|p| presets.iter().any(|known| known == p)).unwrap_or_else(|| presets[0].clone());
        if config.default_preset.is_empty() || !presets.contains(&config.default_preset) {
            config.default_preset = pick.clone();
        }
        if config.preset.is_empty() || !presets.contains(&config.preset) {
            config.preset = config.default_preset.clone();
        }
        if config.elf_pattern == ELF_PATTERN_PLAIN {
            config.elf_pattern = ELF_PATTERN_WITH_PRESET.into();
        }
        let defaults = ProjectConfig::default();
        let (configure, build, rebuild, clean, flash) = preset_commands();
        if config.configure_cmd == defaults.configure_cmd {
            config.configure_cmd = configure.into();
        }
        if config.build_cmd == defaults.build_cmd {
            config.build_cmd = build.into();
        }
        if config.rebuild_cmd == defaults.rebuild_cmd {
            config.rebuild_cmd = rebuild.into();
        }
        if config.clean_cmd == defaults.clean_cmd {
            config.clean_cmd = clean.into();
        }
        if config.flash_cmd == defaults.flash_cmd {
            config.flash_cmd = flash.into();
        }
    } else {
        let (configure, build, rebuild, clean, flash) = plain_commands();
        let defaults = ProjectConfig::default();
        if config.configure_cmd == defaults.configure_cmd {
            config.configure_cmd = configure.into();
        }
        if config.build_cmd == defaults.build_cmd {
            config.build_cmd = build.into();
        }
        if config.rebuild_cmd == defaults.rebuild_cmd {
            config.rebuild_cmd = rebuild.into();
        }
        if config.clean_cmd == defaults.clean_cmd {
            config.clean_cmd = clean.into();
        }
        if config.flash_cmd == defaults.flash_cmd {
            config.flash_cmd = flash.into();
        }
    }

    // Optional hints from a companion `mcu-tools.toml`, when present.
    if let Some(dir) = detected["mcuTools"]["buildDir"].as_str().filter(|s| !s.is_empty())
        && config.build_dir == "build"
    {
        config.build_dir = dir.to_owned();
    }
    if let Some(pattern) = detected["mcuTools"]["elfPattern"].as_str().filter(|s| !s.is_empty())
        && matches!(config.elf_pattern.as_str(), ELF_PATTERN_PLAIN | ELF_PATTERN_WITH_PRESET)
    {
        config.elf_pattern = pattern.to_owned();
    }

    // A Kconfig file at the project root suggests a `menuconfig` build target.
    // Without presets the plain CMake form is used; the user can edit or clear it.
    if has_kconfig && config.menuconfig_cmd.is_empty() {
        config.menuconfig_cmd = if has_presets {
            "cmake --build --preset {preset} --target menuconfig".into()
        } else {
            "cmake --build {build_dir} --target menuconfig".into()
        };
    }
    config
}

/// Replaces `{name}` placeholders.
pub fn substitute(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in vars {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// Splits a command line into argv. Single and double quotes group words; there
/// is no shell expansion (programs are started directly).
pub fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for ch in line.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
                started = true;
            }
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                started = true;
            }
            None if ch.is_whitespace() => {
                if started || !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(ch);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err(format!("Unterminated quote in command: {line}"));
    }
    if started || !current.is_empty() {
        words.push(current);
    }
    Ok(words)
}

/// Expands placeholders and splits into `(program, args)` for `job.start`.
pub fn build_command(template: &str, vars: &[(&str, &str)]) -> Result<(String, Vec<String>), String> {
    let expanded = substitute(template.trim(), vars);
    let mut words = split_command(&expanded)?;
    if words.is_empty() {
        return Err("Command is empty; fill it in under Project configuration".to_string());
    }
    let program = words.remove(0);
    Ok((program, words))
}

/// Resolves the configured ELF pattern into a project-relative path pattern.
pub fn elf_pattern_of(config: &ProjectConfig) -> String {
    substitute(
        &config.elf_pattern,
        &[("build_dir", config.build_dir.as_str()), ("preset", config.preset.as_str())],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detected_with_presets() -> Value {
        json!({
            "presets": [{"name": "alpha"}, {"name": "beta"}],
            "activeProfile": "beta",
            "mcuTools": {"buildDir": "out", "elfPattern": "out/{preset}/app.elf"}
        })
    }

    #[test]
    fn first_run_uses_detected_values() {
        let config = apply_detected(ProjectConfig::default(), &detected_with_presets(), true);
        assert_eq!(config.preset, "beta");
        assert_eq!(config.default_preset, "beta");
        assert_eq!(config.build_dir, "out");
        assert_eq!(config.elf_pattern, "out/{preset}/app.elf");
        assert_eq!(config.build_cmd, "cmake --build --preset {preset}");
        assert_eq!(config.flash_cmd, "cmake --build --preset {preset} --target flash");
        assert_eq!(config.menuconfig_cmd, "cmake --build --preset {preset} --target menuconfig");
    }

    #[test]
    fn projects_without_presets_get_plain_cmake_defaults() {
        let config = apply_detected(ProjectConfig::default(), &json!({"presets": []}), false);
        assert_eq!(config.preset, "");
        assert_eq!(config.build_cmd, "cmake --build {build_dir}");
        assert_eq!(config.elf_pattern, ELF_PATTERN_PLAIN);
        assert_eq!(config.menuconfig_cmd, "");
    }

    #[test]
    fn kconfig_without_presets_gets_the_plain_menuconfig_template() {
        let config = apply_detected(ProjectConfig::default(), &json!({"presets": []}), true);
        assert_eq!(config.menuconfig_cmd, "cmake --build {build_dir} --target menuconfig");
    }

    #[test]
    fn user_edited_commands_are_kept_on_redetect() {
        let mut config = ProjectConfig::default();
        config.build_cmd = "ninja -C {build_dir}".into();
        config.default_preset = "alpha".into();
        config.menuconfig_cmd = "make menuconfig".into();
        let config = apply_detected(config, &detected_with_presets(), true);
        assert_eq!(config.build_cmd, "ninja -C {build_dir}");
        assert_eq!(config.default_preset, "alpha");
        assert_eq!(config.preset, "alpha");
        assert_eq!(config.menuconfig_cmd, "make menuconfig");
    }

    #[test]
    fn expands_placeholders_and_quotes() {
        let (program, args) =
            build_command("cmake --build --preset \"{preset}\" --target flash", &[("preset", "SS10")]).unwrap();
        assert_eq!(program, "cmake");
        assert_eq!(args, ["--build", "--preset", "SS10", "--target", "flash"]);
    }

    #[test]
    fn rejects_empty_and_unterminated_commands() {
        assert!(build_command("   ", &[]).is_err());
        assert!(build_command("cmake \"unterminated", &[]).is_err());
    }

    #[test]
    fn sanitize_clamps_baud_and_line_endings() {
        let config = sanitize(ProjectConfig { serial_baud: 5, serial_line_ending: "\\n".into(), ..Default::default() });
        assert_eq!(config.serial_baud, 300);
        assert_eq!(config.serial_line_ending, "\n");
        let config = sanitize(ProjectConfig { serial_baud: 99_000_000, ..Default::default() });
        assert_eq!(config.serial_baud, 4_000_000);
    }

    #[test]
    fn elf_pattern_substitutes_build_dir_and_preset() {
        let mut config = ProjectConfig::default();
        config.build_dir = "build".into();
        config.preset = "SS10_V11".into();
        config.elf_pattern = ELF_PATTERN_WITH_PRESET.into();
        assert_eq!(elf_pattern_of(&config), "build/SS10_V11/*.elf");
    }
}
