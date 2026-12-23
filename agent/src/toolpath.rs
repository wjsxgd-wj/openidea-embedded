//! Effective PATH for child tool processes.
//!
//! On Windows the IDE's plugin host sometimes launches the Agent with a
//! reduced/login-shell PATH that misses the user's registry PATH entries
//! (ARM GCC, CMake, Ninja, probe-rs, ...). Child tools then fail with "not
//! found" even though an interactive terminal finds them. Build the PATH from
//! the process environment plus the HKCU/HKLM `Environment\Path` registry
//! values and pass it explicitly to every tool the Agent starts.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::OnceLock;

fn build_path() -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    #[cfg(windows)]
    add_windows_registry_dirs(&mut dirs);
    std::env::join_paths(dirs).unwrap_or_default()
}

pub fn effective_path() -> &'static OsStr {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(build_path).as_os_str()
}

/// The environment key currently used for PATH (usually `Path` on Windows),
/// so overriding it does not create a duplicate entry.
pub fn path_env() -> (OsString, OsString) {
    let key = std::env::vars_os()
        .map(|(key, _)| key)
        .find(|key| key.to_string_lossy().eq_ignore_ascii_case("PATH"))
        .unwrap_or_else(|| OsString::from("PATH"));
    (key, effective_path().to_os_string())
}

#[cfg(windows)]
fn add_windows_registry_dirs(dirs: &mut Vec<PathBuf>) {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let sources = [
        (HKEY_CURRENT_USER, "Environment"),
        (HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"),
    ];
    for (root, subkey) in sources {
        let Ok(key) = RegKey::predef(root).open_subkey(subkey) else { continue };
        let Ok(raw) = key.get_value::<String, _>("Path") else { continue };
        let expanded = expand_percent(&raw);
        for entry in expanded.split(';') {
            let entry = entry.trim().trim_matches('"');
            if entry.is_empty() {
                continue;
            }
            let path = PathBuf::from(entry);
            let already = dirs.iter().any(|existing| {
                existing.to_string_lossy().eq_ignore_ascii_case(&path.to_string_lossy())
            });
            if !already {
                dirs.push(path);
            }
        }
    }
}

#[cfg(windows)]
fn expand_percent(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::with_capacity(value.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '%' {
            if let Some(offset) = chars[i + 1..].iter().position(|&c| c == '%') {
                let end = i + 1 + offset;
                let name: String = chars[i + 1..end].iter().collect();
                if !name.is_empty() {
                    if let Ok(expanded) = std::env::var(&name) {
                        out.push_str(&expanded);
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
