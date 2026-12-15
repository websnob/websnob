//! Which app in the Cargo workspace a command acts on.
//!
//! A websnob workspace holds the framework crates next to one or more apps. Commands pick
//! the app with `--project <name>`; without it, the workspace's `default-members` decides,
//! so the same entry that makes `cargo run` start the app also points the CLI at it.

use std::path::{Path, PathBuf};

use crate::Result;
use crate::config::Config;
use crate::server::ServerEnv;

pub struct Project {
    /// The crate name, e.g. `blog`. Also names the release binary and the containers.
    pub name: String,
    /// The crate directory, e.g. `<workspace>/blog`.
    pub dir: PathBuf,
    pub workspace_root: PathBuf,
    /// The app's `websnob.toml`, or the defaults when it has none.
    pub config: Config,
}

impl Project {
    /// Resolve `name` (or the workspace's single default member) from the cwd.
    pub fn find(name: Option<&str>) -> Result<Project> {
        let workspace_root = workspace_root()?;

        let member = match name {
            Some(name) => name.to_string(),
            None => {
                match default_members(&workspace_root).as_slice() {
                    [member] => member.clone(),
                    [] => return Err(
                        "no --project given and the workspace Cargo.toml has no default-members"
                            .into(),
                    ),
                    many => {
                        return Err(format!(
                        "no --project given and the workspace has several default-members ({}) — pick one with --project",
                        many.join(", ")
                    )
                    .into());
                    }
                }
            }
        };

        let dir = workspace_root.join(&member);
        if !dir.join("Cargo.toml").is_file() {
            return Err(format!(
                "project `{member}` not found: {} has no Cargo.toml",
                dir.display()
            )
            .into());
        }
        let name = dir
            .file_name()
            .ok_or_else(|| format!("invalid project path `{member}`"))?
            .to_string_lossy()
            .into_owned();

        let config = Config::load(&dir)?;
        Ok(Project {
            name,
            dir,
            workspace_root,
            config,
        })
    }

    /// The servers this app has: prod, plus staging when `[server] staging = true`.
    pub fn server_envs(&self) -> &'static [ServerEnv] {
        if self.config.server.staging {
            ServerEnv::ALL
        } else {
            &[ServerEnv::Prod]
        }
    }

    /// Where `deploy` goes: staging when the app has one, otherwise straight to prod.
    pub fn deploy_env(&self) -> ServerEnv {
        if self.config.server.staging {
            ServerEnv::Staging
        } else {
            ServerEnv::Prod
        }
    }

    /// `env`, or an error when this app has no such server.
    pub fn check_env(&self, env: ServerEnv) -> Result<ServerEnv> {
        if !self.server_envs().contains(&env) {
            return Err(format!(
                "{} has no {env} environment (set `staging = true` under [server] in {} to add one)",
                self.name,
                self.dir.join(Config::FILE_NAME).display()
            )
            .into());
        }
        Ok(env)
    }

    /// The release build of `bin` for the servers, from `[build] target`.
    pub fn release_binary(&self, bin: &str) -> PathBuf {
        self.workspace_root
            .join("target")
            .join(&self.config.build.target)
            .join("release")
            .join(bin)
    }

    /// The app's own static files, served before websnob's.
    pub fn static_dir(&self) -> PathBuf {
        self.dir.join("static")
    }

    /// websnob's static files (`websnob.js`, ...), wherever cargo has the `websnob` crate: a workspace member or a dependency.
    pub fn websnob_static_dir(&self) -> Result<PathBuf> {
        let output = std::process::Command::new("cargo")
            .args(["metadata", "--format-version", "1"])
            .current_dir(&self.workspace_root)
            .output()
            .map_err(|e| format!("could not run cargo metadata: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "cargo metadata failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )
            .into());
        }
        websnob_static_dir_in(&String::from_utf8_lossy(&output.stdout))
    }

    pub fn migrations_dir(&self) -> PathBuf {
        self.dir.join("migrations")
    }

    /// Whether the app has any dbmate migration (`migrations/*.sql`); without one, deploys skip migrating.
    pub fn has_migrations(&self) -> Result<bool> {
        let dir = self.migrations_dir();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("could not read {}: {e}", dir.display()).into()),
        };
        for entry in entries {
            if entry?.path().extension().is_some_and(|ext| ext == "sql") {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn infrastructure_dir(&self) -> PathBuf {
        self.dir.join("infrastructure")
    }

    /// The dbmate schema dump, kept in the app's models crate.
    pub fn schema_file(&self) -> PathBuf {
        self.workspace_root
            .join(format!("{}_models/src/schema.sql", self.name))
    }

    pub fn secrets_file(&self) -> Result<PathBuf> {
        self.find_upwards("secrets.encrypted")
            .ok_or_else(|| "no secrets.encrypted found — run `websnob secrets edit`".into())
    }

    pub fn master_key_file(&self) -> Result<PathBuf> {
        self.find_upwards("MASTER_KEY").ok_or_else(|| {
            "no MASTER_KEY file found — for the demo, run `websnob --project demo secrets init`"
                .into()
        })
    }

    /// `name` in the project dir or one of its ancestors (`MASTER_KEY` lives at the root).
    fn find_upwards(&self, name: &str) -> Option<PathBuf> {
        self.dir
            .ancestors()
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
    }
}

/// The Cargo workspace the cwd is in.
pub fn workspace_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir().map_err(|e| format!("could not get cwd: {e}"))?;
    Ok(cwd
        .ancestors()
        .find(|dir| is_workspace(dir))
        .ok_or("could not find a Cargo workspace (a Cargo.toml with [workspace])")?
        .to_path_buf())
}

