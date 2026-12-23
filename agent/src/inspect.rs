use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Reads the project's own configuration files (never writes them) and returns
/// what the IDE needs to pre-fill the Embedded workbench configuration.
pub fn project_inspect(root: &Path) -> Value {
    let presets_file = root.join("CMakePresets.json");
    let presets = read_presets(root, &presets_file);
    let (active_profile, enabled_presets) = read_ide_settings(root);
    let mcu_tools = read_mcu_tools(root);

    json!({
        "root": forward_slashes(&root.to_string_lossy()),
        "cmakePresetsFile": if presets_file.is_file() { Some("CMakePresets.json") } else { None },
        "presets": presets,
        "activeProfile": active_profile,
        "enabledPresets": enabled_presets,
        "mcuTools": mcu_tools,
    })
}

/// `file.stat` — existence, size and modification time relative to the project root.
pub fn file_stat(root: &Path, params: &Value) -> Result<Value, (i32, String)> {
    let raw = params
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or((-32602, "file.stat needs a non-empty 'path'".to_string()))?;
    let path = if Path::new(raw).is_absolute() { Path::new(raw).to_path_buf() } else { root.join(raw) };
    let shown = forward_slashes(&path.to_string_lossy());
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => {
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            Ok(json!({ "exists": true, "path": shown, "size": meta.len(), "modifiedMs": modified_ms }))
        }
        Ok(_) => Ok(json!({ "exists": false, "path": shown, "reason": "not a file" })),
        Err(_) => Ok(json!({ "exists": false, "path": shown })),
    }
}

