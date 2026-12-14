use std::path::{Path, PathBuf};
use std::process::Command;

use crate::Result;
use crate::project::Project;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerEnv {
    Prod,
    Staging,
}

impl ServerEnv {
    pub const ALL: &[ServerEnv] = &[ServerEnv::Prod, ServerEnv::Staging];

    pub fn as_str(&self) -> &'static str {
        match self {
            ServerEnv::Prod => "prod",
            ServerEnv::Staging => "staging",
        }
    }

    fn server_ip_key(&self) -> &'static str {
        match self {
            ServerEnv::Prod => "prod_server_ip",
            ServerEnv::Staging => "staging_server_ip",
        }
    }

    fn db_host_key(&self) -> &'static str {
        match self {
            ServerEnv::Prod => "prod_db_host",
            ServerEnv::Staging => "staging_db_host",
        }
    }

    pub fn container(&self, project: &Project) -> String {
        format!("{}_{}", project.name, self.as_str())
    }

    pub fn terraform_target(&self) -> &'static str {
        match self {
            ServerEnv::Prod => "terraform_data.prod",
            ServerEnv::Staging => "terraform_data.staging",
        }
    }
}

impl From<ServerEnv> for crate::Env {
    fn from(env: ServerEnv) -> Self {
        match env {
            ServerEnv::Prod => crate::Env::Prod,
            ServerEnv::Staging => crate::Env::Staging,
        }
    }
}

impl std::fmt::Display for ServerEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for ServerEnv {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "prod" => Ok(ServerEnv::Prod),
            "staging" => Ok(ServerEnv::Staging),
            other => Err(format!(
                "unknown environment `{other}`, expected `prod` or `staging`"
            )),
        }
    }
}

/// Where every app lives on its servers; each app has servers of its own, so the name need not differ.
pub const APP_DIR: &str = "/opt/myapp";

pub struct SshTarget {
    /// Without one, ssh's own config (or the local user name) decides.
    pub user: Option<String>,
    pub ip: String,
    /// Without one, ssh's own config decides.
    pub key: Option<PathBuf>,
}

impl SshTarget {
    pub fn ssh_args(&self) -> Vec<String> {
        let mut args = self.ssh_opts();
        args.push(self.destination());
        args
    }

    /// `user@ip`, or just `ip` when no user is configured.
    pub fn destination(&self) -> String {
        match &self.user {
            Some(user) => format!("{user}@{}", self.ip),
            None => self.ip.clone(),
        }
    }

    pub fn ssh_command(&self, remote_cmd: &str) -> Command {
        let mut cmd = Command::new("ssh");
        cmd.args(self.ssh_args());
        cmd.arg(remote_cmd);
        cmd
    }

    pub fn ssh_opts(&self) -> Vec<String> {
        let mut opts: Vec<String> = match &self.key {
            Some(key) => vec!["-i".into(), key.display().to_string()],
            None => Vec::new(),
        };
        opts.extend([
            "-o".into(),
            "StrictHostKeyChecking=no".into(),
            "-o".into(),
            "UserKnownHostsFile=/dev/null".into(),
            "-o".into(),
            "LogLevel=ERROR".into(),
        ]);
        opts
    }

    pub fn remote_path(&self, path: &str) -> String {
        format!("{}:{path}", self.destination())
    }

    pub fn scp(&self, local: &str, remote: &str) -> Command {
        let mut cmd = Command::new("scp");
        cmd.args(self.ssh_opts());
        cmd.arg(local);
        cmd.arg(self.remote_path(remote));
        cmd
    }

    /// The `-e` value for rsync, which splits it on spaces and honours only quotes, so every option is quoted.
    fn rsync_remote_shell(&self) -> String {
        let opts = self
            .ssh_opts()
            .iter()
            .map(|opt| rsync_quote(opt))
            .collect::<Vec<_>>()
            .join(" ");
        format!("ssh {opts}")
    }

    pub fn rsync(&self, local: &str, remote: &str) -> Command {
        let mut cmd = Command::new("rsync");
        cmd.arg("-az").arg("--delete");
        cmd.arg("-e").arg(self.rsync_remote_shell());
        cmd.arg(local);
        cmd.arg(self.remote_path(remote));
        cmd
    }
}

