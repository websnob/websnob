//! Encrypted configuration for websnob applications.
//!
//! Settings are TOML. Top-level keys are the base values; an `[<environment>]` table
//! overrides them for one environment:
//!
//! ```toml
//! DOMAIN = "localhost"
//!
//! [prod]
//! DOMAIN = "example.com"
//! ```
//!
//! The TOML only ever exists on disk encrypted, as the committed `secrets.encrypted` (edit it
//! with `websnob secrets edit`). It is decrypted at runtime
//! with a 32-byte key held outside the repository (the `MASTER_KEY` environment variable,
//! or a `MASTER_KEY` file in the repo root).
//!
//! Rust callers read settings through [`get`], never through the process environment:
//! `std::env::set_var` is `unsafe` on edition 2024 and unsound once threads exist, and the
//! test harness is heavily threaded. Shell callers get their variables from the
//! `websnob_cli` binary instead. [`get`] does still consult the real environment first,
//! so a Codespaces secret or a one-off `DATABASE_URL=... cargo run` keeps winning over the file.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{LazyLock, OnceLock};

pub mod config;
pub mod crypto;
pub mod new_app;
pub mod project;
pub mod server;
pub mod template_files;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// The environment whose overrides apply. `Dev` is the base file with no section applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Env {
    Dev,
    Test,
    Prod,
    Staging,
}

impl Env {
    pub fn as_str(&self) -> &'static str {
        match self {
            Env::Dev => "dev",
            Env::Test => "test",
            Env::Prod => "prod",
            Env::Staging => "staging",
        }
    }

    /// Read from `WEBSNOB_ENV`, defaulting to `Dev`. The server must set `WEBSNOB_ENV`
    /// explicitly in `compose.yml`.
    fn from_environment() -> Env {
        match std::env::var("WEBSNOB_ENV") {
            Ok(value) => value
                .parse()
                .unwrap_or_else(|e| panic!("WEBSNOB_ENV is invalid: {e}")),
            Err(_) => Env::Dev,
        }
    }
}

impl FromStr for Env {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dev" => Ok(Env::Dev),
            "test" => Ok(Env::Test),
            "prod" => Ok(Env::Prod),
            "staging" => Ok(Env::Staging),
            other => Err(format!(
                "unknown environment `{other}` (expected dev, test, prod or staging)"
            )),
        }
    }
}

impl fmt::Display for Env {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// ── The process-wide environment ──────────────────────────────────────────

static ENV: OnceLock<Env> = OnceLock::new();

/// The environment this process resolves settings for. Fixed on first use.
pub fn env() -> Env {
    *ENV.get_or_init(Env::from_environment)
}

/// Pin the environment, ignoring `WEBSNOB_ENV`. The test harness calls this so that no test
/// run can be pointed at a deployed database by a stray environment variable.
///
/// Must be called before the first [`env`] or [`get`]; calling it afterwards with a different
/// environment panics rather than silently resolving some settings against each.
pub fn set_env(new: Env) {
    if ENV.set(new).is_err() {
        let existing = *ENV.get().expect("`set` only fails once a value is stored");
        assert_eq!(
            existing, new,
            "the secrets environment was already fixed to `{existing}` and cannot be changed to `{new}`"
        );
    }
}

// ── Reading settings ──────────────────────────────────────────────────────

static SECRETS: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
    load(env()).unwrap_or_else(|e| {
        panic!(
            "failed to load secrets for the `{}` environment: {e}",
            env()
        )
    })
});

/// The value of `key` for the current environment. Panics when it is not set — settings are
/// required configuration, and failing at the first read beats failing later on a null.
pub fn get(key: &str) -> String {
    try_get(key).unwrap_or_else(|| {
        panic!(
            "{key} must be set in secrets.encrypted (environment `{}`)",
            env()
        )
    })
}