/// The `static` folder next to the `websnob` package's Cargo.toml in `cargo metadata` output.
fn websnob_static_dir_in(metadata: &str) -> Result<PathBuf> {
    #[derive(serde::Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }
    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
        manifest_path: PathBuf,
    }

    let metadata: Metadata = serde_json::from_str(metadata)
        .map_err(|e| format!("could not parse cargo metadata: {e}"))?;
    let package = metadata
        .packages
        .into_iter()
        .find(|package| package.name == "websnob")
        .ok_or("the workspace does not depend on the websnob crate")?;
    let dir = package
        .manifest_path
        .parent()
        .ok_or("websnob's manifest path has no parent")?
        .join("static");
    if !dir.is_dir() {
        return Err(format!(
            "websnob's static files are missing: {} is not a directory",
            dir.display()
        )
        .into());
    }
    Ok(dir)
}

fn is_workspace(dir: &Path) -> bool {
    read_manifest(dir).is_some_and(|manifest| manifest.contains_key("workspace"))
}

/// The `[workspace] default-members` of the Cargo.toml in `dir`, or empty if there is none.
pub fn default_members(dir: &Path) -> Vec<String> {
    read_manifest(dir)
        .and_then(|manifest| {
            manifest
                .get("workspace")?
                .get("default-members")?
                .as_array()
                .map(|members| {
                    members
                        .iter()
                        .filter_map(|m| m.as_str().map(str::to_string))
                        .collect()
                })
        })
        .unwrap_or_default()
}

fn read_manifest(dir: &Path) -> Option<toml::Table> {
    std::fs::read_to_string(dir.join("Cargo.toml"))
        .ok()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(test: &str, manifest: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("websnob_project_{test}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), manifest).unwrap();
        dir
    }

    fn project(staging: bool) -> Project {
        let mut config = Config::default();
        config.server.staging = staging;
        Project {
            name: "demo".into(),
            dir: "/w/demo".into(),
            workspace_root: "/w".into(),
            config,
        }
    }

    #[test]
    fn without_staging_there_is_only_prod() {
        let project = project(false);
        assert_eq!(project.server_envs(), [ServerEnv::Prod]);
        assert_eq!(project.deploy_env(), ServerEnv::Prod);
        assert_eq!(project.check_env(ServerEnv::Prod).unwrap(), ServerEnv::Prod);
        let error = project
            .check_env(ServerEnv::Staging)
            .unwrap_err()
            .to_string();
        assert!(error.contains("demo has no staging environment"), "{error}");
        assert!(error.contains("/w/demo/websnob.toml"), "{error}");
    }

    #[test]
    fn with_staging_deploy_goes_to_staging() {
        let project = project(true);
        assert_eq!(project.server_envs(), [ServerEnv::Prod, ServerEnv::Staging]);
        assert_eq!(project.deploy_env(), ServerEnv::Staging);
        assert!(project.check_env(ServerEnv::Staging).is_ok());
        assert!(project.check_env(ServerEnv::Prod).is_ok());
    }

    #[test]
    fn only_sql_files_count_as_migrations() {
        let dir = std::env::temp_dir().join(format!("websnob_migrations_{}", std::process::id()));
        let mut project = project(false);
        project.dir = dir.clone();
        assert!(!project.has_migrations().unwrap(), "no migrations folder");

        std::fs::create_dir_all(dir.join("migrations")).unwrap();
        std::fs::write(dir.join("migrations/.gitkeep"), "").unwrap();
        assert!(
            !project.has_migrations().unwrap(),
            "a folder without .sql files"
        );

        std::fs::write(dir.join("migrations/20260101000000_create_things.sql"), "").unwrap();
        assert!(project.has_migrations().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn build_paths_follow_the_config() {
        let mut project = project(false);
        assert_eq!(
            project.release_binary("demo"),
            PathBuf::from("/w/target/x86_64-unknown-linux-musl/release/demo")
        );
        assert_eq!(project.static_dir(), PathBuf::from("/w/demo/static"));
        project.config.build.target = "aarch64-unknown-linux-musl".into();
        assert_eq!(
            project.release_binary("demo"),
            PathBuf::from("/w/target/aarch64-unknown-linux-musl/release/demo")
        );
    }

    #[test]
    fn finds_websnobs_static_files_from_cargo_metadata() {
        let dir = std::env::temp_dir().join(format!("websnob_metadata_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("websnob/static")).unwrap();
        let metadata = format!(
            r#"{{"packages": [{{"name": "demo", "manifest_path": "/w/demo/Cargo.toml"}}, {{"name": "websnob", "manifest_path": "{}/websnob/Cargo.toml"}}]}}"#,
            dir.display()
        );
        assert_eq!(
            websnob_static_dir_in(&metadata).unwrap(),
            dir.join("websnob/static")
        );

        std::fs::remove_dir_all(dir.join("websnob/static")).unwrap();
        let error = websnob_static_dir_in(&metadata).unwrap_err().to_string();
        assert!(error.contains("static files are missing"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();

        let error = websnob_static_dir_in(r#"{"packages": []}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("does not depend on the websnob crate"),
            "{error}"
        );
    }

    #[test]
    fn reads_default_members() {
        let dir = workspace(
            "reads",
            "[workspace]\nmembers = [\"a\", \"b\"]\ndefault-members = [\"a\"]\n",
        );
        assert_eq!(default_members(&dir), vec!["a".to_string()]);
        assert!(is_workspace(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_default_members_is_empty() {
        let dir = workspace("empty", "[workspace]\nmembers = [\"a\"]\n");
        assert!(default_members(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_package_manifest_is_not_a_workspace() {
        let dir = workspace("package", "[package]\nname = \"a\"\n");
        assert!(!is_workspace(&dir));
        assert!(default_members(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