pub fn resolve(project: &Project, env: ServerEnv) -> Result<SshTarget> {
    let ip = terraform_output(&project.infrastructure_dir(), env.server_ip_key())?;
    let server = &project.config.server;
    let home = std::env::var("HOME").ok();
    let key = server
        .ssh_key
        .as_deref()
        .map(|key| expand_home(key, home.as_deref()))
        .transpose()?;

    Ok(SshTarget {
        user: server.user.clone(),
        ip,
        key,
    })
}

/// Quoting for rsync's `-e` parser: single quotes, with a doubled `''` for a literal one.
fn rsync_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "''"))
}

/// `path` with a leading `~/` replaced by `home`.
fn expand_home(path: &str, home: Option<&str>) -> Result<PathBuf> {
    match path.strip_prefix("~/") {
        Some(rest) => {
            Ok(PathBuf::from(home.ok_or("HOME is not set, so `~` cannot be expanded")?).join(rest))
        }
        None => Ok(PathBuf::from(path)),
    }
}

pub fn db_host(project: &Project, env: ServerEnv) -> Result<String> {
    terraform_output(&project.infrastructure_dir(), env.db_host_key())
}

/// Pipe stdout of an SSH command on `from` into stdin of an SSH command on `to`.
pub fn pipe_between(from: &SshTarget, from_cmd: &str, to: &SshTarget, to_cmd: &str) -> Result<()> {
    use std::process::Stdio;

    let mut src = from
        .ssh_command(from_cmd)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not spawn ssh (source): {e}"))?;

    let src_stdout = src.stdout.take().ok_or("no stdout from source ssh")?;

    let dst_status = Command::new("ssh")
        .args(to.ssh_args())
        .arg(to_cmd)
        .stdin(src_stdout)
        .status()
        .map_err(|e| format!("could not run ssh (destination): {e}"))?;

    let src_status = src.wait().map_err(|e| format!("source ssh failed: {e}"))?;

    if !src_status.success() {
        return Err(format!("source ssh exited with {src_status}").into());
    }
    if !dst_status.success() {
        return Err(format!("destination ssh exited with {dst_status}").into());
    }
    Ok(())
}

fn terraform_output(infra_dir: &Path, key: &str) -> Result<String> {
    let output = Command::new("terraform")
        .arg("output")
        .arg("-raw")
        .arg(key)
        .current_dir(infra_dir)
        .output()
        .map_err(|e| format!("could not run terraform: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("terraform output -raw {key} failed: {stderr}").into());
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(user: Option<&str>, key: Option<&str>) -> SshTarget {
        SshTarget {
            user: user.map(String::from),
            ip: "10.0.0.1".into(),
            key: key.map(PathBuf::from),
        }
    }

    #[test]
    fn the_destination_includes_the_user_only_when_set() {
        assert_eq!(
            target(Some("deploy"), None).destination(),
            "deploy@10.0.0.1"
        );
        assert_eq!(target(None, None).destination(), "10.0.0.1");
        assert_eq!(
            target(None, None).remote_path("/opt/app/x"),
            "10.0.0.1:/opt/app/x"
        );
    }

    #[test]
    fn the_key_is_passed_only_when_set() {
        let with_key = target(None, Some("/keys/id")).ssh_opts();
        assert_eq!(with_key[..2], ["-i", "/keys/id"]);
        let without_key = target(None, None).ssh_opts();
        assert!(!without_key.contains(&"-i".to_string()), "{without_key:?}");
        assert_eq!(without_key[0], "-o");
    }

    #[test]
    fn quotes_rsync_ssh_options_so_keys_with_spaces_and_quotes_survive() {
        let shell = target(None, Some("/keys/deploy key's")).rsync_remote_shell();
        assert!(
            shell.starts_with("ssh '-i' '/keys/deploy key''s' '-o' "),
            "{shell}"
        );
        assert_eq!(
            target(None, None).rsync_remote_shell(),
            "ssh '-o' 'StrictHostKeyChecking=no' '-o' 'UserKnownHostsFile=/dev/null' '-o' 'LogLevel=ERROR'"
        );
    }

    #[test]
    fn expands_a_leading_tilde() {
        assert_eq!(
            expand_home("~/.ssh/id", Some("/home/me")).unwrap(),
            PathBuf::from("/home/me/.ssh/id")
        );
        assert_eq!(
            expand_home("/keys/id", None).unwrap(),
            PathBuf::from("/keys/id")
        );
        assert_eq!(
            expand_home("keys/~/id", Some("/home/me")).unwrap(),
            PathBuf::from("keys/~/id")
        );
        assert!(expand_home("~/.ssh/id", None).is_err());
    }
}
