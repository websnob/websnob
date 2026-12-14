//! Helpers for a websnob app's `build.rs`, kept free of dependencies so build scripts compile fast.

use std::process::Command;

/// Sets `GIT_HASH` to the commit being built (`unknown` outside git), for `/version` and the `/static-<hash>` URLs.
pub fn git_hash() {
    let hash = _git(&["rev-parse", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=GIT_HASH={hash}");
    // Rebuilds when the checked-out commit changes, wherever the repository is.
    if let Some(git_dir) = _git(&["rev-parse", "--absolute-git-dir"]) {
        for path in ["HEAD", "refs", "packed-refs"] {
            println!("cargo:rerun-if-changed={git_dir}/{path}");
        }
    }
}

fn _git(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8(output.stdout).ok()?.trim().to_string())
}
