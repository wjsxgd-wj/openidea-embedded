//! Generic external project-template loader.
//!
//! Agent stores **no project templates**: a template pack is a directory with
//! `template.json` and the template files it lists. Packs are read from
//! request `template_dirs`, `OPENIDEA_EMBEDDED_TEMPLATE_DIRS`, the project's
//! `.openidea/embedded-templates`, the user data directory and a `templates/`
//! folder next to the Agent executable. The first pack with a given `id` wins.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

const MAX_FILES_PER_TEMPLATE: usize = 128;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TEMPLATE_BYTES: u64 = 8 * 1024 * 1024;

fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

fn user_templates_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(value).join("openidea-embedded").join("templates"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").filter(|value| !value.is_empty()).map(|value| {
            PathBuf::from(value)
                .join("Library")
                .join("Application Support")
                .join("openidea-embedded")
                .join("templates")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
            return Some(PathBuf::from(xdg).join("openidea-embedded").join("templates"));
        }
        std::env::var_os("HOME").filter(|value| !value.is_empty()).map(|value| {
            PathBuf::from(value)
                .join(".config")
                .join("openidea-embedded")
                .join("templates")
        })
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

/// Collects template-pack directories in priority order.
pub fn template_dirs_from_params(params: &Value) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(list) = params.get("template_dirs").and_then(Value::as_array) {
        for item in list {
            if let Some(path) = item.as_str().map(str::trim).filter(|value| !value.is_empty()) {
                dirs.push(PathBuf::from(path));
            }
        }
    }
    if let Ok(value) = std::env::var("OPENIDEA_EMBEDDED_TEMPLATE_DIRS") {
        for path in std::env::split_paths(&value) {
            if !path.as_os_str().is_empty() {
                dirs.push(path);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join(".openidea").join("embedded-templates"));
    }
    if let Some(dir) = user_templates_dir() {
        dirs.push(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("templates"));
    }
    let mut seen = HashSet::new();
    dirs.retain(|dir| seen.insert(dir.to_string_lossy().to_ascii_lowercase()));
    dirs
}

fn clean_text(value: Option<&Value>, max: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .chars()
        .take(max)
        .collect()
}

