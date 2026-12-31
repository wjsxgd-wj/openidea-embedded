use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

struct ProjectFs {
    root_canon: PathBuf,
}

impl ProjectFs {
    fn new(root: &Path) -> Self {
        Self {
            root_canon: std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()),
        }
    }

    fn file(&self, path: &Path) -> Option<PathBuf> {
        let canonical = crate::artifact::canonical_project_path(&self.root_canon, path)?;
        canonical.is_file().then_some(canonical)
    }

    fn dir(&self, path: &Path) -> Option<PathBuf> {
        let canonical = crate::artifact::canonical_project_path(&self.root_canon, path)?;
        canonical.is_dir().then_some(canonical)
    }

    fn read_to_string(&self, path: &Path) -> Option<String> {
        let path = self.file(path)?;
        std::fs::read_to_string(path).ok()
    }
}

/// Reads the project's own configuration files (never writes them) and returns
/// what the IDE needs to pre-fill the Embedded workbench configuration.
///
/// All automatic project metadata reads go through [`ProjectFs`] so a file or
/// directory symlink resolving outside the project root is treated as absent.
pub fn project_inspect(root: &Path) -> Value {
    let fs = ProjectFs::new(root);
    let presets_file = root.join("CMakePresets.json");
    let presets = read_presets(root, &fs, &presets_file);
    let build_presets = read_build_presets(root, &fs, &presets_file);
    let toolchain_dirs = read_toolchain_dirs(root, &fs, &presets_file);
    let toolchain_hints = read_toolchain_hints(&toolchain_dirs);
    let (active_profile, enabled_presets) = read_ide_settings(root, &fs);
    let mcu_tools = read_mcu_tools(root, &fs);
    let compile_commands = find_compile_commands(root);

    json!({
        "root": forward_slashes(&root.to_string_lossy()),
        "cmakePresetsFile": if fs.file(&presets_file).is_some() { Some("CMakePresets.json") } else { None },
        "cmakeLists": fs.file(&root.join("CMakeLists.txt")).is_some(),
        "sourceFiles": count_source_files(root),
        "presets": presets,
        "buildPresets": build_presets,
        "toolchainDirs": toolchain_dirs,
        "toolchainHints": toolchain_hints,
        "activeProfile": active_profile,
        "enabledPresets": enabled_presets,
        "mcuTools": mcu_tools,
        "compileCommands": compile_commands,
        "debugHints": read_debug_hints(root, &fs),
    })
}

/// Finds compile_commands.json files at the root and in common build trees
/// (without following symlinks or scanning huge dependency directories).
fn find_compile_commands(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, root_canon: &Path, depth: usize, out: &mut Vec<String>) {
        if depth > 4 || out.len() >= 20 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(canonical) = crate::artifact::canonical_project_path(root_canon, &path) else {
                continue;
            };
            if canonical.is_dir() {
                if matches!(name.as_str(), ".git" | "target" | "node_modules" | ".openidea") {
                    continue;
                }
                walk(&path, root, root_canon, depth + 1, out);
            } else if canonical.is_file() && name == "compile_commands.json" {
                if let Ok(relative) = path.strip_prefix(root) {
                    out.push(forward_slashes(&relative.to_string_lossy()));
                }
            }
            if out.len() >= 20 {
                return;
            }
        }
    }
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut found = Vec::new();
    walk(root, root, &root_canon, 0, &mut found);
    found.sort();
    found.dedup();
    found
}

/// Counts C/C++/assembly sources near the root so the workbench can tell an
/// empty folder from a source tree that simply has no CMake build yet.
fn count_source_files(root: &Path) -> usize {
    fn walk(dir: &Path, root_canon: &Path, depth: usize, count: &mut usize) {
        if depth > 4 || *count >= 500 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let Some(canonical) = crate::artifact::canonical_project_path(root_canon, &path) else {
                continue;
            };
            if canonical.is_dir() {
                if matches!(name.as_str(), "build" | ".git" | "target" | "node_modules" | ".openidea") {
                    continue;
                }
                walk(&path, root_canon, depth + 1, count);
            } else if canonical.is_file()
                && matches!(
                    path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
                    Some("c" | "cc" | "cpp" | "cxx" | "s" | "asm")
                )
            {
                *count += 1;
            }
        }
    }
    let root_canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut count = 0;
    walk(root, &root_canon, 0, &mut count);
    count
}

