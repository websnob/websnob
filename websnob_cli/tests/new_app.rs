//! Checks that `websnob new` makes an app that compiles and passes its own tests, from its embedded template, in a scratch workspace.
//! The first run compiles every dependency into target/tmp/new_app/target (minutes); later runs take seconds.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The crates a new app needs from the workspace; not the template, so `websnob new` uses the one built into it.
const CRATES: &[&str] = &[
    "websnob",
    "websnob_macros",
    "websnob_build",
    "websnob_cli",
    "pagesnob",
];

/// Distinct from any real app, so its `<name>_test` database is never someone's.
const NAME: &str = "new_app_check";

#[test]
fn a_new_app_compiles_and_passes_its_tests() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // Inside target/, so git still finds the repository and build.rs gets a real commit hash.
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("new_app");
    let workspace = scratch.join("workspace");
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace).unwrap();
    }
    std::fs::create_dir_all(&workspace).unwrap();
    for name in CRATES {
        _copy_dir(&source.join(name), &workspace.join(name));
    }
    std::fs::copy(source.join("Cargo.lock"), workspace.join("Cargo.lock")).unwrap();
    let members = CRATES
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        workspace.join("Cargo.toml"),
        format!("[workspace]\nmembers = [{members}]\nresolver = \"3\"\n"),
    )
    .unwrap();

    let source = websnob_cli::new_app::create(&workspace, NAME).unwrap();
    assert_eq!(source, websnob_cli::new_app::TemplateSource::Embedded);

    _assert_no_template_name_left(&workspace.join(NAME));
    _assert_no_template_name_left(&workspace.join(format!("{NAME}_models")));
    // Kept outside the copy, which is replaced every run, so dependencies compile only once.
    let target = scratch.join("target");
    _cargo(&workspace, &target, &["test", "-p", NAME]);
    _cargo(
        &workspace,
        &target,
        &["check", "--release", "--bins", "-p", NAME],
    );

    std::fs::remove_dir_all(&workspace).unwrap();
}

fn _copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some("target" | "MASTER_KEY" | ".terraform" | ".DS_Store")
        ) {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            _copy_dir(&entry.path(), &to.join(&name));
        } else {
            std::fs::copy(entry.path(), to.join(&name)).unwrap();
        }
    }
}

fn _assert_no_template_name_left(dir: &Path) {
    for path in _files(dir) {
        let relative = path.strip_prefix(dir).unwrap().display().to_string();
        assert!(
            !relative.to_lowercase().contains("demo"),
            "{relative} is still named after the template"
        );
        if let Ok(text) = std::fs::read_to_string(&path) {
            assert!(
                !text.to_lowercase().contains("demo"),
                "{relative} still mentions the template"
            );
        }
    }
}

fn _files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(_files(&path))
        } else {
            files.push(path)
        }
    }
    files
}

fn _cargo(workspace: &Path, target: &Path, args: &[&str]) {
    let mut command = Command::new(env!("CARGO"));
    command
        .args(args)
        .current_dir(workspace)
        .env("CARGO_TARGET_DIR", target);
    // What this test's own cargo run set would otherwise leak into the app's build and tests.
    for (key, _) in std::env::vars() {
        if key.starts_with("CARGO_") && key != "CARGO_HOME" || key == "PAGESNOB_ENCODING" {
            command.env_remove(key);
        }
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "`cargo {}` failed in {}:\n{}\n{}",
        args.join(" "),
        workspace.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
