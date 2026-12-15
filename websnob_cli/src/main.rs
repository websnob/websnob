use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Parser, Subcommand};
use websnob_cli::project::Project;
use websnob_cli::server::{APP_DIR, ServerEnv};
use websnob_cli::{Env, Result, crypto, read_master_key};

use aes_gcm::aead::OsRng;
use aes_gcm::aead::rand_core::RngCore;

#[derive(Parser)]
#[command(
    name = "websnob",
    bin_name = "websnob",
    version,
    about = "CLI tools for websnob applications"
)]
struct Cli {
    /// The app crate in the workspace to act on (default: the workspace's `default-members`)
    #[arg(long, global = true, env = "WEBSNOB_PROJECT")]
    project: Option<String>,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Build, migrate, and deploy to staging (or to prod, for apps without staging)
    Deploy,

    /// Create a new app from the demo template: in a workspace of its own, or added to the workspace you are in
    New {
        /// The new app's crate name, e.g. `blog` (lowercase letters, digits and underscores)
        name: String,
    },

    /// Dump the local dev database or a remote database to a local file
    Dump {
        /// Environment (local, prod, or staging)
        #[arg(long)]
        env: Option<String>,

        /// Dump only the schema, as plain SQL comparable with the project's schema.sql
        #[arg(long)]
        schema_only: bool,
    },

    /// Tail container logs on a remote server
    Logs {
        /// Environment (prod or staging)
        #[arg(long)]
        env: Option<ServerEnv>,

        /// Number of log lines to show
        #[arg(short, default_value = "50")]
        n: u32,
    },

    /// Promote staging to production (apps with staging only)
    Promote,

    /// Drop the local dev database schema and reload it from schema.sql
    Reset,

    /// Restart the application container on a remote server
    Restart {
        /// Environment (prod or staging)
        #[arg(long)]
        env: Option<ServerEnv>,
    },

    /// Show which migrations have been applied
    Migrations {
        /// Environment (local, prod, or staging)
        #[arg(long)]
        env: Option<String>,
    },

    /// Open a psql session on a remote database
    Psql {
        /// Environment (prod or staging)
        #[arg(long)]
        env: Option<ServerEnv>,
    },

    /// Copy a release binary to a remote server and run it in the app container
    Run {
        /// Environment (prod or staging)
        #[arg(long)]
        env: Option<ServerEnv>,

        /// Name of the binary (from target/<build.target>/release/, x86_64-unknown-linux-musl by default)
        bin: String,

        /// Arguments to pass to the binary
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },

    /// Restore a local pg_dump file to the local dev database or a remote database
    Restore {
        /// Environment (local, prod, or staging)
        #[arg(long)]
        env: Option<String>,

        /// Path to the .pgdump file
        file: PathBuf,
    },

    /// Seed the local dev database (run `reset` first for a clean slate)
    Seed,

    /// Manage encrypted secrets
    Secrets {
        /// Path to the encrypted secrets file
        #[arg(long, global = true)]
        secrets_file: Option<PathBuf>,

        /// Path to the MASTER_KEY file
        #[arg(long, global = true)]
        master_key_file: Option<PathBuf>,

        #[command(subcommand)]
        command: SecretsCmd,
    },
}

#[derive(Subcommand)]
enum SecretsCmd {
    /// Print the decrypted secrets to stdout
    Decrypt,

    /// Open the decrypted secrets in $VISUAL/$EDITOR, re-encrypt when the editor exits
    Edit,

    /// Print resolved KEY='value' lines for a given environment
    Env {
        /// The environment to resolve (dev, test, prod, staging)
        environment: String,

        /// Prefix each line with `export `
        #[arg(long)]
        export: bool,
    },

    /// Run a command with the resolved settings in its environment
    Exec {
        /// The environment to resolve (dev, test, prod, staging)
        environment: String,

        /// The command and its arguments
        #[arg(last = true, required = true)]
        cmd: Vec<String>,
    },

    /// Print the value of a single key for a given environment
    Get {
        /// The environment to resolve (dev, test, prod, staging)
        environment: String,

        /// The key to look up
        key: String,
    },

    /// Create the app's MASTER_KEY and first settings, unless it has both (for a fresh checkout of the demo)
    Init,

    /// Generate a new MASTER_KEY file (64 random hex chars)
    GenerateKey {
        /// Where to write the key (default: ./MASTER_KEY)
        #[arg(default_value = "MASTER_KEY")]
        path: PathBuf,
    },
}

struct SecretsOpts {
    project: Option<String>,
    secrets_file: Option<PathBuf>,
    master_key_file: Option<PathBuf>,
}

impl SecretsOpts {
    fn secrets_path(&self) -> Result<PathBuf> {
        match &self.secrets_file {
            Some(p) => Ok(p.clone()),
            None => Project::find(self.project.as_deref())?.secrets_file(),
        }
    }

    /// Like [`Self::secrets_path`], but falls back to a not-yet-existing file in the
    /// project dir, so `edit` can create the first `secrets.encrypted`.
    fn secrets_path_or_new(&self) -> Result<PathBuf> {
        match &self.secrets_file {
            Some(p) => Ok(p.clone()),
            None => {
                let project = Project::find(self.project.as_deref())?;
                Ok(project
                    .secrets_file()
                    .unwrap_or_else(|_| project.dir.join("secrets.encrypted")))
            }
        }
    }

