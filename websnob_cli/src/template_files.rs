//! Which files of the template a new app gets: shared by build.rs, which embeds them, and by `websnob new`.

use std::path::{Path, PathBuf};

/// The template's crates, in the workspace root.
pub const CRATES: &[&str] = &["demo", "demo_models"];

/// Where a packaged websnob_cli carries its copy of the template, since cargo packages nothing outside the crate.
pub const PACKAGED_DIR: &str = "template";

/// What that copy calls each crate's Cargo.toml: cargo leaves any folder with a Cargo.toml out of a package.
pub const PACKAGED_MANIFEST: &str = "Cargo.toml.template";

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

/// The path a file of the packaged copy has in the template: its manifests are `Cargo.toml` again.
pub fn unpackaged(path: &Path) -> PathBuf {
    match path.file_name() {
        Some(name) if name == PACKAGED_MANIFEST => path.with_file_name("Cargo.toml"),
        _ => path.to_path_buf(),
    }
}

/// `path` with `/` between its parts on every platform, as the embedded template names its files.
pub fn slash_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpackaged_names_the_manifests_cargo_toml_again() {
        assert_eq!(
            unpackaged(Path::new("demo/Cargo.toml.template")),
            Path::new("demo/Cargo.toml")
        );
        assert_eq!(
            unpackaged(Path::new("demo/src/main.rs")),
            Path::new("demo/src/main.rs")
        );
    }
}
