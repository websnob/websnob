//! Checks that `websnob new` outside a workspace makes an app that compiles and passes its own tests, from its embedded template.
//! The app takes the framework from crates.io, patched to this checkout's crates. The first run compiles every dependency (minutes).

use std::path::{Path, PathBuf};
use std::process::Command;

use websnob_cli::new_app::{FRAMEWORK_CRATES, TemplateSource, create_standalone};

/// Distinct from any real app, so its `<name>_test` database is never someone's.
const NAME: &str = "new_app_check";

#[test]
fn a_new_app_compiles_and_passes_its_tests() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // Inside target/, so git still finds the repository and build.rs gets a real commit hash.
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("new_app");
    let workspace = scratch.join(NAME);
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace).unwrap();
    }
    std::fs::create_dir_all(&scratch).unwrap();

    let (root, template) = create_standalone(&scratch, NAME).unwrap();
    assert_eq!(root, workspace);
    assert_eq!(template, TemplateSource::Embedded);

    _assert_no_template_name_left(&workspace.join(NAME));
    _assert_no_template_name_left(&workspace.join(format!("{NAME}_models")));
    _patch_framework(&workspace, source);
    std::fs::copy(source.join("Cargo.lock"), workspace.join("Cargo.lock")).unwrap();
    // Kept outside the app, which is replaced every run, so dependencies compile only once.
    let target = scratch.join("target");
    _cargo(&workspace, &target, &["test"]);
    _cargo(&workspace, &target, &["check", "--release", "--bins"]);

    std::fs::remove_dir_all(&workspace).unwrap();
}

/// Points the app's crates.io dependencies on the framework at the crates in `source`, which are not published yet.
fn _patch_framework(workspace: &Path, source: &Path) {
    let manifest = workspace.join("Cargo.toml");
    let mut text = std::fs::read_to_string(&manifest).unwrap();
    text += "\n[patch.crates-io]\n";
    for krate in FRAMEWORK_CRATES {
        text += &format!("{krate} = {{ path = {:?} }}\n", source.join(krate));
    }
    std::fs::write(manifest, text).unwrap();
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