    fn key_path(&self) -> Result<PathBuf> {
        match &self.master_key_file {
            Some(p) => Ok(p.clone()),
            None => Project::find(self.project.as_deref())?.master_key_file(),
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("websnob_cli: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let project = || Project::find(cli.project.as_deref());

    match cli.command {
        Cmd::Deploy => deploy(&project()?),
        Cmd::New { name } => new_app(&name),
        Cmd::Dump { env, schema_only } => dump(&project()?, env, schema_only),
        Cmd::Logs { env, n } => logs(&project()?, env, n),
        Cmd::Migrations { env } => migrations(&project()?, env),
        Cmd::Promote => promote(&project()?),
        Cmd::Restart { env } => restart(&project()?, env),
        Cmd::Psql { env } => psql(&project()?, env),
        Cmd::Run { env, bin, args } => run_bin(&project()?, env, &bin, &args),
        Cmd::Restore { env, file } => restore(&project()?, env, &file),
        Cmd::Reset => reset(&project()?),
        Cmd::Seed => seed(&project()?),
        Cmd::Secrets {
            secrets_file,
            master_key_file,
            command,
        } => {
            let opts = SecretsOpts {
                project: cli.project.clone(),
                secrets_file,
                master_key_file,
            };
            match &command {
                SecretsCmd::Decrypt => decrypt(&opts),
                SecretsCmd::Edit => edit(&opts),
                SecretsCmd::Env {
                    environment,
                    export,
                } => print_env(&opts, environment, *export),
                SecretsCmd::Exec { environment, cmd } => exec(&opts, environment, cmd),
                SecretsCmd::Get { environment, key } => get(&opts, environment, key),
                SecretsCmd::Init => init(&project()?),
                SecretsCmd::GenerateKey { path } => generate_key(path),
            }
        }
    }
}

fn decrypt(opts: &SecretsOpts) -> Result<()> {
    let secrets_path = opts.secrets_path()?;
    let encrypted = std::fs::read_to_string(&secrets_path)
        .map_err(|e| format!("could not read {}: {e}", secrets_path.display()))?;
    let key = read_master_key(&opts.key_path()?)?;
    print!("{}", crypto::decrypt(&encrypted, &key)?);
    Ok(())
}

/// Like `rails credentials:edit`: decrypt to a private temp file, open it in the user's
/// editor, and re-encrypt once the editor exits. Creates `secrets.encrypted` when there is
/// none yet. GUI editors need their wait flag, e.g. `EDITOR="code --wait"`.
fn edit(opts: &SecretsOpts) -> Result<()> {
    let secrets_path = opts.secrets_path_or_new()?;
    let key = read_master_key(&opts.key_path()?)?;
    let original = match std::fs::read_to_string(&secrets_path) {
        Ok(encrypted) => crypto::decrypt(&encrypted, &key)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("could not read {}: {e}", secrets_path.display()).into()),
    };

    let temp_path = std::env::temp_dir().join(format!("websnob-secrets-{}.toml", OsRng.next_u64()));
    let result = _edit_in(&temp_path, &original);
    let _ = std::fs::remove_file(&temp_path);
    let edited = result?;

    if edited == original {
        println!("No changes.");
        return Ok(());
    }

    let encrypted = crypto::encrypt(&edited, &key)?;
    std::fs::write(&secrets_path, format!("{encrypted}\n"))?;
    println!("Saved {}", secrets_path.display());
    Ok(())
}

/// Write `contents` to an owner-only file at `path`, open the editor on it until the result
/// is valid secrets TOML (or the user gives up), and return the edited contents.
fn _edit_in(path: &Path, contents: &str) -> Result<String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(contents.as_bytes())?;

    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".into());
    loop {
        // Through `sh` so editors with arguments (`code --wait`) work.
        let status = Command::new("sh")
            .args(["-c", &format!("{editor} \"$1\""), "sh"])
            .arg(path)
            .status()
            .map_err(|e| format!("could not run `{editor}`: {e}"))?;
        if !status.success() {
            return Err(format!("`{editor}` exited with {status} — secrets left unchanged").into());
        }

        let edited = std::fs::read_to_string(path)?;
        let Err(error) = websnob_cli::resolve(&edited, Env::Dev) else {
            return Ok(edited);
        };
        let retry = inquire::Confirm::new(&format!("{error}. Edit again?"))
            .with_default(true)
            .prompt()?;
        if !retry {
            return Err("secrets left unchanged".into());
        }
    }
}

fn print_env(opts: &SecretsOpts, environment: &str, export: bool) -> Result<()> {
    let prefix = if export { "export " } else { "" };

    for (key, value) in load_env(opts, environment)? {
        println!("{prefix}{key}={}", shell_quote(&value));
    }
    Ok(())
}

fn exec(opts: &SecretsOpts, environment: &str, cmd: &[String]) -> Result<()> {
    let settings = load_env(opts, environment)?;
    let program = cmd.first().ok_or("exec needs a command")?;

    let status = Command::new(program)
        .args(&cmd[1..])
        .envs(settings)
        .status()
        .map_err(|e| format!("could not run `{program}`: {e}"))?;

    std::process::exit(status.code().unwrap_or(1));
}

fn get(opts: &SecretsOpts, environment: &str, key: &str) -> Result<()> {
    let settings = load_env(opts, environment)?;
    match settings.get(key) {
        Some(value) => {
            print!("{value}");
            Ok(())
        }
        None => Err(format!("{key} is not set for the `{environment}` environment").into()),
    }
}

fn init(project: &Project) -> Result<()> {
    if project.dir.join("MASTER_KEY").is_file() && project.dir.join("secrets.encrypted").is_file() {
        eprintln!(
            "{} already has a MASTER_KEY and secrets.encrypted",
            project.name
        );
        return Ok(());
    }
    websnob_cli::new_app::write_initial_secrets(&project.dir, &project.name)?;
    step(&format!(
        "Created {0}/MASTER_KEY and {0}/secrets.encrypted.",
        project.name
    ));
    Ok(())
}

fn generate_key(path: &PathBuf) -> Result<()> {
    websnob_cli::new_app::write_master_key(path)?;

    eprintln!("Generated {}", path.display());
    eprintln!();
    eprintln!("IMPORTANT: Do NOT commit this file. Make sure it is in .gitignore:");
    eprintln!("  echo 'MASTER_KEY' >> .gitignore");
    Ok(())
}

/// Whether to add the app to the workspace at `root`, which `cwd` is only somewhere below: a person is asked, a script is refused.
fn confirm_parent_workspace(root: &Path, cwd: &Path, name: &str) -> Result<bool> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return Err(format!(
            "{} is inside the Cargo workspace at {}: run `websnob new` from {} to add {name} to it, or from a folder outside any workspace",
            cwd.display(),
            root.display(),
            root.display()
        )
        .into());
    }
    Ok(inquire::Confirm::new(&format!(
        "Add {name} to the Cargo workspace at {}?",
        root.display()
    ))
    .with_help_message(&format!(
        "No creates {}/{name} as a workspace of its own",
        cwd.display()
    ))
    .with_default(false)
    .prompt()?)
}

