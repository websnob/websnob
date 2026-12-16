//! Where an app's database is, from its `DATABASE_*` settings.

use crate::Result;

/// An app's database: `DATABASE_HOST` and `DATABASE_NAME` are required, `DATABASE_PORT`, `DATABASE_USER`, `DATABASE_PASSWORD` and `DATABASE_SSLMODE` optional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    /// A host name or address, or the folder of a Unix socket, like `/tmp`.
    pub host: String,
    pub port: Option<u16>,
    pub name: String,
    pub user: Option<String>,
    pub password: Option<String>,
    pub sslmode: Option<String>,
}

impl Database {
    /// Reads the settings through `get`, which returns a setting's value or `None` when it is not set.
    pub fn from_settings(get: impl Fn(&str) -> Option<String>) -> Result<Database> {
        let required = |key: &str| get(key).ok_or_else(|| format!("{key} is not set"));
        let port = match get("DATABASE_PORT") {
            Some(port) => Some(
                port.parse()
                    .map_err(|_| format!("DATABASE_PORT is not a port: {port}"))?,
            ),
            None => None,
        };
        Ok(Database {
            host: required("DATABASE_HOST")?,
            port,
            name: required("DATABASE_NAME")?,
            user: get("DATABASE_USER"),
            password: get("DATABASE_PASSWORD"),
            sslmode: get("DATABASE_SSLMODE"),
        })
    }

    /// The same server, but another database on it, like `postgres` to create this one.
    pub fn named(&self, name: &str) -> Database {
        Database {
            name: name.to_string(),
            ..self.clone()
        }
    }

    /// A libpq connection string, for `PgConnection::establish` and the `-d` of psql, pg_dump and pg_restore.
    pub fn connection_string(&self) -> String {
        let quote = |value: &str| format!("'{}'", value.replace('\\', r"\\").replace('\'', r"\'"));
        let mut parts = vec![
            format!("host={}", quote(&self.host)),
            format!("dbname={}", quote(&self.name)),
        ];
        let optional = [
            ("port", self.port.map(|port| port.to_string())),
            ("user", self.user.clone()),
            ("password", self.password.clone()),
            ("sslmode", self.sslmode.clone()),
        ];
        for (key, value) in optional {
            if let Some(value) = value {
                parts.push(format!("{key}={}", quote(&value)));
            }
        }
        parts.join(" ")
    }

    /// A `postgres://` URL, for the tools that only take one, like dbmate and the diesel CLI.
    pub fn url(&self) -> String {
        let mut url = String::from("postgres://");
        if let Some(user) = &self.user {
            url.push_str(&encode(user));
            if let Some(password) = &self.password {
                url.push(':');
                url.push_str(&encode(password));
            }
            url.push('@');
        }
        let mut params = Vec::new();
        if self.host.starts_with('/') {
            params.push(format!("host={}", encode(&self.host)));
        } else if self.host.contains(':') {
            url.push_str(&format!("[{}]", self.host));
        } else {
            url.push_str(&self.host);
        }
        if let Some(port) = self.port {
            url.push_str(&format!(":{port}"));
        }
        url.push('/');
        url.push_str(&encode(&self.name));
        if let Some(sslmode) = &self.sslmode {
            params.push(format!("sslmode={}", encode(sslmode)));
        }
        if !params.is_empty() {
            url.push('?');
            url.push_str(&params.join("&"));
        }
        url
    }

    /// Whether the database is on this machine, the only kind the CLI drops or overwrites.
    pub fn is_local(&self) -> bool {
        self.host.starts_with('/')
            || matches!(self.host.as_str(), "localhost" | "127.0.0.1" | "::1")
    }
}

/// Percent-encodes everything but the characters a URL never needs escaped.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn database(settings: &[(&str, &str)]) -> Result<Database> {
        let settings: BTreeMap<String, String> = settings
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Database::from_settings(|key| settings.get(key).cloned())
    }

    fn remote() -> Database {
        database(&[
            ("DATABASE_HOST", "db.example.com"),
            ("DATABASE_PORT", "6432"),
            ("DATABASE_NAME", "app_prod"),
            ("DATABASE_USER", "app"),
            ("DATABASE_PASSWORD", "it's s3cret/@:"),
            ("DATABASE_SSLMODE", "require"),
        ])
        .unwrap()
    }

    #[test]
    fn host_and_name_are_required() {
        assert!(
            database(&[("DATABASE_NAME", "app_dev")])
                .unwrap_err()
                .to_string()
                .contains("DATABASE_HOST")
        );
        assert!(
            database(&[("DATABASE_HOST", "127.0.0.1")])
                .unwrap_err()
                .to_string()
                .contains("DATABASE_NAME")
        );
        assert!(
            database(&[
                ("DATABASE_HOST", "h"),
                ("DATABASE_NAME", "n"),
                ("DATABASE_PORT", "x")
            ])
            .is_err()
        );
    }

    #[test]
    fn a_local_database_needs_only_host_and_name() {
        let db = database(&[("DATABASE_HOST", "127.0.0.1"), ("DATABASE_NAME", "app_dev")]).unwrap();
        assert_eq!(db.connection_string(), "host='127.0.0.1' dbname='app_dev'");
        assert_eq!(db.url(), "postgres://127.0.0.1/app_dev");
        assert!(db.is_local());
    }

    #[test]
    fn connection_string_quotes_every_value() {
        assert_eq!(
            remote().connection_string(),
            r"host='db.example.com' dbname='app_prod' port='6432' user='app' password='it\'s s3cret/@:' sslmode='require'"
        );
        assert!(!remote().is_local());
    }

    #[test]
    fn url_encodes_the_password() {
        assert_eq!(
            remote().url(),
            "postgres://app:it%27s%20s3cret%2F%40%3A@db.example.com:6432/app_prod?sslmode=require"
        );
    }

    #[test]
    fn a_socket_folder_goes_in_the_url_query() {
        let db = database(&[("DATABASE_HOST", "/tmp"), ("DATABASE_NAME", "app_test")]).unwrap();
        assert_eq!(db.url(), "postgres:///app_test?host=%2Ftmp");
        assert!(db.is_local());
    }

    #[test]
    fn named_keeps_the_server() {
        assert_eq!(
            remote().named("postgres").connection_string(),
            remote().connection_string().replace("app_prod", "postgres")
        );
    }
}