/// A real environment variable wins over the file, so a Codespaces secret or a one-off
/// `DATABASE_URL=... cargo run` still takes effect — except under [`Env::Test`], where the
/// file is authoritative. Otherwise a stray `WEBSNOB_ENV=prod` export followed by
/// `cargo test` would silently run the suite, which truncates tables, against production.
pub fn try_get(key: &str) -> Option<String> {
    if env() != Env::Test
        && let Ok(value) = std::env::var(key)
    {
        return Some(value);
    }

    SECRETS.get(key).cloned()
}

/// Decrypt the secrets file and resolve it for `env`. Independent of the process-wide
/// environment, so the binary can print any environment's settings.
pub fn load(env: Env) -> Result<BTreeMap<String, String>> {
    let path = secrets_file()?;
    let encrypted = std::fs::read_to_string(&path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    resolve(&crypto::decrypt(&encrypted, &master_key()?)?, env)
}

/// Like [`load`], but with explicit paths (used by the CLI's `--secrets-file` / `--master-key-file`
/// flags).
pub fn load_from(
    env: Env,
    secrets_path: &Path,
    key_path: &Path,
) -> Result<BTreeMap<String, String>> {
    let encrypted = std::fs::read_to_string(secrets_path)
        .map_err(|e| format!("could not read {}: {e}", secrets_path.display()))?;
    let key = read_master_key(key_path)?;
    resolve(&crypto::decrypt(&encrypted, &key)?, env)
}

/// Merge the base keys with `env`'s overrides.
pub fn resolve(plaintext: &str, env: Env) -> Result<BTreeMap<String, String>> {
    let table: toml::Table = plaintext
        .parse()
        .map_err(|e| format!("secrets are not valid TOML: {e}"))?;
    let mut resolved = BTreeMap::new();

    for (key, value) in &table {
        match value {
            // Tables are environment sections, not settings. Reject unknown ones rather than
            // ignoring them, so a typo'd `[prd]` is a loud error instead of silently-missing
            // production overrides.
            toml::Value::Table(_) => {
                key.parse::<Env>()
                    .map_err(|e| format!("secrets have a `[{key}]` section but {e}"))?;
            }
            toml::Value::String(string) => {
                resolved.insert(key.clone(), string.clone());
            }
            other => {
                return Err(format!(
                    "secrets: `{key}` must be a string, got {}",
                    other.type_str()
                )
                .into());
            }
        }
    }

    if let Some(toml::Value::Table(section)) = table.get(env.as_str()) {
        for (key, value) in section {
            let string = value
                .as_str()
                .ok_or_else(|| format!("secrets: `{key}` in `[{env}]` must be a string"))?;
            resolved.insert(key.clone(), string.to_string());
        }
    }

    Ok(resolved)
}

// ── Locating the key and the encrypted file ───────────────────────────────

/// The 32-byte master key. Checks the `MASTER_KEY` environment variable first (for
/// Codespaces), then falls back to reading the `MASTER_KEY` file.
pub fn master_key() -> Result<[u8; 32]> {
    let raw = match std::env::var("MASTER_KEY") {
        Ok(val) => val,
        Err(_) => {
            let path = master_key_file()?;
            std::fs::read_to_string(&path)
                .map_err(|e| format!("could not read {}: {e}", path.display()))?
        }
    };
    parse_master_key(&raw)
}

/// Path to the `MASTER_KEY` file, found by searching upward from the cwd.
pub fn master_key_file() -> Result<PathBuf> {
    find_upwards("MASTER_KEY").ok_or_else(|| {
        "no MASTER_KEY file found — for the demo, run `websnob --project demo secrets init`".into()
    })
}

/// Parse a 32-byte key from the given file.
pub fn read_master_key(path: &Path) -> Result<[u8; 32]> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    parse_master_key(&raw)
}

