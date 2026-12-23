//! Environment configuration. Startup fails when a required value is missing.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use base64::Engine;
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct Oidc {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    pub required_role: String,
}

#[derive(Clone)]
pub enum AuthMode {
    Oidc(Oidc),
    /// Password-less sign-in for tests. Only accepted on loopback.
    Dev,
}

#[derive(Clone)]
pub struct Config {
    pub bind: SocketAddr,
    /// Public origin, without a trailing slash.
    pub base_url: String,
    pub database_url: String,
    pub data_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub static_dir: PathBuf,
    pub secret_key: [u8; 32],
    pub pwsh_socket: Option<PathBuf>,
    pub winget_index_url: String,
    pub max_upload_bytes: u64,
    pub max_user_bytes: u64,
    pub auth: AuthMode,
}

fn required(name: &str) -> Result<String> {
    match std::env::var(name) {
        Ok(v) if !v.trim().is_empty() => Ok(v.trim().to_string()),
        _ => bail!("missing required environment variable {name}"),
    }
}

/// 32 random bytes in base64, or any random string of at least 32 characters
/// (what deployment platforms usually generate).
fn secret_key(value: &str) -> Result<[u8; 32]> {
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(value) {
        if let Ok(key) = <[u8; 32]>::try_from(bytes) {
            return Ok(key);
        }
    }
    if value.len() < 32 {
        bail!("SECRET_KEY must have at least 32 characters");
    }
    Ok(Sha256::digest(value.as_bytes()).into())
}

fn optional(name: &str, default: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let bind: SocketAddr = optional("BIND", "0.0.0.0:8080").parse().context("BIND is not an address")?;
        let base_url = required("APP_BASE_URL")?.trim_end_matches('/').to_string();
        let loopback_url = ["http://localhost", "http://127.0.0.1"]
            .iter()
            .any(|p| base_url == *p || base_url.starts_with(&format!("{p}:")));
        if !base_url.starts_with("https://") && !loopback_url {
            bail!("APP_BASE_URL must use https");
        }
        let secret_key = secret_key(&required("SECRET_KEY")?)?;
        let auth = if std::env::var("DEV_AUTH").as_deref() == Ok("1") {
            if !loopback_url || !bind.ip().is_loopback() {
                bail!("DEV_AUTH is only allowed on a loopback address");
            }
            AuthMode::Dev
        } else {
            AuthMode::Oidc(Oidc {
                issuer: required("OIDC_ISSUER")?,
                client_id: required("OIDC_CLIENT_ID")?,
                client_secret: required("OIDC_CLIENT_SECRET")?,
                required_role: optional("OIDC_REQUIRED_ROLE", "deployment-editor"),
            })
        };
        let gib = |name: &str, default: &str| -> Result<u64> {
            Ok(optional(name, default).parse::<u64>().with_context(|| format!("{name} must be a number"))? << 30)
        };
        Ok(Self {
            bind,
            base_url,
            database_url: required("DATABASE_URL")?,
            data_dir: PathBuf::from(required("DATA_DIR")?),
            resource_dir: PathBuf::from(required("RESOURCE_DIR")?),
            static_dir: PathBuf::from(required("STATIC_DIR")?),
            secret_key,
            pwsh_socket: std::env::var_os("PWSH_SOCKET").filter(|v| !v.is_empty()).map(PathBuf::from),
            winget_index_url: optional("WINGET_INDEX_URL", "https://cdn.winget.microsoft.com/cache/source2.msix"),
            max_upload_bytes: gib("MAX_UPLOAD_GIB", "8")?,
            max_user_bytes: gib("MAX_USER_GIB", "50")?,
            auth,
        })
    }
}
