//! Validation of user-chosen folders (approved folders, exclusions, project roots).

use std::path::Path;

use dtm_core::error::{CoreError, CoreResult};
use dtm_privacy::paths;

fn invalid(reason: impl Into<String>) -> CoreError {
    CoreError::invalid("path", reason)
}

/// Canonical, display-friendly form of a directory path.
fn canonical(path: &Path) -> CoreResult<String> {
    let canon = std::fs::canonicalize(path).map_err(|_| invalid("the folder does not exist"))?;
    if !canon.is_dir() {
        return Err(invalid("not a folder"));
    }
    let s = canon.to_string_lossy();
    Ok(s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned())
}

/// Folders that must never be monitored as a whole.
fn forbidden_roots() -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    for (var, why) in [
        ("SystemRoot", "system folders cannot be monitored"),
        ("ProgramFiles", "program folders cannot be monitored"),
        ("ProgramFiles(x86)", "program folders cannot be monitored"),
        ("ProgramData", "system folders cannot be monitored"),
    ] {
        if let Some(v) = std::env::var_os(var) {
            out.push((v.to_string_lossy().into_owned(), why));
        }
    }
    out
}

/// Validate a folder for monitoring/exclusion/project registration.
///
/// Rejects: missing paths and files; drive roots; the user's whole profile
/// folder; system and program folders; the application's own data folder
/// (monitoring it would record the database's own writes).
pub fn validate_folder(path: &Path, app_data_dir: &Path) -> CoreResult<String> {
    if !path.is_absolute() {
        return Err(invalid("must be an absolute path"));
    }
    let folder = canonical(path)?;
    if Path::new(&folder).parent().is_none() {
        return Err(invalid(
            "an entire drive cannot be monitored; choose a specific folder",
        ));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let home = home.to_string_lossy();
        if paths::normalize(&folder) == paths::normalize(&home) {
            return Err(invalid(
                "your whole user folder is too broad; choose a specific subfolder",
            ));
        }
    }
    for (root, why) in forbidden_roots() {
        if paths::is_within(&folder, &root) {
            return Err(invalid(why));
        }
    }
    if let Ok(data) = std::fs::canonicalize(app_data_dir) {
        let data = data.to_string_lossy();
        let data = data.strip_prefix(r"\\?\").unwrap_or(&data);
        if paths::overlaps(&folder, data) {
            return Err(invalid(
                "the application's own data folder cannot be monitored",
            ));
        }
    }
    Ok(folder)
}