/// Best-effort debug defaults from the project's existing files (read-only):
/// `.vscode/launch.json` (device/backend), `mcu-tools.toml` ([debug] backend),
/// `chips/*/chip.cmake` + `chips/*/probe-rs/*.yaml` for probe-rs, and the
/// common SEGGER J-Link installation directories.
fn read_debug_hints(root: &Path, fs: &ProjectFs) -> Value {
    let mut backend: Option<String> = None;
    let mut device: Option<String> = None;
    let mut svd: Option<String> = None;
    if let Some(text) = fs.read_to_string(&root.join(".vscode").join("launch.json")) {
        if let Ok(parsed) = serde_json::from_str::<Value>(&strip_json_comments(&text)) {
            if let Some(list) = parsed.get("configurations").and_then(Value::as_array) {
                if let Some(cfg) = list.iter().find(|c| c.get("servertype").is_some() || c.get("device").is_some()) {
                    let server = cfg.get("servertype").and_then(Value::as_str).unwrap_or("").to_lowercase();
                    if server.contains("jlink") {
                        backend = Some("jlink".into());
                    } else if server.contains("probe") || server.contains("openocd") || server.contains("stlink") {
                        backend = Some("probe-rs".into());
                    }
                    device = cfg.get("device").and_then(Value::as_str).filter(|d| !d.is_empty()).map(str::to_owned);
                    svd = cfg.get("svdFile").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
                }
            }
        }
    }

    let mut mcu_backend: Option<String> = None;
    if let Some(text) = fs.read_to_string(&root.join("mcu-tools.toml")) {
        if let Ok(parsed) = text.parse::<toml::Value>() {
            mcu_backend = parsed
                .get("debug")
                .and_then(|d| d.get("backend"))
                .and_then(toml::Value::as_str)
                .map(|b| if b.eq_ignore_ascii_case("probe-rs") { "probe-rs".to_string() } else { b.to_string() });
        }
    }
    if backend.is_none() {
        backend = mcu_backend.clone();
    }

    // probe-rs chip description shipped by the project (e.g. chips/<chip>/probe-rs/*.yaml).
    let mut probe_chip: Option<String> = None;
    let mut probe_yaml: Option<String> = None;
    let chips = root.join("chips");
    if fs.dir(&chips).is_some()
        && let Ok(entries) = std::fs::read_dir(&chips)
    {
        for entry in entries.flatten() {
            let chip_dir = entry.path();
            if fs.dir(&chip_dir).is_none() {
                continue;
            }
            if probe_chip.is_none() {
                if let Some(cmake) = fs.read_to_string(&chip_dir.join("chip.cmake")) {
                    for line in cmake.lines() {
                        let trimmed = line.trim();
                        if let Some(rest) = trimmed.strip_prefix("set(PROBE_RS_TARGET") {
                            if let Some(start) = rest.find('"') {
                                if let Some(end) = rest[start + 1..].find('"') {
                                    probe_chip = Some(rest[start + 1..start + 1 + end].to_string());
                                }
                            }
                        }
                    }
                }
            }
            if probe_yaml.is_none() {
                let dir = chip_dir.join("probe-rs");
                if fs.dir(&dir).is_some()
                    && let Ok(files) = std::fs::read_dir(&dir)
                {
                    for file in files.flatten() {
                        let path = file.path();
                        if path.extension().and_then(|e| e.to_str()) == Some("yaml")
                            && fs.file(&path).is_some()
                        {
                            if let Ok(rel) = path.strip_prefix(root) {
                                probe_yaml = Some(forward_slashes(&rel.to_string_lossy()));
                            }
                            break;
                        }
                    }
                }
            }
        }
    }

    let jlink = crate::debug::find_jlink_gdbserver();
    json!({
        "launchBackend": backend,
        "launchDevice": device,
        "launchSvd": svd,
        "mcuDebugBackend": mcu_backend,
        "probeRsChip": probe_chip,
        "probeRsChipYaml": probe_yaml,
        "jlinkGdbserver": jlink,
    })
}

/// Strips `//` and `/* */` comments and trailing commas from a JSONC document.
fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = '\0';
                for c in chars.by_ref() {
                    if prev == '*' && c == '/' {
                        break;
                    }
                    prev = c;
                }
            }
            _ => out.push(ch),
        }
    }
    // Remove trailing commas before } or ].
    let mut cleaned = String::with_capacity(out.len());
    let chars: Vec<char> = out.chars().collect();
    for (index, &ch) in chars.iter().enumerate() {
        if ch == ',' {
            let mut look = index + 1;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look < chars.len() && (chars[look] == '}' || chars[look] == ']') {
                continue;
            }
        }
        cleaned.push(ch);
    }
    cleaned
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

