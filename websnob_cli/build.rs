//! Embeds the workspace's `demo` and `demo_models` in `websnob new`, without the files `template_files` skips.

use std::path::{Path, PathBuf};

#[path = "src/template_files.rs"]
mod template_files;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/template_files.rs");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("template.rs");
    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    if std::env::var_os("CARGO_FEATURE_TEMPLATE").is_some() {
        let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
        let workspace = manifest_dir.parent().unwrap();
        if _has_template(workspace) {
            code += &_embedded_files(workspace);
        } else {
            println!(
                "cargo:warning=no demo/ and demo_models/ next to websnob_cli: `websnob new` will need them in the workspace"
            );
        }
    }
    code += "];\n";
    std::fs::write(out, code).unwrap();
}

fn _has_template(workspace: &Path) -> bool {
    template_files::CRATES
        .iter()
        .all(|krate| workspace.join(krate).join("Cargo.toml").is_file())
}

fn _embedded_files(workspace: &Path) -> String {
    for krate in template_files::CRATES {
        println!("cargo:rerun-if-changed={}", workspace.join(krate).display());
    }
    template_files::list(workspace)
        .expect("could not read the template")
        .iter()
        .map(|file| {
            let source = workspace.join(file);
            format!(
                "    ({:?}, include_bytes!({:?})),\n",
                template_files::slash_path(file),
                source
            )
        })
        .collect()
}