fn safe_rel_path(raw: &str) -> Result<String, String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() {
        return Err("empty file path".into());
    }
    let path = Path::new(&normalized);
    if path.is_absolute()
        || path.components().any(|part| {
            matches!(
                part,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(format!("template file path must stay inside the pack: {raw}"));
    }
    let clean: Vec<&str> = normalized
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect();
    if clean.is_empty() {
        return Err("empty file path".into());
    }
    Ok(clean.join("/"))
}

fn parse_cores(manifest: &Value) -> Result<(Vec<Value>, String), String> {
    let list = manifest
        .get("cores")
        .and_then(Value::as_array)
        .ok_or("template.json needs a non-empty `cores` array")?;
    let mut cores = Vec::new();
    let mut seen = HashSet::new();
    for item in list {
        let (id, label) = match item {
            Value::String(id) => (id.trim().to_string(), id.trim().to_string()),
            Value::Object(map) => (
                map.get("id").and_then(Value::as_str).unwrap_or("").trim().to_string(),
                map.get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            ),
            _ => continue,
        };
        if id.is_empty() || !seen.insert(id.to_ascii_lowercase()) {
            continue;
        }
        cores.push(json!({
            "id": id,
            "label": if label.is_empty() { id.clone() } else { label },
        }));
    }
    if cores.is_empty() {
        return Err("template.json has no valid cores".into());
    }
    let requested_default = clean_text(manifest.get("default_core"), 64);
    let default_core = if !requested_default.is_empty()
        && cores.iter().any(|core| {
            core["id"]
                .as_str()
                .map(|id| id.eq_ignore_ascii_case(&requested_default))
                .unwrap_or(false)
        })
    {
        requested_default
    } else {
        cores[0]["id"].as_str().unwrap_or("").to_string()
    };
    Ok((cores, default_core))
}

fn read_template_pack(dir: &Path) -> Result<Value, String> {
    let manifest_path = dir.join("template.json");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|error| format!("cannot read `{}`: {error}", manifest_path.display()))?;
    let manifest: Value = serde_json::from_str(&text)
        .map_err(|error| format!("invalid template.json: {error}"))?;
    let schema = manifest.get("schema").and_then(Value::as_u64).unwrap_or(1);
    if schema != 1 {
        return Err(format!("unsupported template pack schema {schema} (supported: 1)"));
    }
    let id = clean_text(manifest.get("id"), 64);
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err("template.json needs a valid `id` (letters, digits, '_', '-', '.')".into());
    }
    let name = {
        let value = clean_text(manifest.get("name"), 120);
        if value.is_empty() { id.clone() } else { value }
    };
    let description = clean_text(manifest.get("description"), 500);
    let core_family = clean_text(manifest.get("core_family"), 32).to_ascii_lowercase();
    if core_family.is_empty() {
        return Err("template.json needs a non-empty `core_family`".into());
    }
    let (cores, default_core) = parse_cores(&manifest)?;
    let mut variables = serde_json::Map::new();
    if let Some(map) = manifest.get("variables").and_then(Value::as_object) {
        for (key, value) in map {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => continue,
            };
            if !key.trim().is_empty() {
                variables.insert(key.trim().to_string(), Value::String(text));
            }
        }
    }
    let file_list = manifest
        .get("files")
        .and_then(Value::as_array)
        .ok_or("template.json needs a non-empty `files` array")?;
    if file_list.is_empty() || file_list.len() > MAX_FILES_PER_TEMPLATE {
        return Err(format!(
            "template.json `files` must contain 1..{MAX_FILES_PER_TEMPLATE} entries"
        ));
    }
    let mut seen_files = HashSet::new();
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    for item in file_list {
        let raw = item
            .as_str()
            .ok_or("template.json `files` entries must be relative path strings")?;
        let relative = safe_rel_path(raw)?;
        if !seen_files.insert(relative.to_ascii_lowercase()) {
            return Err(format!("duplicate template file `{relative}`"));
        }
        let path = dir.join(&relative);
        let meta = std::fs::metadata(&path)
            .map_err(|error| format!("cannot stat template file `{relative}`: {error}"))?;
        if !meta.is_file() {
            return Err(format!("template file `{relative}` is not a regular file"));
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(format!("template file `{relative}` is larger than 2 MiB"));
        }
        total_bytes = total_bytes.saturating_add(meta.len());
        if total_bytes > MAX_TEMPLATE_BYTES {
            return Err("template pack files exceed 8 MiB".into());
        }
        let content = std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read template file `{relative}` as UTF-8: {error}"))?;
        files.push(json!({ "path": relative, "text": content }));
    }
    Ok(json!({
        "id": id,
        "name": name,
        "description": description,
        "core_family": core_family,
        "cores": cores,
        "default_core": default_core,
        "variables": variables,
        "files": files,
        "dir": forward_slashes(&dir.to_string_lossy()),
    }))
}

/// Scans template-pack directories (each immediate subdirectory with
/// `template.json`) and returns `(templates, warnings)`. First pack with a
/// given id wins.
pub fn scan_templates(dirs: &[PathBuf]) -> (Vec<Value>, Vec<String>) {
    let mut templates: Vec<Value> = Vec::new();
    let mut warnings = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    for root in dirs {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && path.join("template.json").is_file())
            .collect();
        children.sort();
        for dir in children {
            match read_template_pack(&dir) {
                Ok(template) => {
                    let id = template["id"].as_str().unwrap_or("").to_string();
                    if !seen_ids.insert(id.to_ascii_lowercase()) {
                        warnings.push(format!(
                            "template pack `{id}` in `{}` is ignored (same id already loaded)",
                            dir.display()
                        ));
                    } else {
                        templates.push(template);
                    }
                }
                Err(error) => warnings.push(format!(
                    "template pack `{}`: {error}",
                    dir.display()
                )),
            }
        }
    }
    (templates, warnings)
}

