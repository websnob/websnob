//! Per-app CLI settings, read from `websnob.toml` in the app crate's directory.

use std::path::Path;

use serde::Deserialize;

use crate::Result;

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub build: BuildConfig,
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// SSH login user on the app's servers.
    pub user: Option<String>,
    /// Private key for SSH; without one, ssh's own config decides.
    pub ssh_key: Option<String>,
    /// Whether the app has a staging server next to prod (`deploy` targets it, `promote` copies it to prod).
    pub staging: bool,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct BuildConfig {
    /// Rust target triple of the release binary that is shipped to the servers.
    pub target: String,
}

impl Default for BuildConfig {
    fn default() -> Self {
        BuildConfig {
            target: "x86_64-unknown-linux-musl".into(),
        }
    }
}

impl Config {
    pub const FILE_NAME: &str = "websnob.toml";

    /// The `websnob.toml` in `dir`, or the defaults when there is none.
    pub fn load(dir: &Path) -> Result<Config> {
        let path = dir.join(Self::FILE_NAME);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()).into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(format!("could not read {}: {e}", path.display()).into()),
        }
    }

    pub fn parse(text: &str) -> Result<Config> {
        Ok(toml::from_str(text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_file_is_all_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.build.target, "x86_64-unknown-linux-musl");
        assert!(!config.server.staging, "staging is opt-in");
        assert_eq!(config.server.user, None);
    }

    #[test]
    fn reads_every_setting() {
        let config = Config::parse(
            r#"
            [server]
            user = "deploy"
            ssh_key = "~/.ssh/id_demo"
            staging = true

            [build]
            target = "aarch64-unknown-linux-musl"
            "#,
        )
        .unwrap();

        assert_eq!(
            config,
            Config {
                server: ServerConfig {
                    user: Some("deploy".into()),
                    ssh_key: Some("~/.ssh/id_demo".into()),
                    staging: true,
                },
                build: BuildConfig {
                    target: "aarch64-unknown-linux-musl".into(),
                },
            }
        );
    }

    #[test]
    fn a_partial_section_keeps_the_other_defaults() {
        let config = Config::parse("[server]\nstaging = true\n").unwrap();
        assert!(config.server.staging);
        assert_eq!(config.server.user, None);
        assert_eq!(config.build, BuildConfig::default());
    }

    #[test]
    fn a_misspelled_key_is_an_error() {
        let error = Config::parse("[server]\nstagign = true\n")
            .unwrap_err()
            .to_string();
        assert!(error.contains("stagign"), "unexpected error: {error}");
    }

    #[test]
    fn a_misspelled_section_is_an_error() {
        let error = Config::parse("[sever]\nuser = \"x\"\n")
            .unwrap_err()
            .to_string();
        assert!(error.contains("sever"), "unexpected error: {error}");
    }

    #[test]
    fn load_without_a_file_is_all_defaults() {
        let dir =
            std::env::temp_dir().join(format!("websnob_config_missing_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Config::load(&dir).unwrap(), Config::default());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn load_names_the_file_in_parse_errors() {
        let dir =
            std::env::temp_dir().join(format!("websnob_config_invalid_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(Config::FILE_NAME), "[server]\nstaging = \"yes\"\n").unwrap();
        let error = Config::load(&dir).unwrap_err().to_string();
        assert!(error.contains("websnob.toml"), "unexpected error: {error}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