/// `file.glob` — resolves a project-relative pattern such as
/// `build/SS10/*.elf`. Only `*` and `?` inside one path segment are supported;
/// `..` and absolute patterns are refused.
pub fn file_glob(root: &Path, params: &Value) -> Result<Value, (i32, String)> {
    let pattern = params
        .get("pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or((-32602, "file.glob needs a non-empty 'pattern'".to_string()))?;
    let normalized = pattern.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') || normalized.split('/').any(|s| s == "..") {
        return Err((-32602, format!("pattern must stay inside the project: {pattern}")));
    }
    let segments: Vec<String> = normalized.split('/').filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let mut current: Vec<PathBuf> = vec![root.to_path_buf()];
    for segment in &segments {
        let mut next = Vec::new();
        for dir in &current {
            if segment.contains('*') || segment.contains('?') {
                let Ok(entries) = std::fs::read_dir(dir) else { continue };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if wildcard_match(segment, &name) {
                        next.push(entry.path());
                    }
                }
            } else {
                let candidate = dir.join(segment);
                if candidate.exists() {
                    next.push(candidate);
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    let mut matches: Vec<Value> = current
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            if !meta.is_file() {
                return None;
            }
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            let relative = path.strip_prefix(root).unwrap_or(&path);
            Some(json!({
                "path": forward_slashes(&relative.to_string_lossy()),
                "size": meta.len(),
                "modifiedMs": modified_ms,
            }))
        })
        .collect();
    matches.sort_by(|a, b| b["modifiedMs"].as_u64().cmp(&a["modifiedMs"].as_u64()));
    matches.truncate(50);
    Ok(json!({ "pattern": normalized, "matches": matches }))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(star_pos) = star {
            p = star_pos + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

fn read_presets(root: &Path, file: &Path) -> Vec<Value> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let source_dir = forward_slashes(&root.to_string_lossy());
    let Some(list) = parsed.get("configurePresets").and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|preset| {
            let name = preset.get("name").and_then(Value::as_str)?;
            let cache = preset.get("cacheVariables");
            let cache_str = |key: &str| cache.and_then(|c| c.get(key)).and_then(Value::as_str).map(str::to_owned);
            let binary_dir = preset
                .get("binaryDir")
                .and_then(Value::as_str)
                .map(|dir| dir.replace("${sourceDir}", &source_dir).replace("${sourceDir}", &source_dir))
                .map(|dir| forward_slashes(&dir));
            Some(json!({
                "name": name,
                "displayName": preset.get("displayName").and_then(Value::as_str),
                "description": preset.get("description").and_then(Value::as_str),
                "binaryDir": binary_dir,
                "buildType": cache_str("CMAKE_BUILD_TYPE"),
                "board": cache_str("BOARD"),
                "product": cache_str("PRODUCT"),
                "chip": cache_str("CHIP"),
            }))
        })
        .collect()
}

fn read_ide_settings(root: &Path) -> (Option<String>, Value) {
    let file = root.join(".openidea").join("settings.toml");
    let Ok(text) = std::fs::read_to_string(file) else { return (None, Value::Null) };
    let Ok(parsed) = text.parse::<toml::Value>() else { return (None, Value::Null) };
    let cmake = parsed.get("cmake");
    let active = cmake.and_then(|c| c.get("activeProfile")).and_then(toml::Value::as_str).map(str::to_owned);
    let enabled = cmake
        .and_then(|c| c.get("enabledPresets"))
        .and_then(toml::Value::as_array)
        .map(|items| {
            Value::Array(items.iter().filter_map(|v| v.as_str().map(|s| Value::String(s.to_owned()))).collect())
        })
        .unwrap_or(Value::Null);
    (active, enabled)
}

fn read_mcu_tools(root: &Path) -> Value {
    let file = root.join("mcu-tools.toml");
    let Ok(text) = std::fs::read_to_string(&file) else { return Value::Null };
    let Ok(parsed) = text.parse::<toml::Value>() else { return Value::Null };
    let section = |name: &str, key: &str| {
        parsed.get(name).and_then(|t| t.get(key)).and_then(toml::Value::as_str).map(str::to_owned)
    };
    json!({
        "present": true,
        "buildDir": section("project", "build_dir"),
        "elfPattern": section("project", "elf_pattern"),
        "presetFile": section("project", "preset_file"),
        "flashBackend": section("flash", "backend"),
        "debugBackend": section("debug", "backend"),
        "buildRunner": section("build", "runner"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_when_files_are_missing() {
        let dir = std::env::temp_dir().join(format!("openidea-inspect-empty-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let value = project_inspect(&dir);
        assert_eq!(value["presets"].as_array().unwrap().len(), 0);
        assert!(value["activeProfile"].is_null());
        assert!(value["mcuTools"].is_null());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_presets_and_ide_settings() {
        let dir = std::env::temp_dir().join(format!("openidea-inspect-full-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".openidea")).unwrap();
        std::fs::write(
            dir.join("CMakePresets.json"),
            r#"{"version":6,"configurePresets":[{"name":"SS10","displayName":"SS10","binaryDir":"${sourceDir}/build/SS10","cacheVariables":{"BOARD":"SS10","PRODUCT":"SS10"}}]}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join(".openidea").join("settings.toml"),
            "[cmake]\nenabledPresets = [\"SS10\"]\nactiveProfile = \"SS10\"\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("mcu-tools.toml"),
            "[project]\nbuild_dir = \"build\"\nelf_pattern = \"{build_dir}/{preset}/smartx.elf\"\n[flash]\nbackend = \"cmake\"\n",
        )
        .unwrap();

        let value = project_inspect(&dir);
        assert_eq!(value["presets"][0]["name"], "SS10");
        assert!(value["presets"][0]["binaryDir"].as_str().unwrap().ends_with("/build/SS10"));
        assert_eq!(value["activeProfile"], "SS10");
        assert_eq!(value["mcuTools"]["elfPattern"], "{build_dir}/{preset}/smartx.elf");
        assert_eq!(value["mcuTools"]["flashBackend"], "cmake");

        std::fs::write(dir.join("a.elf"), b"hello").unwrap();
        let stat = file_stat(&dir, &json!({"path": "a.elf"})).unwrap();
        assert_eq!(stat["exists"], true);
        assert_eq!(stat["size"], 5);
        let missing = file_stat(&dir, &json!({"path": "nope.elf"})).unwrap();
        assert_eq!(missing["exists"], false);

        std::fs::create_dir_all(dir.join("build").join("SS10")).unwrap();
        std::fs::write(dir.join("build").join("SS10").join("app.elf"), b"elf").unwrap();
        std::fs::write(dir.join("build").join("SS10").join("app.map"), b"map").unwrap();
        let found = file_glob(&dir, &json!({"pattern": "build/SS10/*.elf"})).unwrap();
        assert_eq!(found["matches"].as_array().unwrap().len(), 1);
        assert_eq!(found["matches"][0]["path"], "build/SS10/app.elf");
        assert!(file_glob(&dir, &json!({"pattern": "../*.elf"})).is_err());
        assert_eq!(file_glob(&dir, &json!({"pattern": "build/SS30/*.elf"})).unwrap()["matches"].as_array().unwrap().len(), 0);
        assert!(wildcard_match("app-?.elf", "app-1.elf"));
        assert!(!wildcard_match("app-?.elf", "app-12.elf"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