/// `template.list` — returns all loaded external project templates.
pub fn list(params: &Value) -> Result<Value, (i32, String)> {
    let dirs = template_dirs_from_params(params);
    let (templates, warnings) = scan_templates(&dirs);
    Ok(json!({ "templates": templates, "warnings": warnings }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openidea-template-test-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_pack(root: &Path, id: &str) {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("template.json"),
            json!({
                "schema": 1,
                "id": id,
                "name": "Demo template",
                "description": "demo",
                "core_family": "demo",
                "cores": [{"id":"demo-core","label":"Demo Core"}],
                "default_core": "demo-core",
                "variables": {"arch": "demo-arch"},
                "files": ["CMakeLists.txt", "src/main.c"]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(dir.join("CMakeLists.txt"), "project({{project_name}})\n").unwrap();
        std::fs::write(dir.join("src/main.c"), "int main(void) { return 0; }\n").unwrap();
    }

    #[test]
    fn loads_external_template_packs_and_rejects_bad_paths() {
        let root = temp_dir("load");
        write_pack(&root, "demo");
        let (templates, warnings) = scan_templates(std::slice::from_ref(&root));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(templates.len(), 1);
        let template = &templates[0];
        assert_eq!(template["id"], "demo");
        assert_eq!(template["core_family"], "demo");
        assert_eq!(template["cores"][0]["id"], "demo-core");
        assert_eq!(template["default_core"], "demo-core");
        assert_eq!(template["files"].as_array().unwrap().len(), 2);
        assert_eq!(template["files"][0]["path"], "CMakeLists.txt");
        assert!(template["files"][0]["text"].as_str().unwrap().contains("{{project_name}}"));

        let bad_root = temp_dir("bad");
        std::fs::create_dir_all(bad_root.join("bad")).unwrap();
        std::fs::write(
            bad_root.join("bad/template.json"),
            json!({
                "schema": 1, "id": "bad", "core_family": "demo",
                "cores": ["demo-core"], "files": ["../escape.txt"]
            })
            .to_string(),
        )
        .unwrap();
        let (templates, warnings) = scan_templates(&[bad_root]);
        assert!(templates.is_empty());
        assert!(warnings.iter().any(|warning| warning.contains("must stay inside")));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn duplicate_template_ids_first_pack_wins() {
        let first = temp_dir("dup-first");
        let second = temp_dir("dup-second");
        write_pack(&first, "demo");
        write_pack(&second, "demo");
        let (templates, warnings) = scan_templates(&[first.clone(), second]);
        assert_eq!(templates.len(), 1);
        assert!(warnings.iter().any(|warning| warning.contains("same id already loaded")));
        let _ = std::fs::remove_dir_all(first);
    }

    #[test]
    fn repo_templates_load_without_warnings() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("templates");
        let (templates, warnings) = scan_templates(&[repo]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let ids: Vec<&str> = templates.iter().filter_map(|item| item["id"].as_str()).collect();
        assert!(ids.contains(&"generic-cortex-m"), "{ids:?}");
        assert!(ids.contains(&"generic-riscv32"), "{ids:?}");
        assert!(ids.contains(&"generic-riscv64"), "{ids:?}");
        let arm = templates.iter().find(|item| item["id"] == "generic-cortex-m").unwrap();
        let files: Vec<&str> = arm["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|file| file["path"].as_str())
            .collect();
        assert!(files.contains(&"cmake/arm-gcc.cmake"));
        assert!(files.contains(&"startup/startup.s"));
        let rv = templates.iter().find(|item| item["id"] == "generic-riscv32").unwrap();
        assert_eq!(rv["variables"]["arch"], "rv32imac");
        assert_eq!(rv["cores"][0]["id"], "riscv");
    }
}