fn new_app(name: &str) -> Result<()> {
    use websnob_cli::new_app::{self, TemplateSource};
    let cwd = std::env::current_dir()?;
    let workspace = websnob_cli::project::workspace_root().ok();
    let workspace = match workspace {
        Some(root) if root != cwd && !confirm_parent_workspace(&root, &cwd, name)? => None,
        other => other,
    };
    let (root, source, standalone) = match workspace {
        Some(root) => {
            let source = new_app::create(&root, name)?;
            (root, source, false)
        }
        None => {
            let (root, source) = new_app::create_standalone(&cwd, name)?;
            (root, source, true)
        }
    };
    let source = match source {
        TemplateSource::Workspace => "the workspace's demo/",
        TemplateSource::Embedded => "the demo template built into websnob",
    };
    let at = if standalone {
        format!("{name}/{name}")
    } else {
        name.to_string()
    };
    step(&format!(
        "Created {at}/ and {at}_models/ from {source}, with a new MASTER_KEY and secrets.encrypted."
    ));
    let in_framework = root.join("websnob_cli").join("Cargo.toml").is_file();
    let websnob = if in_framework {
        format!("cargo run -q -p websnob_cli -- --project {name}")
    } else if standalone {
        "websnob".to_string()
    } else {
        format!("websnob --project {name}")
    };
    let mut steps: Vec<(String, String)> = Vec::new();
    if standalone {
        steps.push((format!("cd {name}"), String::new()));
    }
    let package = if standalone {
        String::new()
    } else {
        format!(" -p {name}")
    };
    if standalone {
        steps.push((
            "git add -A && git commit -m \"New app\"".into(),
            "the first commit, which /version reports".into(),
        ));
    }
    steps.push((
        format!("cargo run{package}"),
        format!("creates {name}_dev and serves http://localhost:3000"),
    ));
    steps.push((
        format!("{websnob} seed"),
        "user `admin`, password `password`".into(),
    ));
    steps.push((
        format!("cargo test{package}"),
        format!("creates {name}_test and runs the tests"),
    ));
    let width = steps
        .iter()
        .map(|(command, _)| command.len())
        .max()
        .unwrap_or(0);
    eprintln!();
    eprintln!("Next steps:");
    for (command, comment) in steps {
        if comment.is_empty() {
            eprintln!("  {command}");
        } else {
            eprintln!("  {command:width$}  # {comment}");
        }
    }
    eprintln!();
    if in_framework {
        eprintln!("Before the first deploy, see \"A new app\" in websnob_cli/README.md.");
    } else {
        eprintln!(
            "Before the first deploy, see \"A new app\" in https://github.com/websnob/websnob/blob/main/websnob_cli/README.md."
        );
    }
    Ok(())
}

fn load_env(opts: &SecretsOpts, environment: &str) -> Result<BTreeMap<String, String>> {
    let env: Env = environment.parse().map_err(|e| format!("{e}"))?;
    websnob_cli::load_from(env, &opts.secrets_path()?, &opts.key_path()?)
}

fn load_settings(project: &Project, env: Env) -> Result<BTreeMap<String, String>> {
    websnob_cli::load_from(env, &project.secrets_file()?, &project.master_key_file()?)
}

fn database_url(project: &Project, env: Env) -> Result<String> {
    load_settings(project, env)?
        .remove("DATABASE_URL")
        .ok_or_else(|| format!("DATABASE_URL is not set for the `{env}` environment").into())
}

fn step(label: &str) {
    eprintln!("--------------------------------------------------------------------");
    eprintln!("{label}");
}

/// The error for a command that could not be started. The PostgreSQL client tools are the ones
/// most often missing (Homebrew's libpq is keg-only, so not on PATH), so for those it says how to
/// make them available.
fn spawn_error(program: impl AsRef<OsStr>, e: std::io::Error) -> String {
    let program = program.as_ref().to_string_lossy();
    if e.kind() == std::io::ErrorKind::NotFound && POSTGRES_CLIENT_TOOLS.contains(&program.as_ref())
    {
        return format!(
            "could not find `{program}` on your PATH. websnob needs the PostgreSQL client tools \
             ({}) to be available.\n\
             \n\
             With Homebrew, install them with `brew install libpq`. It is keg-only, so add it to your PATH:\n\
             \x20 fish:     fish_add_path /opt/homebrew/opt/libpq/bin\n\
             \x20 zsh/bash: export PATH=\"/opt/homebrew/opt/libpq/bin:$PATH\"\n\
             \n\
             pg_restore must be the same version as, or newer than, the pg_dump that made the dump.",
            POSTGRES_CLIENT_TOOLS.join(", ")
        );
    }
    format!("could not run `{program}`: {e}")
}

const POSTGRES_CLIENT_TOOLS: [&str; 3] = ["psql", "pg_restore", "pg_dump"];

fn run_cmd(mut cmd: Command) -> Result<()> {
    let status = cmd
        .status()
        .map_err(|e| spawn_error(cmd.get_program(), e))?;
    if !status.success() {
        return Err(format!("{:?} exited with {status}", cmd.get_program()).into());
    }
    Ok(())
}

/// `env` if given, else the app's only server, else the user's pick of the app's servers.
fn pick_server_env(project: &Project, env: Option<ServerEnv>) -> Result<ServerEnv> {
    if let Some(env) = env {
        return project.check_env(env);
    }
    match project.server_envs() {
        [only] => Ok(*only),
        envs => Ok(inquire::Select::new("Environment:", envs.to_vec()).prompt()?),
    }
}

/// Like `pick_server_env`, but also offers `local`, returned as `None`.
fn pick_env_or_local(project: &Project, env: Option<String>) -> Result<Option<ServerEnv>> {
    let choice = match env {
        Some(s) => s,
        None => {
            let options = std::iter::once("local")
                .chain(project.server_envs().iter().rev().map(|e| e.as_str()));
            inquire::Select::new("Environment:", options.collect())
                .prompt()?
                .to_string()
        }
    };
    if choice == "local" {
        return Ok(None);
    }
    let env: ServerEnv = choice.parse()?;
    project.check_env(env).map(Some)
}