fn parse_master_key(raw: &str) -> Result<[u8; 32]> {
    let raw = raw.trim();
    if raw.len() != 64 {
        return Err(format!(
            "the master key must be 64 hex characters, got {}",
            raw.len()
        )
        .into());
    }
    let bytes = hex::decode(raw).map_err(|e| format!("the master key must be hex: {e}"))?;
    Ok(bytes
        .try_into()
        .expect("64 hex characters decode to 32 bytes"))
}

/// The nearest `secrets.encrypted`, searching upward from the cwd.
pub fn secrets_file() -> Result<PathBuf> {
    find_upwards("secrets.encrypted")
        .ok_or_else(|| "no secrets.encrypted found — run `websnob secrets edit`".into())
}

/// Search the current directory and its ancestors, checking each for `name` directly and then
/// inside the workspace's `default-members`. The direct arm finds the file when running from
/// the app crate (where `cargo test` runs) and on the server, where it is mounted next to the
/// binary; the default-members arm covers running from the workspace root.
fn find_upwards(name: &str) -> Option<PathBuf> {
    // `cargo run` and `cargo test` set CARGO_MANIFEST_DIR, so each app finds its own files even from the workspace root.
    let start = match std::env::var_os("CARGO_MANIFEST_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir().ok()?,
    };
    start
        .ancestors()
        .flat_map(|dir| {
            std::iter::once(dir.join(name)).chain(
                project::default_members(dir)
                    .into_iter()
                    .map(move |member| dir.join(member).join(name)),
            )
        })
        .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRETS: &str = r#"
        DOMAIN = "localhost"
        DATABASE_URL = "postgres://127.0.0.1/websnob_dev"
        RESEND_API_KEY = "re_dev"

        [test]
        DATABASE_URL = "postgres:///websnob_test?host=/tmp"

        [prod]
        DATABASE_URL = "postgres://prod/demo_prod"
        DOMAIN = "demo.example.com"
    "#;

    #[test]
    fn dev_is_the_base_file_with_no_overrides() {
        let resolved = resolve(SECRETS, Env::Dev).unwrap();
        assert_eq!(resolved["DOMAIN"], "localhost");
        assert_eq!(resolved["DATABASE_URL"], "postgres://127.0.0.1/websnob_dev");
    }

    #[test]
    fn a_section_overrides_the_base() {
        let resolved = resolve(SECRETS, Env::Prod).unwrap();
        assert_eq!(resolved["DOMAIN"], "demo.example.com");
        assert_eq!(resolved["DATABASE_URL"], "postgres://prod/demo_prod");
    }

    #[test]
    fn base_keys_survive_when_a_section_omits_them() {
        let resolved = resolve(SECRETS, Env::Test).unwrap();
        assert_eq!(
            resolved["DATABASE_URL"],
            "postgres:///websnob_test?host=/tmp"
        );
        assert_eq!(
            resolved["RESEND_API_KEY"], "re_dev",
            "unrelated base keys must still be present"
        );
        assert_eq!(resolved["DOMAIN"], "localhost");
    }

    #[test]
    fn sections_are_not_themselves_settings() {
        let resolved = resolve(SECRETS, Env::Dev).unwrap();
        assert!(
            !resolved.contains_key("test"),
            "`[test]` leaked into the resolved settings"
        );
        assert!(!resolved.contains_key("prod"));
    }

    #[test]
    fn a_misspelled_section_is_an_error() {
        let error = resolve("[prd]\nDOMAIN = \"x\"", Env::Prod)
            .unwrap_err()
            .to_string();
        assert!(error.contains("`[prd]`"), "unexpected error: {error}");
        assert!(
            error.contains("unknown environment"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn a_non_string_setting_is_an_error() {
        let error = resolve("PORT = 3000", Env::Dev).unwrap_err().to_string();
        assert!(
            error.contains("must be a string"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn environments_round_trip_through_their_names() {
        for env in [Env::Dev, Env::Test, Env::Prod, Env::Staging] {
            assert_eq!(env.as_str().parse::<Env>().unwrap(), env);
        }
        assert!("nope".parse::<Env>().is_err());
    }
}
