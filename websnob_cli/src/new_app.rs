//! `websnob new <name>`: copies `demo` and `demo_models` to `<name>` and `<name>_models`, renamed, with fresh secrets.
//! In a workspace it adds them there; outside one it makes `<name>/` a workspace of its own around them.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use aes_gcm::aead::OsRng;
use aes_gcm::aead::rand_core::RngCore;

use crate::template_files::{self, CRATES};
use crate::{Result, crypto};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/template.rs"));
}

/// The app every new app is copied from.
pub const TEMPLATE: &str = "demo";

/// The framework's crates, which a new app depends on by path inside the framework's workspace and from crates.io elsewhere.
pub const FRAMEWORK_CRATES: &[&str] = &["websnob", "websnob_build", "websnob_cli", "pagesnob"];

/// What the workspace a new app outside one gets keeps out of git.
const STANDALONE_GITIGNORE: &str = "/target
.DS_Store
# The key for the committed secrets.encrypted; never commit it.
MASTER_KEY
.env
*/infrastructure/terraform.tfvars
*/infrastructure/terraform.tfstate*
*/infrastructure/.terraform.tfstate.lock.info
*/infrastructure/.terraform/
";

/// Names a new app may not take: they would shadow a crate Rust or the workspace already relies on.
const RESERVED: &[&str] = &[
    "alloc",
    "core",
    "crate",
    "proc_macro",
    "self",
    "std",
    "super",
    "test",
    "websnob",
    "pagesnob",
];

/// A crate name the app, its binary, its database and its folders can all use: `[a-z][a-z0-9_]*`.
pub fn validate_name(name: &str) -> Result<()> {
    let valid = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid {
        return Err(format!(
            "invalid app name `{name}`: use lowercase letters, digits and underscores, starting with a letter"
        )
        .into());
    }
    if name.ends_with('_') || name.contains("__") {
        return Err(
            format!("invalid app name `{name}`: no trailing or doubled underscores").into(),
        );
    }
    if name == TEMPLATE || RESERVED.contains(&name) || name.ends_with("_models") {
        return Err(format!("`{name}` is reserved, pick another name").into());
    }
    Ok(())
}