fn deploy(project: &Project) -> Result<()> {
    let app_dir = APP_DIR;
    let env = project.deploy_env();
    eprintln!("Deploying {} to: {env}", project.name);

    // The binary reports its commit (`/version`, the Sentry release), so it must be exactly that
    // commit. Untracked files count too: a new module that is referenced but not added still
    // gets compiled in.
    let changes = uncommitted_changes(&project.workspace_root)?;
    if !changes.is_empty() {
        return Err(format!(
            "refusing to deploy with uncommitted changes; commit or stash them first:\n{}",
            changes.join("\n")
        )
        .into());
    }

    // Decrypting first proves the secrets and MASTER_KEY found for this app belong together before either is uploaded.
    step("Check secrets..");
    load_settings(project, env.into())?;

    let infra_dir = project.infrastructure_dir();

    step("Build..");
    run_cmd({
        let mut cmd = Command::new("cargo");
        cmd.args([
            "build",
            "--release",
            "-p",
            &project.name,
            "--bin",
            &project.name,
        ])
        .arg("--target")
        .arg(&project.config.build.target)
        .current_dir(&project.workspace_root);
        cmd
    })?;

    step("Apply infrastructure..");
    run_cmd({
        let mut cmd = Command::new("terraform");
        cmd.arg(format!("-chdir={}", infra_dir.display()));
        cmd.arg("apply")
            .arg("-auto-approve")
            .arg(format!("-target={}", env.terraform_target()));
        cmd
    })?;

    let target = websnob_cli::server::resolve(project, env)?;

    if project.has_migrations()? {
        let database_url = database_url(project, env.into())?;
        step("Copy migrations to server..");
        let migrations_src = format!("{}/", project.migrations_dir().display());
        run_cmd(target.rsync(&migrations_src, &format!("{app_dir}/migrations/")))?;

        step("Migrate..");
        run_cmd(target.ssh_command(&format!(
            "DATABASE_URL={} dbmate --migrations-dir {app_dir}/migrations --no-dump-schema up",
            shell_quote(&database_url),
        )))?;
    } else {
        // Old migrations left on the server would make a later promote run them.
        step("No migrations to run; removing any on the server..");
        run_cmd(target.ssh_command(&format!("rm -rf {app_dir}/migrations")))?;
    }

    step("Copy secrets to server..");
    let secrets_encrypted = project.secrets_file()?;
    let master_key_path = project.master_key_file()?;
    run_cmd(target.scp(
        &secrets_encrypted.display().to_string(),
        &format!("{app_dir}/secrets.encrypted"),
    ))?;
    run_cmd(target.scp(
        &master_key_path.display().to_string(),
        &format!("{app_dir}/MASTER_KEY"),
    ))?;
    run_cmd(target.ssh_command(&format!("chmod 600 {app_dir}/MASTER_KEY")))?;

    step("Copy compose and Caddyfile..");
    let compose_src = infra_dir.join(format!("compose.{env}.yml"));
    let caddyfile_src = infra_dir.join(format!("Caddyfile.{env}"));
    run_cmd(target.scp(
        &compose_src.display().to_string(),
        &format!("{app_dir}/compose.yml"),
    ))?;
    run_cmd(target.scp(
        &caddyfile_src.display().to_string(),
        &format!("{app_dir}/Caddyfile"),
    ))?;

    // Uploaded before the restart so the new binary finds its files; the old layout is pruned after it.
    step("Copy static files..");
    let name = &project.name;
    run_cmd(target.ssh_command(&static_dirs_command(app_dir, name)))?;
    // An app without static files of its own gets an emptied folder, so files it used to have are no longer served.
    if project.static_dir().is_dir() {
        run_cmd(target.rsync(
            &format!("{}/", project.static_dir().display()),
            &format!("{app_dir}/static/{name}/"),
        ))?;
    } else {
        run_cmd(target.ssh_command(&format!("find {app_dir}/static/{name} -mindepth 1 -delete")))?;
    }
    run_cmd(target.rsync(
        &format!("{}/", project.websnob_static_dir()?.display()),
        &format!("{app_dir}/static/websnob/"),
    ))?;

    step("Copy binary to server & restart..");
    let binary_src = project.release_binary(name);
    run_cmd(target.scp(
        &binary_src.display().to_string(),
        &format!("{app_dir}/{name}.new"),
    ))?;
    run_cmd(target.ssh_command(&restart_command(app_dir, &env.container(project), name)))?;

    step("Prune old static files..");
    run_cmd(target.ssh_command(&prune_static_command(app_dir, name)))?;

    smoke_test(project, env)?;

    step("Done.");
    Ok(())
}

/// Swaps in `<name>.new` and restarts; only the Caddy reload may fail, so a failed restart stops the deploy before pruning.
fn restart_command(app_dir: &str, container: &str, name: &str) -> String {
    format!(
        "cd {app_dir} && docker compose stop {container} && mv {name}.new {name} && chmod +x {name} && docker compose up -d \
         && (docker compose exec caddy caddy reload --config /etc/caddy/Caddyfile 2>/dev/null || true)"
    )
}

/// Whether the server has any migration in `{app_dir}/migrations`; an unreachable server is an error, not "no".
fn remote_has_migrations(target: &websnob_cli::server::SshTarget, app_dir: &str) -> Result<bool> {
    let output = target
        .ssh_command(&format!(
            "if ls {app_dir}/migrations/*.sql >/dev/null 2>&1; then echo yes; else echo no; fi"
        ))
        .output()
        .map_err(|e| spawn_error("ssh", e))?;
    match String::from_utf8_lossy(&output.stdout).trim() {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(format!(
            "could not check {}'s migrations: {}",
            target.destination(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into()),
    }
}

/// Creates `static/<name>` and `static/websnob`, owned by the SSH user so rsync and tar can write them.
fn static_dirs_command(app_dir: &str, name: &str) -> String {
    let dirs = format!("{app_dir}/static {app_dir}/static/{name} {app_dir}/static/websnob");
    format!("sudo mkdir -p {dirs} && sudo chown $(id -un):$(id -gn) {dirs}")
}

/// Removes everything in `static` but the app's and websnob's folders; `static` itself stays, as the container mounts it.
fn prune_static_command(app_dir: &str, name: &str) -> String {
    format!(
        "find {app_dir}/static -mindepth 1 -maxdepth 1 ! -name {name} ! -name websnob -exec rm -rf {{}} +"
    )
}

/// The `git status --porcelain` lines for `dir`'s worktree: modified, staged and untracked files
/// (not ignored ones). Empty when the worktree is clean.
fn uncommitted_changes(dir: &Path) -> Result<Vec<String>> {
    let output = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git status failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| format!("  {line}"))
        .collect())
}

