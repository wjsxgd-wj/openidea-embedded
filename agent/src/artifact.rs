//! Project-root containment for firmware artifacts.
//!
//! A project's configuration (`mcu-tools.toml`, workspace settings) must not be
//! able to make Debug or Flash use a file outside the project, including via
//! `..` segments, absolute paths, or symlinks pointing elsewhere. All checks
//! resolve the canonical path and fail closed on any rejection.

use std::path::{Path, PathBuf};

/// Canonicalizes `path` and returns it only when it resolves inside the
/// canonical project root. Used by directory walks and glob scans so symlinked
/// files or directories cannot escape the project.
pub fn canonical_project_path(root_canon: &Path, path: &Path) -> Option<PathBuf> {
    let canonical = std::fs::canonicalize(path).ok()?;
    canonical.starts_with(root_canon).then_some(canonical)
}

/// Resolves `raw` relative to `root` and verifies that its canonical target is
/// an existing file inside the canonical `root` (symlinks are resolved first).
///
/// Returns the un-canonicalized candidate path (absolute when `raw` was
/// relative) so callers do not pass Windows `\\?\` verbatim paths to external
/// tools.
pub fn resolve_project_artifact(
    root: &Path,
    raw: &str,
    label: &str,
) -> Result<PathBuf, (i32, String)> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err((-32602, format!("{label} path is empty")));
    }
    let root_canon = std::fs::canonicalize(root).map_err(|error| {
        (
            -32000,
            format!("{label}: cannot resolve project root `{}`: {error}", root.display()),
        )
    })?;
    let requested = Path::new(raw);
    let candidate = if requested.is_absolute() {
        requested.to_path_buf()
    } else {
        root.join(requested)
    };
    let canonical = std::fs::canonicalize(&candidate)
        .map_err(|_| (-32000, format!("{label} not found: {raw}")))?;
    if !canonical.starts_with(&root_canon) {
        return Err((
            -32000,
            format!("{label} path is outside the project root: {raw}"),
        ));
    }
    if !canonical.is_file() {
        return Err((-32000, format!("{label} is not a file: {raw}")));
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "openidea-artifact-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn accepts_files_inside_the_project_root() {
        let base = temp_base("inside");
        let project = base.join("project");
        std::fs::create_dir_all(project.join("build")).unwrap();
        let file = project.join("build").join("app.elf");
        std::fs::write(&file, b"ELF").unwrap();

        let resolved = resolve_project_artifact(&project, "build/app.elf", "ELF").unwrap();
        assert_eq!(resolved, file);
        // An absolute path that resolves inside the project is also allowed.
        let resolved = resolve_project_artifact(
            &project,
            &file.to_string_lossy(),
            "ELF",
        )
        .unwrap();
        assert_eq!(resolved, file);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_parent_escape_and_absolute_outside_paths() {
        let base = temp_base("outside");
        let project = base.join("project");
        let other = base.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let fixture = other.join("fixture.elf");
        std::fs::write(&fixture, b"ELF").unwrap();

        let error = resolve_project_artifact(&project, "../other/fixture.elf", "ELF")
            .unwrap_err();
        assert!(error.1.contains("outside the project root"), "{error:?}");

        let absolute = fixture.to_string_lossy().into_owned();
        let error = resolve_project_artifact(&project, &absolute, "ELF").unwrap_err();
        assert!(error.1.contains("outside the project root"), "{error:?}");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rejects_symlink_escape() {
        let base = temp_base("symlink");
        let project = base.join("project");
        let other = base.join("other");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let fixture = other.join("fixture.elf");
        std::fs::write(&fixture, b"ELF").unwrap();
        let link = project.join("link.elf");

        #[cfg(unix)]
        std::os::unix::fs::symlink(&fixture, &link).unwrap();
        #[cfg(windows)]
        {
            if let Err(error) = std::os::windows::fs::symlink_file(&fixture, &link) {
                // Unprivileged Windows runners may not be able to create symlinks;
                // Linux CI still executes this assertion.
                eprintln!("skipping symlink escape assertion on Windows: {error}");
                let _ = std::fs::remove_dir_all(&base);
                return;
            }
        }

        let error = resolve_project_artifact(&project, "link.elf", "ELF").unwrap_err();
        assert!(error.1.contains("outside the project root"), "{error:?}");
        let _ = std::fs::remove_dir_all(&base);
    }
}
