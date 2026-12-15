//! Embeds `demo` and `demo_models` in `websnob new`, without the files `template_files` skips: from the packaged copy if there is one, else from the workspace.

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
        let packaged = manifest_dir.join(template_files::PACKAGED_DIR);
        let workspace = manifest_dir.parent().unwrap();
        if _has_template(&packaged, template_files::PACKAGED_MANIFEST) {
            code += &_embedded_files(&packaged);
        } else if _has_template(workspace, "Cargo.toml") {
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

fn _has_template(root: &Path, manifest: &str) -> bool {
    template_files::CRATES
        .iter()
        .all(|krate| root.join(krate).join(manifest).is_file())
}

fn _embedded_files(root: &Path) -> String {
    for krate in template_files::CRATES {
        println!("cargo:rerun-if-changed={}", root.join(krate).display());
    }
    template_files::list(root)
        .expect("could not read the template")
        .iter()
        .map(|file| {
            let source = root.join(file);
            format!(
                "    ({:?}, include_bytes!({:?})),\n",
                template_files::slash_path(&template_files::unpackaged(file)),
                source
            )
        })
        .collect()
}