fn dump(project: &Project, env: Option<String>, schema_only: bool) -> Result<()> {
    let env = pick_env_or_local(project, env)?;
    let env_name = env.map_or("local", |e| e.as_str());

    let timestamp = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    // Schema-only uses the same pg_dump flags as dbmate, so the file diffs cleanly with schema.sql.
    let (pg_dump_args, extension) = if schema_only {
        (
            "--format=plain --encoding=UTF8 --schema-only --no-privileges --no-owner",
            "sql",
        )
    } else {
        ("--format=custom", "pgdump")
    };
    let outfile = PathBuf::from(format!(
        "/tmp/{}_{env_name}_{timestamp}.{extension}",
        project.name
    ));

    let mut cmd = match env {
        None => {
            let database_url = database_url(project, Env::Dev)?;
            eprintln!("Dumping local database..");
            let mut cmd = Command::new("pg_dump");
            cmd.args(pg_dump_args.split(' ')).arg(&database_url);
            cmd
        }
        Some(env) => {
            let target = websnob_cli::server::resolve(project, env)?;
            let database_url = database_url(project, env.into())?;
            eprintln!("Dumping {env} database via {}..", target.destination());
            target.ssh_command(&format!(
                "pg_dump {pg_dump_args} {}",
                shell_quote(&database_url)
            ))
        }
    };

    let file = std::fs::File::create(&outfile)
        .map_err(|e| format!("could not create {}: {e}", outfile.display()))?;

    let status = cmd
        .stdout(file)
        .status()
        .map_err(|e| spawn_error(cmd.get_program(), e))?;

    if !status.success() {
        let _ = std::fs::remove_file(&outfile);
        return Err(format!("pg_dump failed with {status}").into());
    }

    let size = std::fs::metadata(&outfile).map(|m| m.len()).unwrap_or(0);
    eprintln!(
        "Saved to {} ({:.1}M)",
        outfile.display(),
        size as f64 / 1_048_576.0
    );
    Ok(())
}