/// `my_app` as people read it: `My App`.
pub fn title_case(name: &str) -> String {
    name.split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` with `demo`, `Demo` and `DEMO` replaced by `name`, its title and its upper case, in one pass.
pub fn rename(text: &str, name: &str) -> String {
    let replacements = [
        (TEMPLATE.to_string(), name.to_string()),
        (title_case(TEMPLATE), title_case(name)),
        (TEMPLATE.to_ascii_uppercase(), name.to_ascii_uppercase()),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'scan: while let Some(c) = rest.chars().next() {
        for (from, to) in &replacements {
            if let Some(after) = rest.strip_prefix(from.as_str()) {
                out.push_str(to);
                rest = after;
                continue 'scan;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// One file of the template: its path from the workspace root, like `demo/src/main.rs`, and its bytes.
pub struct TemplateFile {
    pub path: PathBuf,
    pub contents: Cow<'static, [u8]>,
}

/// Where `websnob new` found the template.
#[derive(Debug, PartialEq, Eq)]
pub enum TemplateSource {
    /// The workspace's own `demo/` and `demo_models/`, so changes to them show up without rebuilding the CLI.
    Workspace,
    /// The copy built into this binary.
    Embedded,
}

/// The workspace's `demo/` and `demo_models/` if it has them, otherwise the template built into this binary.
pub fn template(workspace_root: &Path) -> Result<(TemplateSource, Vec<TemplateFile>)> {
    let in_workspace = CRATES
        .iter()
        .all(|krate| workspace_root.join(krate).join("Cargo.toml").is_file());
    if in_workspace {
        return Ok((TemplateSource::Workspace, read_template(workspace_root)?));
    }
    if embedded::FILES.is_empty() {
        return Err(format!(
            "the template crate `{TEMPLATE}` is missing from {}, and this websnob was built without one",
            workspace_root.display()
        )
        .into());
    }
    Ok((TemplateSource::Embedded, embedded_template()))
}

/// The template's files in the workspace at `root`, without the ones a new app must not get.
pub fn read_template(root: &Path) -> Result<Vec<TemplateFile>> {
    template_files::list(root)
        .map_err(|e| format!("could not read the template in {}: {e}", root.display()))?
        .into_iter()
        .map(|path| {
            let contents = std::fs::read(root.join(&path))
                .map_err(|e| format!("could not read {}: {e}", path.display()))?;
            Ok(TemplateFile {
                path,
                contents: Cow::Owned(contents),
            })
        })
        .collect()
}

/// The template built into this binary, as build.rs found it in the workspace.
pub fn embedded_template() -> Vec<TemplateFile> {
    embedded::FILES
        .iter()
        .map(|(path, contents)| TemplateFile {
            path: PathBuf::from(path),
            contents: Cow::Borrowed(*contents),
        })
        .collect()
}

/// Writes the template's files under `root`, renaming paths and text files; binary files are written as they are.
pub fn write_renamed(files: &[TemplateFile], root: &Path, name: &str) -> Result<()> {
    for file in files {
        let target = root.join(rename(&template_files::slash_path(&file.path), name));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
        let contents = match std::str::from_utf8(&file.contents) {
            Ok(text) => Cow::Owned(rename(text, name).into_bytes()),
            Err(_) => Cow::Borrowed(file.contents.as_ref()),
        };
        std::fs::write(&target, contents)
            .map_err(|e| format!("could not write {}: {e}", target.display()))?;
    }
    Ok(())
}

/// The workspace `Cargo.toml` with `members` added to `[workspace] members`, keeping the rest of the file as it is.
pub fn add_workspace_members(manifest: &str, members: &[&str]) -> Result<String> {
    let table: toml::Table = manifest
        .parse()
        .map_err(|e| format!("Cargo.toml is not valid TOML: {e}"))?;
    let mut all: Vec<String> = table
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(|members| members.as_array())
        .ok_or("the workspace Cargo.toml has no [workspace] members")?
        .iter()
        .filter_map(|member| member.as_str().map(str::to_string))
        .collect();
    for member in members {
        if !all.iter().any(|existing| existing == member) {
            all.push(member.to_string());
        }
    }

    let start = manifest
        .lines()
        .scan(0, |offset, line| {
            let line_start = *offset;
            *offset += line.len() + 1;
            Some((line_start, line))
        })
        .find(|(_, line)| line.trim_start().starts_with("members") && line.contains('='))
        .map(|(offset, _)| offset)
        .ok_or("could not find `members = [...]` in the workspace Cargo.toml")?;
    let end = manifest[start..]
        .find(']')
        .map(|i| start + i + 1)
        .ok_or("the workspace `members` array is not closed")?;
    let quoted: Vec<String> = all.iter().map(|member| format!("{member:?}")).collect();
    let updated = format!(
        "{}members = [{}]{}",
        &manifest[..start],
        quoted.join(", "),
        &manifest[end..]
    );

    let check: toml::Table = updated
        .parse()
        .map_err(|e| format!("could not add the workspace members: {e}"))?;
    if check
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .map(Vec::len)
        != Some(all.len())
    {
        return Err("could not add the workspace members: the edited Cargo.toml lost some".into());
    }
    Ok(updated)
}

/// `manifest` with its path dependencies on the framework crates taken from crates.io at `version` instead.
pub fn published_dependencies(manifest: &str, version: &str) -> String {
    FRAMEWORK_CRATES
        .iter()
        .fold(manifest.to_string(), |text, krate| {
            text.replace(
                &format!("path = \"../{krate}\""),
                &format!("version = \"{version}\""),
            )
        })
}

/// The manifest of the workspace `websnob new` makes outside one: the app is the default member, so `cargo run` and `websnob` pick it.
pub fn standalone_manifest(name: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"{name}\", \"{name}_models\"]\ndefault-members = [\"{name}\"]\nresolver = \"3\"\n\n[profile.dev]\ndebug = \"line-tables-only\"\n"
    )
}

/// The first settings of an app: a local dev and test database, prod values to fill in, and fresh session keys.
pub fn initial_secrets(name: &str) -> String {
    let slug = name.replace('_', "-");
    let (dev_session_key, prod_session_key) = (session_key(), session_key());
    format!(
        r#"# Dev values; the [test] and [prod] sections override them. Edit with `websnob --project {name} secrets edit`.
# Encrypts the session cookie: 64 hex digits, `openssl rand -hex 32`.
SESSION_KEY = "{dev_session_key}"
DATABASE_HOST = "127.0.0.1"
DATABASE_NAME = "{name}_dev"
DATABASE_SSLMODE = "disable"
DOMAIN = "localhost"
DBMATE_MIGRATIONS_DIR = "{name}/migrations"
DBMATE_SCHEMA_FILE = "{name}_models/src/schema.sql"

[test]
DATABASE_NAME = "{name}_test"

[prod]
SESSION_KEY = "{prod_session_key}"
DATABASE_HOST = "{slug}-db-mexicocentral.postgres.database.azure.com"
DATABASE_NAME = "{name}_prod"
DATABASE_USER = "{name}"
# The postgres_password in infrastructure/terraform.tfvars.
DATABASE_PASSWORD = "CHANGE_ME"
DATABASE_SSLMODE = "require"
DOMAIN = "example.com"
"#
    )
}

fn session_key() -> String {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);
    hex::encode(key)
}

/// Writes a new random key to `path`, readable only by its owner; refuses to overwrite one.
pub fn write_master_key(path: &Path) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    OsRng.fill_bytes(&mut key);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => {
            format!("{} already exists — refusing to overwrite", path.display())
        }
        _ => format!("could not create {}: {e}", path.display()),
    })?;
    std::io::Write::write_all(&mut file, format!("{}\n", hex::encode(key)).as_bytes())?;
    Ok(key)
}

/// Writes `<app_dir>/MASTER_KEY` and a `secrets.encrypted` with [`initial_secrets`]; refuses to overwrite either.
pub fn write_initial_secrets(app_dir: &Path, name: &str) -> Result<()> {
    let secrets = app_dir.join("secrets.encrypted");
    if secrets.exists() {
        return Err(format!(
            "{} already exists — refusing to overwrite",
            secrets.display()
        )
        .into());
    }
    let key = write_master_key(&app_dir.join("MASTER_KEY"))?;
    std::fs::write(
        secrets,
        crypto::encrypt(&initial_secrets(name), &key)? + "\n",
    )?;
    Ok(())
}

/// Creates `<workspace>/<name>` and `<workspace>/<name>_models` from the demo app, with fresh secrets.
pub fn create(workspace_root: &Path, name: &str) -> Result<TemplateSource> {
    validate_name(name)?;
    let models = format!("{name}_models");
    for new in [name, models.as_str()] {
        if workspace_root.join(new).exists() {
            return Err(format!("{} already exists", workspace_root.join(new).display()).into());
        }
    }

    let manifest_path = workspace_root.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("could not read {}: {e}", manifest_path.display()))?;
    let manifest = add_workspace_members(&manifest, &[name, &models])?;

    let (source, mut files) = template(workspace_root)?;
    if !workspace_root.join("websnob").join("Cargo.toml").is_file() {
        // Framework crates and this CLI are released together, so its version is theirs.
        _use_published_framework(&mut files, env!("CARGO_PKG_VERSION"));
    }
    write_renamed(&files, workspace_root, name)?;
    write_initial_secrets(&workspace_root.join(name), name)?;
    std::fs::write(&manifest_path, manifest)?;
    Ok(source)
}

fn _use_published_framework(files: &mut [TemplateFile], version: &str) {
    for file in files
        .iter_mut()
        .filter(|file| file.path.ends_with("Cargo.toml"))
    {
        let manifest = published_dependencies(&String::from_utf8_lossy(&file.contents), version);
        file.contents = Cow::Owned(manifest.into_bytes());
    }
}

/// Makes `root` a git repository, unless it is already inside one or git is missing: the build reads the commit from it.
fn git_init(root: &Path) {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
    };
    if !git(&["rev-parse", "--is-inside-work-tree"]).is_ok_and(|out| out.status.success()) {
        let _ = git(&["init", "-q"]);
    }
}

/// Creates `<parent>/<name>` as a workspace of its own around the new app, for `websnob new` outside a workspace.
pub fn create_standalone(parent: &Path, name: &str) -> Result<(PathBuf, TemplateSource)> {
    validate_name(name)?;
    let root = parent.join(name);
    std::fs::create_dir(&root).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} already exists", root.display()),
        _ => format!("could not create {}: {e}", root.display()),
    })?;
    std::fs::write(root.join("Cargo.toml"), standalone_manifest(name))?;
    std::fs::write(root.join(".gitignore"), STANDALONE_GITIGNORE)?;
    match create(&root, name) {
        Ok(source) => {
            git_init(&root);
            Ok((root, source))
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&root);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("websnob_new_{test}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn accepts_crate_names() {
        for name in ["blog", "my_app", "app2"] {
            assert!(validate_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn refuses_names_that_cannot_be_crates_or_databases() {
        for name in [
            "", "Blog", "my-app", "2app", "_app", "app_", "my__app", "my app", "blög",
        ] {
            let error = validate_name(name).unwrap_err().to_string();
            assert!(error.contains("invalid app name"), "{name}: {error}");
        }
        for name in ["demo", "std", "websnob", "blog_models"] {
            let error = validate_name(name).unwrap_err().to_string();
            assert!(error.contains("reserved"), "{name}: {error}");
        }
    }

    #[test]
    fn title_cases_each_word() {
        assert_eq!(title_case("demo"), "Demo");
        assert_eq!(title_case("my_blog"), "My Blog");
    }

    #[test]
    fn renames_every_casing() {
        assert_eq!(
            rename("demo_models::Demo DEMO_ENV demo_prod", "my_blog"),
            "my_blog_models::My Blog MY_BLOG_ENV my_blog_prod"
        );
    }

    #[test]
    fn rename_does_not_rescan_its_own_output() {
        assert_eq!(rename("demo Demo", "demo_shop"), "demo_shop Demo Shop");
        assert_eq!(rename("Demo", "xdemo"), "Xdemo");
    }

    #[test]
    fn rename_keeps_other_text_and_unicode() {
        assert_eq!(rename("Welcome – ▾ démo", "blog"), "Welcome – ▾ démo");
    }

    #[test]
    fn copies_renamed_files_and_skips_secrets_and_state() {
        let dir = temp_dir("copy");
        let from = dir.join("demo");
        std::fs::create_dir_all(dir.join("demo_models")).unwrap();
        std::fs::create_dir_all(from.join("views/demo_pages")).unwrap();
        std::fs::create_dir_all(from.join("infrastructure/.terraform")).unwrap();
        std::fs::write(from.join("Cargo.toml"), "name = \"demo\"\n").unwrap();
        std::fs::write(from.join("views/demo_pages/index.html"), "<h1>Demo</h1>").unwrap();
        std::fs::write(
            from.join("favicon.ico"),
            [0u8, 159, 146, 150, b'd', b'e', b'm', b'o'],
        )
        .unwrap();
        for skipped in [
            "MASTER_KEY",
            "secrets.encrypted",
            ".DS_Store",
            "infrastructure/terraform.tfvars",
            "infrastructure/terraform.tfstate",
            "infrastructure/terraform.tfstate.backup",
            "infrastructure/.terraform/plugin",
        ] {
            std::fs::write(from.join(skipped), "secret").unwrap();
        }
        std::fs::write(from.join("infrastructure/.terraform.lock.hcl"), "lock").unwrap();

        let out = dir.join("out");
        write_renamed(&read_template(&dir).unwrap(), &out, "blog").unwrap();
        let to = out.join("blog");

        assert_eq!(
            std::fs::read_to_string(to.join("Cargo.toml")).unwrap(),
            "name = \"blog\"\n"
        );
        assert_eq!(
            std::fs::read_to_string(to.join("views/blog_pages/index.html")).unwrap(),
            "<h1>Blog</h1>"
        );
        assert_eq!(
            std::fs::read(to.join("favicon.ico")).unwrap(),
            [0u8, 159, 146, 150, b'd', b'e', b'm', b'o']
        );
        assert!(to.join("infrastructure/.terraform.lock.hcl").is_file());
        for skipped in [
            "MASTER_KEY",
            "secrets.encrypted",
            ".DS_Store",
            "infrastructure/terraform.tfvars",
            "infrastructure/terraform.tfstate",
            "infrastructure/terraform.tfstate.backup",
            "infrastructure/.terraform",
        ] {
            assert!(!to.join(skipped).exists(), "{skipped} was copied");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn adds_workspace_members_and_keeps_the_rest() {
        let manifest = "[workspace]\nmembers = [\"myapp\", \"demo\"]\nresolver = \"3\"\ndefault-members = [\"myapp\"]\n\n[profile.dev]\ndebug = \"line-tables-only\"\n";
        let updated = add_workspace_members(manifest, &["blog", "blog_models"]).unwrap();
        assert_eq!(
            updated,
            "[workspace]\nmembers = [\"myapp\", \"demo\", \"blog\", \"blog_models\"]\nresolver = \"3\"\ndefault-members = [\"myapp\"]\n\n[profile.dev]\ndebug = \"line-tables-only\"\n"
        );
    }

    #[test]
    fn adds_workspace_members_to_a_multiline_array() {
        let manifest = "[workspace]\nmembers = [\n    \"a\",\n    \"b\",\n]\n";
        let updated = add_workspace_members(manifest, &["blog"]).unwrap();
        assert_eq!(updated, "[workspace]\nmembers = [\"a\", \"b\", \"blog\"]\n");
    }

    #[test]
    fn adding_an_existing_member_changes_nothing() {
        let manifest = "[workspace]\nmembers = [\"blog\"]\n";
        assert_eq!(
            add_workspace_members(manifest, &["blog"]).unwrap(),
            manifest
        );
    }

    #[test]
    fn initial_secrets_resolve_per_environment() {
        let secrets = initial_secrets("my_blog");
        let database = |env| {
            let settings = crate::resolve(&secrets, env).unwrap();
            crate::database::Database::from_settings(|key| settings.get(key).cloned()).unwrap()
        };
        let dev = crate::resolve(&secrets, crate::Env::Dev).unwrap();
        assert_eq!(dev["DBMATE_SCHEMA_FILE"], "my_blog_models/src/schema.sql");
        let prod_settings = crate::resolve(&secrets, crate::Env::Prod).unwrap();
        assert_eq!(dev["SESSION_KEY"].len(), 64);
        assert_ne!(
            dev["SESSION_KEY"], prod_settings["SESSION_KEY"],
            "prod has its own session key"
        );
        assert_ne!(
            dev["SESSION_KEY"],
            crate::resolve(&initial_secrets("my_blog"), crate::Env::Dev).unwrap()["SESSION_KEY"],
            "every app gets its own"
        );
        assert_eq!(
            database(crate::Env::Dev).url(),
            "postgres://127.0.0.1/my_blog_dev?sslmode=disable"
        );
        assert_eq!(
            database(crate::Env::Test).url(),
            "postgres://127.0.0.1/my_blog_test?sslmode=disable"
        );
        let prod = database(crate::Env::Prod);
        assert_eq!(
            prod.host,
            "my-blog-db-mexicocentral.postgres.database.azure.com"
        );
        assert_eq!(prod.user.as_deref(), Some("my_blog"));
    }

    #[test]
    fn writes_a_private_master_key_once() {
        let dir = temp_dir("key");
        let path = dir.join("MASTER_KEY");
        let key = write_master_key(&path).unwrap();
        assert_eq!(crate::read_master_key(&path).unwrap(), key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let error = write_master_key(&path).unwrap_err().to_string();
        assert!(error.contains("refusing to overwrite"), "{error}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_initial_secrets_once() {
        let dir = temp_dir("init");
        write_initial_secrets(&dir, "blog").unwrap();
        let key = crate::read_master_key(&dir.join("MASTER_KEY")).unwrap();
        let secrets = std::fs::read_to_string(dir.join("secrets.encrypted")).unwrap();
        let settings =
            crate::resolve(&crypto::decrypt(&secrets, &key).unwrap(), crate::Env::Dev).unwrap();
        assert_eq!(settings["DATABASE_NAME"], "blog_dev");

        let error = write_initial_secrets(&dir, "blog").unwrap_err().to_string();
        assert!(
            error.contains("secrets.encrypted already exists"),
            "{error}"
        );
        assert_eq!(
            crate::read_master_key(&dir.join("MASTER_KEY")).unwrap(),
            key
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_an_app_from_the_template() {
        let root = temp_dir("create");
        std::fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nmembers = [\"demo\", \"demo_models\"]\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("demo/src")).unwrap();
        std::fs::create_dir_all(root.join("demo_models/src")).unwrap();
        std::fs::write(root.join("demo/Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
        std::fs::write(root.join("demo/MASTER_KEY"), "the demo's key").unwrap();
        std::fs::write(
            root.join("demo_models/Cargo.toml"),
            "[package]\nname = \"demo_models\"\n",
        )
        .unwrap();

        create(&root, "blog").unwrap();

        assert_eq!(
            std::fs::read_to_string(root.join("blog/Cargo.toml")).unwrap(),
            "[package]\nname = \"blog\"\n"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("blog_models/Cargo.toml")).unwrap(),
            "[package]\nname = \"blog_models\"\n"
        );
        let key = crate::read_master_key(&root.join("blog/MASTER_KEY")).unwrap();
        let secrets = std::fs::read_to_string(root.join("blog/secrets.encrypted")).unwrap();
        let settings =
            crate::resolve(&crypto::decrypt(&secrets, &key).unwrap(), crate::Env::Dev).unwrap();
        assert_eq!(settings["DATABASE_NAME"], "blog_dev");
        assert_eq!(
            std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
            "[workspace]\nmembers = [\"demo\", \"demo_models\", \"blog\", \"blog_models\"]\n"
        );

        let error = create(&root, "blog").unwrap_err().to_string();
        assert!(error.contains("already exists"), "{error}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn creates_an_app_from_the_embedded_template_without_a_demo_folder() {
        let root = temp_dir("embedded");
        std::fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();

        assert_eq!(create(&root, "blog").unwrap(), TemplateSource::Embedded);

        let manifest = std::fs::read_to_string(root.join("blog/Cargo.toml")).unwrap();
        assert!(manifest.contains("name = \"blog\""), "{manifest}");
        assert!(root.join("blog/src/main.rs").is_file());
        assert!(root.join("blog_models/src/schema.rs").is_file());
        let key = crate::read_master_key(&root.join("blog/MASTER_KEY")).unwrap();
        let secrets = std::fs::read_to_string(root.join("blog/secrets.encrypted")).unwrap();
        let settings =
            crate::resolve(&crypto::decrypt(&secrets, &key).unwrap(), crate::Env::Dev).unwrap();
        assert_eq!(settings["DATABASE_NAME"], "blog_dev");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn takes_the_framework_crates_from_crates_io() {
        let manifest = "websnob = { path = \"../websnob\" }\nblog_models = { path = \"../blog_models\" }\nwebsnob_build = { path = \"../websnob_build\", features = [\"x\"] }\n";
        assert_eq!(
            published_dependencies(manifest, "1.2.3"),
            "websnob = { version = \"1.2.3\" }\nblog_models = { path = \"../blog_models\" }\nwebsnob_build = { version = \"1.2.3\", features = [\"x\"] }\n"
        );
    }

    #[test]
    fn keeps_path_dependencies_in_the_framework_workspace() {
        let root = temp_dir("framework");
        std::fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n").unwrap();
        std::fs::create_dir_all(root.join("websnob")).unwrap();
        std::fs::write(
            root.join("websnob/Cargo.toml"),
            "[package]\nname = \"websnob\"\n",
        )
        .unwrap();

        create(&root, "blog").unwrap();

        let manifest = std::fs::read_to_string(root.join("blog/Cargo.toml")).unwrap();
        assert!(
            manifest.contains("websnob = { path = \"../websnob\" }"),
            "{manifest}"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn creates_a_workspace_around_an_app_made_outside_one() {
        let parent = temp_dir("standalone");

        let (root, source) = create_standalone(&parent, "blog").unwrap();

        assert_eq!(root, parent.join("blog"));
        assert_eq!(source, TemplateSource::Embedded);
        assert_eq!(
            std::fs::read_to_string(root.join("Cargo.toml")).unwrap(),
            standalone_manifest("blog")
        );
        assert!(
            std::fs::read_to_string(root.join(".gitignore"))
                .unwrap()
                .contains("MASTER_KEY")
        );
        assert!(root.join("blog/src/main.rs").is_file());
        assert!(root.join("blog/MASTER_KEY").is_file());
        assert!(root.join(".git").is_dir());
        let version = format!("version = \"{}\"", env!("CARGO_PKG_VERSION"));
        for krate in ["blog", "blog_models"] {
            let manifest = std::fs::read_to_string(root.join(krate).join("Cargo.toml")).unwrap();
            assert!(
                manifest.contains(&format!("websnob = {{ {version} }}")),
                "{manifest}"
            );
            assert!(!manifest.contains("../websnob"), "{manifest}");
        }

        let error = create_standalone(&parent, "blog").unwrap_err().to_string();
        assert!(error.contains("already exists"), "{error}");
        let error = create_standalone(&parent, "my-blog")
            .unwrap_err()
            .to_string();
        assert!(error.contains("invalid app name"), "{error}");
        assert!(!parent.join("my-blog").exists());
        std::fs::remove_dir_all(parent).unwrap();
    }

    #[test]
    fn the_embedded_template_has_no_secrets_or_state() {
        let files = embedded_template();
        assert!(!files.is_empty());
        for file in files {
            let name = file
                .path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            assert!(
                !template_files::is_skipped(&name),
                "{} is embedded",
                file.path.display()
            );
        }
    }

    #[test]
    fn the_embedded_template_is_the_workspace_demo() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let on_disk: Vec<_> = read_template(workspace)
            .unwrap()
            .into_iter()
            .map(|file| {
                (
                    template_files::slash_path(&file.path),
                    file.contents.into_owned(),
                )
            })
            .collect();
        let embedded: Vec<_> = embedded_template()
            .into_iter()
            .map(|file| {
                (
                    template_files::slash_path(&file.path),
                    file.contents.into_owned(),
                )
            })
            .collect();
        assert!(
            on_disk == embedded,
            "rebuild websnob_cli: its embedded template is out of date"
        );
    }
}