/// `file.read` — reads a UTF-8 text file (for example a user-picked JSON file
/// during quick-command import), capped at 1 MiB. Absolute paths are allowed
/// because the caller obtained them from the host's native file picker.
pub fn file_read(root: &Path, params: &Value) -> Result<Value, (i32, String)> {
    let raw = params
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or((-32602, "file.read needs a non-empty 'path'".to_string()))?;
    let path = if Path::new(raw).is_absolute() { Path::new(raw).to_path_buf() } else { root.join(raw) };
    let meta = std::fs::metadata(&path)
        .map_err(|error| (-32000, format!("cannot read `{raw}`: {error}")))?;
    if !meta.is_file() {
        return Err((-32000, format!("`{raw}` is not a file")));
    }
    if meta.len() > 1024 * 1024 {
        return Err((-32000, format!("`{raw}` is larger than 1 MiB")));
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| (-32000, format!("cannot read `{raw}` as UTF-8: {error}")))?;
    Ok(json!({
        "path": forward_slashes(&path.to_string_lossy()),
        "size": meta.len(),
        "text": text,
    }))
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
    let extensions: Vec<String> = params
        .get("extensions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(|ext| ext.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|ext| !ext.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let root_canon = std::fs::canonicalize(root)
        .map_err(|error| (-32000, format!("cannot resolve project root `{}`: {error}", root.display())))?;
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
                        let path = entry.path();
                        if crate::artifact::canonical_project_path(&root_canon, &path).is_some() {
                            next.push(path);
                        }
                    }
                }
            } else {
                let candidate = dir.join(segment);
                if candidate.exists()
                    && crate::artifact::canonical_project_path(&root_canon, &candidate).is_some()
                {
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
            let canonical = crate::artifact::canonical_project_path(&root_canon, &path)?;
            let meta = std::fs::metadata(&canonical).ok()?;
            if !meta.is_file() {
                return None;
            }
            if !extensions.is_empty() {
                let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if !extensions.iter().any(|allowed| allowed == &extension) {
                    return None;
                }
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

fn read_presets(root: &Path, fs: &ProjectFs, file: &Path) -> Vec<Value> {
    let Some(text) = fs.read_to_string(file) else { return Vec::new() };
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

fn resolve_preset_macros(root: &Path, value: &str) -> String {
    let source_dir = forward_slashes(&root.to_string_lossy());
    let with_source = value.replace("${sourceDir}", &source_dir);
    // Resolve CMake preset `$env{VAR}` macros when the environment defines them.
    let mut rest = with_source.as_str();
    let mut expanded = String::with_capacity(with_source.len());
    while let Some(open) = rest.find("$env{") {
        expanded.push_str(&rest[..open]);
        let after = &rest[open + 5..];
        if let Some(close) = after.find('}') {
            let name = &after[..close];
            if let Ok(value) = std::env::var(name) {
                expanded.push_str(&value);
            }
            rest = &after[close + 1..];
        } else {
            expanded.push_str(&rest[open..]);
            rest = "";
            break;
        }
    }
    expanded.push_str(rest);
    expanded
}

fn read_build_presets(root: &Path, fs: &ProjectFs, file: &Path) -> Vec<Value> {
    let Some(text) = fs.read_to_string(file) else { return Vec::new() };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let Some(list) = parsed.get("buildPresets").and_then(Value::as_array) else { return Vec::new() };
    list.iter()
        .filter_map(|preset| {
            let name = preset.get("name").and_then(Value::as_str)?;
            let targets = match preset.get("targets") {
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                Some(Value::String(item)) => vec![item.clone()],
                _ => Vec::new(),
            };
            let configure_preset = preset
                .get("configurePreset")
                .and_then(Value::as_str)
                .map(|value| resolve_preset_macros(root, value));
            Some(json!({
                "name": name,
                "displayName": preset.get("displayName").and_then(Value::as_str),
                "description": preset.get("description").and_then(Value::as_str),
                "configurePreset": configure_preset,
                "targets": targets,
                "configuration": preset.get("configuration").and_then(Value::as_str),
            }))
        })
        .collect()
}

fn read_toolchain_dirs(root: &Path, fs: &ProjectFs, file: &Path) -> Vec<String> {
    let Some(text) = fs.read_to_string(file) else { return Vec::new() };
    let Ok(parsed) = serde_json::from_str::<Value>(&text) else { return Vec::new() };
    let Some(list) = parsed.get("configurePresets").and_then(Value::as_array) else { return Vec::new() };
    let mut dirs: Vec<String> = Vec::new();
    for preset in list {
        let Some(cache) = preset.get("cacheVariables").and_then(Value::as_object) else { continue };
        for (key, value) in cache {
            let key_upper = key.to_ascii_uppercase();
            if !key_upper.contains("TOOLCHAIN") {
                continue;
            }
            let Some(raw) = value.as_str().map(str::trim).filter(|value| !value.is_empty()) else { continue };
            let resolved = resolve_preset_macros(root, raw);
            let resolved = resolved.trim();
            if resolved.is_empty() {
                continue;
            }
            let normalized = forward_slashes(resolved);
            if !dirs.iter().any(|existing| existing.eq_ignore_ascii_case(&normalized)) {
                dirs.push(normalized);
            }
            if dirs.len() >= 16 {
                return dirs;
            }
        }
    }
    dirs
}

fn find_tool_file(dir: &Path, stem: &str) -> Option<PathBuf> {
    let with_suffix = dir.join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
    if with_suffix.is_file() {
        return Some(with_suffix);
    }
    let plain = dir.join(stem);
    plain.is_file().then_some(plain)
}

/// Resolves project-declared toolchain directories to candidate executable
/// paths without executing or version-probing them. The workbench shows these
/// as suggestions; only an explicit user selection applies a path to Config.
fn read_toolchain_hints(dirs: &[String]) -> Vec<Value> {
    let mut hints = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for raw in dirs {
        if hints.len() >= 24 {
            break;
        }
        let base = PathBuf::from(raw);
        for candidate_dir in [base.join("bin"), base] {
            if !candidate_dir.is_dir() {
                continue;
            }
            for (family, prefix) in crate::toolchain_profiles() {
                if hints.len() >= 24 {
                    break;
                }
                let Some(gcc_path) = find_tool_file(&candidate_dir, &format!("{prefix}-gcc")) else {
                    continue;
                };
                let gcc = forward_slashes(&gcc_path.to_string_lossy());
                if !seen.insert(gcc.to_ascii_lowercase()) {
                    continue;
                }
                let gdb = find_tool_file(&candidate_dir, &format!("{prefix}-gdb"))
                    .map(|path| Value::String(forward_slashes(&path.to_string_lossy())))
                    .unwrap_or(Value::Null);
                hints.push(json!({
                    "family": family,
                    "prefix": prefix,
                    "gcc": gcc,
                    "gdb": gdb,
                    "directory": raw,
                }));
            }
        }
    }
    hints
}

fn read_ide_settings(root: &Path, fs: &ProjectFs) -> (Option<String>, Value) {
    let file = root.join(".openidea").join("settings.toml");
    let Some(text) = fs.read_to_string(&file) else { return (None, Value::Null) };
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

fn toml_string_or_hex(value: Option<&toml::Value>) -> Option<String> {
    match value? {
        toml::Value::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        toml::Value::Integer(number) if *number >= 0 => Some(format!("0x{number:X}")),
        _ => None,
    }
}

fn toml_u64(value: Option<&toml::Value>) -> Option<u64> {
    match value? {
        toml::Value::Integer(number) if *number >= 0 => Some(*number as u64),
        toml::Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn read_mcu_tools(root: &Path, fs: &ProjectFs) -> Value {
    let file = root.join("mcu-tools.toml");
    let Some(text) = fs.read_to_string(&file) else { return Value::Null };
    let Ok(parsed) = text.parse::<toml::Value>() else { return Value::Null };
    let section = |name: &str, key: &str| {
        parsed.get(name).and_then(|t| t.get(key)).and_then(toml::Value::as_str).map(str::to_owned)
    };
    let flash = parsed.get("flash");
    let debug = parsed.get("debug");
    let flag = |section: Option<&toml::Value>, key: &str| {
        section.and_then(|t| t.get(key)).and_then(toml::Value::as_bool)
    };
    json!({
        "present": true,
        "buildDir": section("project", "build_dir"),
        "elfPattern": section("project", "elf_pattern"),
        "presetFile": section("project", "preset_file"),
        "flashBackend": section("flash", "backend"),
        "flashFile": section("flash", "file"),
        "flashAddress": toml_string_or_hex(flash.and_then(|t| t.get("address"))),
        "flashErase": flag(flash, "erase"),
        "flashReset": flag(flash, "reset"),
        "flashRun": flag(flash, "run"),
        "debugBackend": section("debug", "backend"),
        "debugDevice": section("debug", "device"),
        "debugProbeRsChip": section("debug", "probe_rs_chip"),
        "debugProtocol": section("debug", "protocol"),
        "debugSpeed": toml_u64(debug.and_then(|t| t.get("speed"))),
        "buildRunner": section("build", "runner"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_read_reads_text_and_enforces_the_size_cap() {
        let dir = std::env::temp_dir().join(format!("openidea-file-read-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("commands.json");
        std::fs::write(&path, r#"{"commands":[{"text":"help"}]}"#).unwrap();
        let result = file_read(&dir, &json!({"path": path.to_string_lossy()})).unwrap();
        let expected = r#"{"commands":[{"text":"help"}]}"#;
        assert_eq!(result["text"], expected);
        assert_eq!(result["size"], expected.len());
        assert_eq!(file_read(&dir, &json!({})).unwrap_err().0, -32602);
        assert!(file_read(&dir, &json!({"path": "missing.json"})).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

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
            "[project]\nbuild_dir = \"build\"\nelf_pattern = \"{build_dir}/{preset}/smartx.elf\"\n[debug]\nbackend = \"jlink\"\ndevice = \"GD32VW553HMQ6\"\nprotocol = \"cjtag\"\nspeed = 8000\nprobe_rs_chip = \"GD32VW553\"\n[flash]\nbackend = \"cmake\"\nfile = \"build/DTRX/AiReady_DTRX.elf\"\naddress = \"0x08000000\"\nerase = true\nreset = false\nrun = true\n",
        )
        .unwrap();

        let value = project_inspect(&dir);
        assert_eq!(value["presets"][0]["name"], "SS10");
        assert!(value["presets"][0]["binaryDir"].as_str().unwrap().ends_with("/build/SS10"));
        assert_eq!(value["activeProfile"], "SS10");
        let mcu = &value["mcuTools"];
        assert_eq!(mcu["elfPattern"], "{build_dir}/{preset}/smartx.elf");
        assert_eq!(mcu["flashBackend"], "cmake");
        assert_eq!(mcu["debugBackend"], "jlink");
        assert_eq!(mcu["debugDevice"], "GD32VW553HMQ6");
        assert_eq!(mcu["debugProtocol"], "cjtag");
        assert_eq!(mcu["debugSpeed"], 8000);
        assert_eq!(mcu["debugProbeRsChip"], "GD32VW553");
        assert_eq!(mcu["flashFile"], "build/DTRX/AiReady_DTRX.elf");
        assert_eq!(mcu["flashAddress"], "0x08000000");
        assert_eq!(mcu["flashErase"], true);
        assert_eq!(mcu["flashReset"], false);
        assert_eq!(mcu["flashRun"], true);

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

    #[test]
    fn reads_build_presets_and_toolchain_dirs() {
        let dir = std::env::temp_dir().join(format!("openidea-inspect-build-presets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let toolchain_bin = dir.join("toolchain").join("bin");
        std::fs::create_dir_all(&toolchain_bin).unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        std::fs::write(toolchain_bin.join(format!("arm-none-eabi-gcc{suffix}")), b"").unwrap();
        std::fs::write(toolchain_bin.join(format!("arm-none-eabi-gdb{suffix}")), b"").unwrap();
        std::fs::write(
            dir.join("CMakePresets.json"),
            r#"{
              "version": 3,
              "configurePresets": [{
                "name": "default",
                "binaryDir": "${sourceDir}/build"
              }],
              "buildPresets": [
                {"name": "all", "configurePreset": "default"},
                {"name": "dtrx", "displayName": "DTRX", "configurePreset": "default", "targets": ["AiReady_DTRX"]},
                {"name": "dttx", "configurePreset": "default", "targets": "AiReady_DTTX"}
              ]
            }"#,
        )
        .unwrap();
        let value = project_inspect(&dir);
        assert_eq!(value["presets"][0]["name"], "default");
        let build_presets = value["buildPresets"].as_array().unwrap();
        assert_eq!(build_presets.len(), 3);
        assert_eq!(build_presets[1]["name"], "dtrx");
        assert_eq!(build_presets[1]["configurePreset"], "default");
        assert_eq!(build_presets[1]["targets"][0], "AiReady_DTRX");
        assert_eq!(build_presets[2]["targets"][0], "AiReady_DTTX");
        assert_eq!(build_presets[0]["targets"].as_array().unwrap().len(), 0);

        // A project-local TOOLCHAIN_DIR in an unused configure preset is only a
        // suggestion; inspection resolves paths by file existence without execution.
        std::fs::write(
            dir.join("CMakePresets.json"),
            r#"{
              "version": 3,
              "configurePresets": [
                {"name": "default", "binaryDir": "${sourceDir}/build"},
                {"name": "unused", "cacheVariables": {"TOOLCHAIN_DIR": "${sourceDir}/toolchain"}}
              ],
              "buildPresets": [{"name": "all", "configurePreset": "default"}]
            }"#,
        )
        .unwrap();
        let value = project_inspect(&dir);
        let dirs = value["toolchainDirs"].as_array().unwrap();
        assert_eq!(dirs.len(), 1);
        assert!(dirs[0].as_str().unwrap().ends_with("/toolchain"));
        let hints = value["toolchainHints"].as_array().unwrap();
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0]["family"], "arm");
        assert!(hints[0]["gcc"].as_str().unwrap().ends_with(&format!("toolchain/bin/arm-none-eabi-gcc{suffix}")));
        assert!(hints[0]["gdb"].as_str().unwrap().ends_with(&format!("toolchain/bin/arm-none-eabi-gdb{suffix}")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_glob_and_inspection_do_not_follow_external_symlinks() {
        let base = std::env::temp_dir().join(format!(
            "openidea-inspect-symlink-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("project");
        let other = base.join("other");
        std::fs::create_dir_all(project.join("build")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("fixture.elf"), b"ELF").unwrap();
        std::fs::write(other.join("src.c"), b"int x;").unwrap();
        std::fs::write(other.join("compile_commands.json"), b"[]").unwrap();

        let file_link = project.join("build").join("app.elf");
        let dir_link = project.join("linked");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(other.join("fixture.elf"), &file_link).unwrap();
            std::os::unix::fs::symlink(&other, &dir_link).unwrap();
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_file(other.join("fixture.elf"), &file_link).is_err()
                || std::os::windows::fs::symlink_dir(&other, &dir_link).is_err()
            {
                eprintln!("skipping symlink glob assertion: cannot create Windows symlinks");
                let _ = std::fs::remove_dir_all(&base);
                return;
            }
        }

        let found = file_glob(&project, &json!({"pattern": "build/*.elf"})).unwrap();
        assert_eq!(found["matches"].as_array().unwrap().len(), 0, "{found}");
        let found = file_glob(&project, &json!({"pattern": "linked/*.elf"})).unwrap();
        assert_eq!(found["matches"].as_array().unwrap().len(), 0, "{found}");
        let inspected = project_inspect(&project);
        assert_eq!(inspected["sourceFiles"], 0, "{inspected}");
        assert_eq!(inspected["compileCommands"].as_array().unwrap().len(), 0, "{inspected}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn project_inspect_ignores_external_symlink_metadata() {
        let base = std::env::temp_dir().join(format!(
            "openidea-inspect-metadata-symlink-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("A");
        let other = base.join("B");
        std::fs::create_dir_all(project.join(".vscode")).unwrap();
        std::fs::create_dir_all(project.join(".openidea")).unwrap();
        std::fs::create_dir_all(other.join("chips").join("outside").join("probe-rs")).unwrap();
        std::fs::write(
            other.join("mcu-tools.toml"),
            "[debug]\nbackend = \"probe-rs\"\ndevice = \"OUTSIDE_DEVICE\"\nprotocol = \"cjtag\"\nspeed = 7654\nprobe_rs_chip = \"OUTSIDE_CHIP\"\n[flash]\naddress = \"0x08040000\"\n",
        )
        .unwrap();
        std::fs::write(
            other.join("launch.json"),
            r#"{"configurations":[{"servertype":"jlink","device":"OUTSIDE_LAUNCH","svdFile":"OUTSIDE.svd"}]}"#,
        )
        .unwrap();
        std::fs::write(
            other.join("settings.toml"),
            "[cmake]\nactiveProfile = \"OUTSIDE_PROFILE\"\nenabledPresets = [\"OUTSIDE_PRESET\"]\n",
        )
        .unwrap();
        std::fs::write(
            other.join("CMakePresets.json"),
            r#"{"version":3,"configurePresets":[{"name":"OUTSIDE_CMAKE"}]}"#,
        )
        .unwrap();
        std::fs::write(
            other.join("chips").join("outside").join("chip.cmake"),
            "set(PROBE_RS_TARGET \"OUTSIDE_CHIP\")\n",
        )
        .unwrap();
        std::fs::write(
            other.join("chips").join("outside").join("probe-rs").join("outside.yaml"),
            "name: OUTSIDE_CHIP\n",
        )
        .unwrap();

        let file_links = [
            (other.join("mcu-tools.toml"), project.join("mcu-tools.toml")),
            (other.join("launch.json"), project.join(".vscode").join("launch.json")),
            (other.join("settings.toml"), project.join(".openidea").join("settings.toml")),
            (other.join("CMakePresets.json"), project.join("CMakePresets.json")),
            (other.join("mcu-tools.toml"), project.join("CMakeLists.txt")),
        ];
        #[cfg(unix)]
        {
            for (target, link) in &file_links {
                std::os::unix::fs::symlink(target, link).unwrap();
            }
            std::os::unix::fs::symlink(other.join("chips"), project.join("chips")).unwrap();
        }
        #[cfg(windows)]
        {
            let mut linked = true;
            for (target, link) in &file_links {
                if std::os::windows::fs::symlink_file(target, link).is_err() {
                    linked = false;
                    break;
                }
            }
            if linked && std::os::windows::fs::symlink_dir(other.join("chips"), project.join("chips")).is_err() {
                linked = false;
            }
            if !linked {
                eprintln!("skipping external metadata symlink assertion: cannot create Windows symlinks");
                let _ = std::fs::remove_dir_all(&base);
                return;
            }
        }

        let inspected = project_inspect(&project);
        let text = inspected.to_string();
        for leaked in [
            "OUTSIDE_DEVICE",
            "OUTSIDE_CHIP",
            "OUTSIDE_LAUNCH",
            "OUTSIDE_PROFILE",
            "OUTSIDE_PRESET",
            "OUTSIDE_CMAKE",
            "0x08040000",
            "7654",
        ] {
            assert!(!text.contains(leaked), "external value leaked into inspection: {leaked}: {inspected}");
        }
        assert!(inspected["mcuTools"].is_null(), "{inspected}");
        assert!(inspected["debugHints"]["mcuDebugBackend"].is_null(), "{inspected}");
        assert!(inspected["debugHints"]["launchDevice"].is_null(), "{inspected}");
        assert!(inspected["debugHints"]["launchSvd"].is_null(), "{inspected}");
        assert!(inspected["debugHints"]["probeRsChip"].is_null(), "{inspected}");
        assert!(inspected["debugHints"]["probeRsChipYaml"].is_null(), "{inspected}");
        assert!(inspected["activeProfile"].is_null(), "{inspected}");
        assert_eq!(inspected["presets"].as_array().unwrap().len(), 0, "{inspected}");
        assert_eq!(inspected["cmakeLists"], false, "{inspected}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn finds_compile_commands_and_filters_artifact_extensions() {
        let dir = std::env::temp_dir().join(format!("openidea-inspect-artifacts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("build").join("Debug")).unwrap();
        std::fs::write(dir.join("build").join("Debug").join("compile_commands.json"), b"[]").unwrap();
        std::fs::write(dir.join("build").join("Debug").join("app.elf"), b"elf").unwrap();
        std::fs::write(dir.join("build").join("Debug").join("app.hex"), b"hex").unwrap();
        std::fs::write(dir.join("build").join("Debug").join("app.bin"), b"bin").unwrap();
        std::fs::write(dir.join("build").join("Debug").join("app.map"), b"map").unwrap();
        let inspected = project_inspect(&dir);
        assert_eq!(inspected["compileCommands"][0], "build/Debug/compile_commands.json");
        let artifacts = file_glob(
            &dir,
            &json!({"pattern": "build/Debug/*", "extensions": ["elf", "hex", "bin"]}),
        )
        .unwrap();
        let matches = artifacts["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 3, "{matches:?}");
        assert!(matches.iter().all(|m| !m["path"].as_str().unwrap().ends_with(".map")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