fn run_bin(project: &Project, env: Option<ServerEnv>, bin: &str, args: &[String]) -> Result<()> {
    let app_dir = APP_DIR;
    let env = pick_server_env(project, env)?;
    let target = websnob_cli::server::resolve(project, env)?;

    let bin_path = project.release_binary(bin);

    if !bin_path.exists() {
        return Err(format!("binary not found: {}", bin_path.display()).into());
    }

    eprintln!("Copying {bin} to server..");
    run_cmd(target.scp(
        &bin_path.display().to_string(),
        &format!("{app_dir}/{bin}.new"),
    ))?;

    let bin_args = args
        .iter()
        .map(|a| shell_quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    eprintln!("Running {bin} {bin_args} on server ({env})..");

    let remote_cmd = format!(
        "mv {app_dir}/{bin}.new {app_dir}/{bin} && chmod +x {app_dir}/{bin} && \
         cd {app_dir} && docker compose run --rm -v {app_dir}/{bin}:/app/{bin}:ro \
         {} /app/{bin} {bin_args}",
        env.container(project),
    );

    let status = Command::new("ssh")
        .arg("-tt")
        .args(target.ssh_args())
        .arg(&remote_cmd)
        .status()
        .map_err(|e| format!("could not run ssh: {e}"))?;

    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn restore(project: &Project, env: Option<String>, file: &PathBuf) -> Result<()> {
    if !file.exists() {
        return Err(format!("file not found: {}", file.display()).into());
    }

    let Some(env) = pick_env_or_local(project, env)? else {
        return restore_local(project, file);
    };

    if env == ServerEnv::Prod {
        eprintln!("WARNING: You are about to restore onto the PRODUCTION database.");
        eprintln!(
            "This will overwrite all production data. Type \"yes restore production\" to continue:"
        );
        let mut answer = String::new();
        std::io::stdin()
            .read_line(&mut answer)
            .map_err(|e| format!("could not read input: {e}"))?;
        if answer.trim() != "yes restore production" {
            return Err("aborted".into());
        }
    }

    let target = websnob_cli::server::resolve(project, env)?;
    let database_url = database_url(project, env.into())?;

    let filename = file.file_name().ok_or("invalid dump file path")?;
    let remote_dump = format!("/tmp/{}", filename.to_string_lossy());

    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    eprintln!(
        "Uploading {:.1}M to {}..",
        size as f64 / 1_048_576.0,
        target.destination()
    );
    run_cmd(target.scp(&file.display().to_string(), &remote_dump))?;

    eprintln!("Restoring into {env} database..");
    run_cmd(target.ssh_command(&format!(
        "pg_restore --clean --if-exists --no-owner --no-privileges --dbname={} {}; rm {}",
        shell_quote(&database_url),
        shell_quote(&remote_dump),
        shell_quote(&remote_dump),
    )))?;

    eprintln!("Done — {env} database restored.");
    Ok(())
}

fn restore_local(project: &Project, file: &Path) -> Result<()> {
    let database_url = local_database_url(project, "restore onto")?;

    create_database_if_missing(&database_url)?;

    step(&format!(
        "Restoring {} into local database..",
        file.display()
    ));
    run_cmd({
        let mut cmd = Command::new("pg_restore");
        cmd.args([
            "--clean",
            "--if-exists",
            "--no-owner",
            "--no-privileges",
            "--jobs=4",
        ])
        .arg(format!("--dbname={database_url}"))
        .arg(file);
        cmd
    })
    .map_err(|e| format!("{e} — the restore may be incomplete, see the errors above"))?;

    step("Done — local database restored.");
    Ok(())
}

fn promote(project: &Project) -> Result<()> {
    project.check_env(ServerEnv::Staging)?;
    let app_dir = APP_DIR;
    use websnob_cli::server::{ServerEnv, pipe_between};

    eprintln!("Promoting {} staging to: prod", project.name);

    let staging = websnob_cli::server::resolve(project, ServerEnv::Staging)?;
    let prod = websnob_cli::server::resolve(project, ServerEnv::Prod)?;
    let infra_dir = project.infrastructure_dir();
    // Staging's migrations are what its binary was built against, so they decide, not this checkout's.
    if remote_has_migrations(&staging, app_dir)? {
        let database_url = database_url(project, Env::Prod)?;

        step("Copy migrations from staging to prod..");
        pipe_between(
            &staging,
            &format!("tar cf - -C {app_dir} migrations"),
            &prod,
            &format!("rm -rf {app_dir}/migrations && tar xf - -C {app_dir}"),
        )?;

        step("Migrate..");
        run_cmd(prod.ssh_command(&format!(
            "DATABASE_URL={} dbmate --migrations-dir {app_dir}/migrations --no-dump-schema up",
            shell_quote(&database_url),
        )))?;
    } else {
        step("No migrations to run.");
    }

    step("Copy secrets from staging to prod..");
    pipe_between(
        &staging,
        &format!("tar cf - -C {app_dir} secrets.encrypted MASTER_KEY"),
        &prod,
        &format!("tar xf - -C {app_dir}"),
    )?;
    run_cmd(prod.ssh_command(&format!("chmod 600 {app_dir}/MASTER_KEY")))?;

    step("Copy compose and Caddyfile..");
    let compose_src = infra_dir.join("compose.prod.yml");
    let caddyfile_src = infra_dir.join("Caddyfile.prod");
    run_cmd(prod.scp(
        &compose_src.display().to_string(),
        &format!("{app_dir}/compose.yml"),
    ))?;
    run_cmd(prod.scp(
        &caddyfile_src.display().to_string(),
        &format!("{app_dir}/Caddyfile"),
    ))?;

    let name = &project.name;
    step("Copy static files from staging to prod..");
    run_cmd(prod.ssh_command(&static_dirs_command(app_dir, name)))?;
    pipe_between(
        &staging,
        &format!("tar cf - -C {app_dir} static/{name} static/websnob"),
        &prod,
        &format!("tar xf - -C {app_dir}"),
    )?;

    step("Copy staging binary to prod & restart..");
    let tmp = std::env::temp_dir().join("websnob_promote_binary");
    let mut fetch = Command::new("scp");
    fetch.args(staging.ssh_opts());
    fetch.arg(staging.remote_path(&format!("{app_dir}/{name}")));
    fetch.arg(tmp.display().to_string());
    run_cmd(fetch)?;

    run_cmd(prod.scp(&tmp.display().to_string(), &format!("{app_dir}/{name}.new")))?;
    let _ = std::fs::remove_file(&tmp);

    let container = ServerEnv::Prod.container(project);
    run_cmd(prod.ssh_command(&restart_command(app_dir, &container, name)))?;

    step("Prune old static files..");
    run_cmd(prod.ssh_command(&prune_static_command(app_dir, name)))?;

    smoke_test(project, ServerEnv::Prod)?;

    step("Done.");
    Ok(())
}

/// Briefly runs the project's `<name>_load_tests` crate against `env`, if the workspace has one.
/// It fails when any request fails, so a broken deploy is reported instead of ending in "Done.".
fn smoke_test(project: &Project, env: ServerEnv) -> Result<()> {
    let load_tests = format!("{}_load_tests", project.name);
    if !project
        .workspace_root
        .join(&load_tests)
        .join("Cargo.toml")
        .exists()
    {
        return Ok(());
    }

    step(&format!("Smoke test {env} with {load_tests}.."));
    run_cmd({
        let mut cmd = Command::new("cargo");
        cmd.args(["run", "-q", "--release", "-p", &load_tests, "--"])
            .args(["--users", "2", "--run-time", "10s", "--no-reset-metrics"])
            .current_dir(&project.workspace_root)
            .env("WEBSNOB_ENV", env.as_str())
            // The host comes from the environment's DOMAIN secret, never a stray override.
            .env_remove("LOADTEST_HOST");
        cmd
    })
    .map_err(|e| {
        format!("{env} was deployed, but its smoke test FAILED ({e}); see the output above").into()
    })
}

fn restart(project: &Project, env: Option<ServerEnv>) -> Result<()> {
    let app_dir = APP_DIR;
    let env = pick_server_env(project, env)?;
    let target = websnob_cli::server::resolve(project, env)?;

    eprintln!("Restarting {} on {}..", env.container(project), env);
    run_cmd(target.ssh_command(&format!(
        "cd {app_dir} && docker compose restart {}",
        env.container(project),
    )))?;

    eprintln!("Done.");
    Ok(())
}

fn logs(project: &Project, env: Option<ServerEnv>, n: u32) -> Result<()> {
    let app_dir = APP_DIR;
    let env = pick_server_env(project, env)?;

    let target = websnob_cli::server::resolve(project, env)?;
    let remote_cmd = format!(
        "cd {app_dir} && docker compose logs --tail {n} {}",
        env.container(project)
    );

    let status = target
        .ssh_command(&remote_cmd)
        .status()
        .map_err(|e| format!("could not run ssh: {e}"))?;

    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn migrations(project: &Project, env: Option<String>) -> Result<()> {
    let env = pick_env_or_local(project, env)?;

    let query = "SELECT version FROM schema_migrations ORDER BY version";

    let versions: Vec<String> = match env {
        None => psql_output(&database_url(project, Env::Dev)?, query)?
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect(),
        Some(env) => {
            let target = websnob_cli::server::resolve(project, env)?;
            let db_host = websnob_cli::server::db_host(project, env)?;
            let database_url = database_url(project, env.into())?;

            let (pg_user, pg_password, pg_db) = parse_database_url(&database_url)?;

            let remote_cmd = format!(
                "PGPASSWORD={} psql -h {} -U {} {} -t -A -c {}",
                shell_quote(&pg_password),
                db_host,
                pg_user,
                pg_db,
                shell_quote(query),
            );

            let output = target
                .ssh_command(&remote_cmd)
                .output()
                .map_err(|e| format!("could not run ssh: {e}"))?;
            if !output.status.success() {
                return Err("remote psql failed".into());
            }
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|l| !l.is_empty())
                .map(|l| l.to_string())
                .collect()
        }
    };

    let migration_names = load_migration_names(&project.migrations_dir())?;

    for version in &versions {
        let name = migration_names
            .get(version.as_str())
            .map(|s| s.as_str())
            .unwrap_or("???");
        println!("{version}  {name}");
    }

    Ok(())
}

fn load_migration_names(
    migrations_dir: &Path,
) -> Result<std::collections::HashMap<String, String>> {
    let mut map = std::collections::HashMap::new();
    for entry in std::fs::read_dir(migrations_dir)
        .map_err(|e| format!("could not read {}: {e}", migrations_dir.display()))?
    {
        let entry = entry.map_err(|e| format!("{e}"))?;
        let filename = entry.file_name().to_string_lossy().to_string();
        if let Some(stem) = filename.strip_suffix(".sql") {
            if let Some((version, name)) = stem.split_once('_') {
                map.insert(version.to_string(), name.replace('_', " "));
            }
        }
    }
    Ok(map)
}

/// The dev `DATABASE_URL`, refusing anything that does not point at this machine, since the
/// callers drop or overwrite its data.
fn local_database_url(project: &Project, action: &str) -> Result<String> {
    let database_url = database_url(project, Env::Dev)?;
    let host = database_host(&database_url)?;
    if !matches!(
        host.as_str(),
        "" | "localhost" | "127.0.0.1" | "::1" | "[::1]"
    ) {
        return Err(format!("refusing to {action} a non-local database (host `{host}`)").into());
    }
    Ok(database_url)
}

fn create_database_if_missing(database_url: &str) -> Result<()> {
    let (base_url, db_name, query) = split_database_url(database_url)?;

    step(&format!("Create database {db_name} if missing.."));
    let exists = psql_output(
        &format!("{base_url}/postgres{query}"),
        &format!(
            "SELECT 1 FROM pg_database WHERE datname = '{}'",
            db_name.replace('\'', "''")
        ),
    )?;
    if exists.trim().is_empty() {
        psql_output(
            &format!("{base_url}/postgres{query}"),
            &format!("CREATE DATABASE \"{}\"", db_name.replace('"', "\"\"")),
        )?;
    }
    Ok(())
}

fn reset(project: &Project) -> Result<()> {
    let database_url = &local_database_url(project, "reset")?;

    let schema_path = project.schema_file();
    let schema = std::fs::read_to_string(&schema_path)
        .map_err(|e| format!("could not read {}: {e}", schema_path.display()))?;
    // Same cleanup as websnob::db::reset_database_schema: drop psql meta-commands and
    // settings older servers don't know.
    let schema: String = schema
        .lines()
        .filter(|line| !line.starts_with('\\'))
        .filter(|line| !line.starts_with("SET transaction_timeout"))
        .collect::<Vec<_>>()
        .join("\n");

    create_database_if_missing(database_url)?;

    step(&format!("Reset schema from {}..", schema_path.display()));
    let sql = format!("DROP SCHEMA public CASCADE;\nCREATE SCHEMA public;\n{schema}");
    let mut child = Command::new("psql")
        .args(["-q", "-v", "ON_ERROR_STOP=1", "-d", database_url])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .map_err(|e| spawn_error("psql", e))?;
    {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(sql.as_bytes())?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("psql exited with {status}").into());
    }

    step("Done.");
    Ok(())
}

fn seed(project: &Project) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(&project.workspace_root)
        .args(["run", "-p", &project.name, "--bin", "seed"]);
    run_cmd(cmd)
}

