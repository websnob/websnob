//! Which files of the template a new app gets: shared by build.rs, which embeds them, and by `websnob new`.

use std::path::{Path, PathBuf};

/// The template's crates, in the workspace root.
pub const CRATES: &[&str] = &["demo", "demo_models"];

/// Files and folders that belong to one app's checkout or deployment, so they are never copied.
const SKIPPED: &[&str] = &[
    "MASTER_KEY",
    "secrets.encrypted",
    "target",
    ".DS_Store",
    ".terraform",
    "terraform.tfvars",
    ".terraform.tfstate.lock.info",
];

/// Whether a file or folder of this name stays out of new apps.
pub fn is_skipped(file_name: &str) -> bool {
    SKIPPED.contains(&file_name) || file_name.starts_with("terraform.tfstate")
}

/// The template's files under the workspace `root`, relative to it and sorted, like `demo/src/main.rs`.
pub fn list(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for krate in CRATES {
        _walk(root, Path::new(krate), &mut files)?;
    }
    Ok(files)
}

fn _walk(root: &Path, relative: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries =
        std::fs::read_dir(root.join(relative))?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name();
        if is_skipped(&name.to_string_lossy()) {
            continue;
        }
        let path = relative.join(&name);
        if entry.file_type()?.is_dir() {
            _walk(root, &path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

/// `path` with `/` between its parts on every platform, as the embedded template names its files.
pub fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