fn psql_output(database_url: &str, sql: &str) -> Result<String> {
    let output = Command::new("psql")
        .args([
            "-X",
            "-t",
            "-A",
            "-v",
            "ON_ERROR_STOP=1",
            "-d",
            database_url,
            "-c",
            sql,
        ])
        .output()
        .map_err(|e| spawn_error("psql", e))?;
    if !output.status.success() {
        return Err(format!(
            "psql failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Split `postgres://host/db?params` into (`postgres://host`, `db`, `?params`).
fn split_database_url(url: &str) -> Result<(&str, &str, &str)> {
    let (without_query, query) = match url.find('?') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    let slash = without_query
        .rfind('/')
        .ok_or("DATABASE_URL missing database name")?;
    let db_name = &without_query[slash + 1..];
    if db_name.is_empty() || without_query[..slash].ends_with('/') {
        return Err("DATABASE_URL missing database name".into());
    }
    Ok((&without_query[..slash], db_name, query))
}

fn database_host(url: &str) -> Result<String> {
    let after_scheme = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .ok_or("DATABASE_URL must start with postgres:// or postgresql://")?;
    let authority = after_scheme.split(['/', '?']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.strip_prefix('[') {
        Some(v6) => format!("[{}]", v6.split(']').next().unwrap_or("")),
        None => host_port.split(':').next().unwrap_or("").to_string(),
    };
    Ok(host)
}

fn psql(project: &Project, env: Option<ServerEnv>) -> Result<()> {
    let env = pick_server_env(project, env)?;
    let target = websnob_cli::server::resolve(project, env)?;
    let db_host = websnob_cli::server::db_host(project, env)?;
    let database_url = database_url(project, env.into())?;

    let (pg_user, pg_password, pg_db) = parse_database_url(&database_url)?;

    let remote_cmd = format!(
        "PGPASSWORD={} psql -h {} -U {} {}",
        shell_quote(&pg_password),
        db_host,
        pg_user,
        pg_db,
    );

    let status = Command::new("ssh")
        .arg("-t")
        .args(target.ssh_args())
        .arg(&remote_cmd)
        .status()
        .map_err(|e| format!("could not run ssh: {e}"))?;

    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

fn parse_database_url(url: &str) -> Result<(String, String, String)> {
    // postgres://user:password@host/dbname?params
    let after_scheme = url
        .strip_prefix("postgres://")
        .or_else(|| url.strip_prefix("postgresql://"))
        .ok_or("DATABASE_URL must start with postgres:// or postgresql://")?;

    let (userinfo, _rest) = after_scheme
        .split_once('@')
        .ok_or("DATABASE_URL missing @")?;
    let (user, password) = userinfo
        .split_once(':')
        .ok_or("DATABASE_URL missing password")?;

    let path = url.rfind('/').ok_or("DATABASE_URL missing database name")?;
    let db_and_params = &url[path + 1..];
    let db = db_and_params.split('?').next().unwrap();

    Ok((user.to_string(), password.to_string(), db.to_string()))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::spawn_error;

    #[test]
    fn spawn_error_explains_how_to_get_missing_postgres_tools() {
        for program in ["psql", "pg_restore", "pg_dump"] {
            let message = spawn_error(program, std::io::ErrorKind::NotFound.into());
            assert!(
                message.starts_with(&format!("could not find `{program}` on your PATH")),
                "{message}"
            );
            assert!(message.contains("brew install libpq"), "{message}");
            assert!(
                message.contains("fish_add_path /opt/homebrew/opt/libpq/bin"),
                "{message}"
            );
        }
    }

    #[test]
    fn spawn_error_is_plain_for_other_programs_and_errors() {
        assert_eq!(
            spawn_error("ssh", std::io::ErrorKind::NotFound.into()),
            "could not run `ssh`: entity not found"
        );
        // Found but not runnable is a different problem than a missing install.
        let message = spawn_error("psql", std::io::ErrorKind::PermissionDenied.into());
        assert!(message.starts_with("could not run `psql`: "), "{message}");
    }

    use std::path::Path;
    use std::process::Command;

    use super::{
        database_host, parse_database_url, shell_quote, split_database_url, uncommitted_changes,
    };

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap()
            .status;
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn finds_uncommitted_changes() {
        let dir = std::env::temp_dir().join(format!("websnob_cli_git_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join(".gitignore"), "target\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        assert!(
            uncommitted_changes(&dir).unwrap().is_empty(),
            "a fresh commit is clean"
        );

        std::fs::create_dir_all(dir.join("target")).unwrap();
        std::fs::write(dir.join("target/build"), "").unwrap();
        assert!(
            uncommitted_changes(&dir).unwrap().is_empty(),
            "ignored files don't count"
        );

        std::fs::write(dir.join("new.rs"), "").unwrap();
        assert_eq!(
            uncommitted_changes(&dir).unwrap(),
            ["  ?? new.rs"],
            "untracked files count"
        );

        git(&dir, &["add", "new.rs"]);
        git(&dir, &["commit", "-q", "-m", "add"]);
        std::fs::write(dir.join(".gitignore"), "target\nother\n").unwrap();
        assert_eq!(
            uncommitted_changes(&dir).unwrap(),
            ["   M .gitignore"],
            "modified files count"
        );

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_restart_fails_the_command() {
        let command = super::restart_command("/opt/demo", "demo_prod", "demo");
        assert!(command.ends_with("&& (docker compose exec caddy caddy reload --config /etc/caddy/Caddyfile 2>/dev/null || true)"), "{command}");
        assert_eq!(command.matches("|| true").count(), 1, "{command}");

        let dir = std::env::temp_dir().join(format!("websnob_restart_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake_docker = dir.join("docker");
        std::fs::write(
            &fake_docker,
            "#!/bin/sh\n[ \"$2\" = stop ] && exit 1\nexit 0\n",
        )
        .unwrap();
        std::fs::set_permissions(
            &fake_docker,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let app_dir = dir.display().to_string();
        let status = Command::new("sh")
            .args(["-c", &super::restart_command(&app_dir, "demo_prod", "demo")])
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .status()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            !status.success(),
            "a failed `docker compose stop` must fail the restart"
        );
    }

    #[test]
    fn static_commands_keep_the_app_and_websnob_folders() {
        assert_eq!(
            super::static_dirs_command("/opt/demo", "demo"),
            "sudo mkdir -p /opt/demo/static /opt/demo/static/demo /opt/demo/static/websnob && sudo chown $(id -un):$(id -gn) /opt/demo/static /opt/demo/static/demo /opt/demo/static/websnob"
        );
        assert_eq!(
            super::prune_static_command("/opt/demo", "demo"),
            "find /opt/demo/static -mindepth 1 -maxdepth 1 ! -name demo ! -name websnob -exec rm -rf {} +"
        );
    }

    #[test]
    fn splits_database_url() {
        assert_eq!(
            split_database_url("postgres://127.0.0.1/websnob_dev?sslmode=disable").unwrap(),
            ("postgres://127.0.0.1", "websnob_dev", "?sslmode=disable")
        );
        assert_eq!(
            split_database_url("postgres://u:p@host:5432/db").unwrap(),
            ("postgres://u:p@host:5432", "db", "")
        );
        assert!(split_database_url("postgres://host").is_err());
    }

    #[test]
    fn extracts_database_host() {
        assert_eq!(
            database_host("postgres://127.0.0.1/db?sslmode=disable").unwrap(),
            "127.0.0.1"
        );
        assert_eq!(
            database_host("postgres://u:p@localhost:5432/db").unwrap(),
            "localhost"
        );
        assert_eq!(
            database_host("postgres://u:p@db.example.com/db").unwrap(),
            "db.example.com"
        );
        assert_eq!(database_host("postgres://[::1]:5432/db").unwrap(), "[::1]");
        assert_eq!(database_host("postgres:///db").unwrap(), "");
    }

    #[test]
    fn parses_database_url() {
        let (user, pass, db) =
            parse_database_url("postgres://admin:s3cret@db.example.com/mydb?sslmode=require")
                .unwrap();
        assert_eq!(user, "admin");
        assert_eq!(pass, "s3cret");
        assert_eq!(db, "mydb");
    }

    #[test]
    fn parses_database_url_without_params() {
        let (user, pass, db) = parse_database_url("postgresql://u:p@host/testdb").unwrap();
        assert_eq!(user, "u");
        assert_eq!(pass, "p");
        assert_eq!(db, "testdb");
    }

    #[test]
    fn quotes_values_that_the_shell_would_otherwise_mangle() {
        assert_eq!(
            shell_quote("postgres://a:b@host/db?sslmode=require"),
            "'postgres://a:b@host/db?sslmode=require'"
        );
        assert_eq!(shell_quote("/VnVjG/Ec+tcB0IIV=="), "'/VnVjG/Ec+tcB0IIV=='");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("$(rm -rf /)"), "'$(rm -rf /)'");
    }
}
