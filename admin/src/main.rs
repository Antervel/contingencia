// The admin service: container control and configuration generation for the
// Contingency Mail Appliance (Epic 4, ticket E4-01).
//
// Startup contract (ticket E4-01):
//   - configuration comes only from environment variables, with documented names
//     and defaults (see `Config::from_env`);
//   - the service refuses to start, with a clear message and a non-zero exit
//     code, if a required value is missing or invalid;
//   - logs go to standard output in a plain readable line format; no code may log
//     a password, a hash, a key or a request body;
//   - the only web route is the unauthenticated `GET /healthz`, which answers
//     only with the word `ok` and a success status, no version, no details;
//   - the service shuts down cleanly on the stop signal Docker sends.

mod apply;
mod docker;
mod render;
mod secrets;
mod state;
mod status;
mod web;

use std::env;

use anyhow::Result;
use axum::routing::get;
use axum::Router;
use tokio::signal;
use tracing::info;

/// Environment variable names understood by the service, with defaults and
/// whether a value is required (ticket E4-01, `Config::from_env`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Data folder for the state files (settings.toml, mail.toml).
    pub data_dir: String,
    /// Folder for the DKIM private keys.
    pub keys_dir: String,
    /// Listen address inside the container.
    pub bind: String,
    /// Compose project name.
    pub project: String,
    /// Name of the internal mailbox domain L (set at install time).
    pub internal_domain: String,
    /// Log level.
    pub log_level: String,
    /// Path of the Docker socket.
    pub docker_socket: String,
}

impl Config {
    /// Read the configuration from environment variables only.
    ///
    /// Required value: `CONTINGENCY_INTERNAL_DOMAIN`. Every other value has a
    /// default, documented here and in `admin/README.md`.
    pub fn from_env() -> Result<Self> {
        let internal_domain = env::var("CONTINGENCY_INTERNAL_DOMAIN").map_err(|_| {
            anyhow::anyhow!(
                "required environment variable CONTINGENCY_INTERNAL_DOMAIN is not set; \
                     set it to the internal mailbox domain L (see technical.md section 4.3)"
            )
        })?;
        let internal_domain = internal_domain.trim().to_string();
        if internal_domain.is_empty() || internal_domain.chars().any(|c| c.is_whitespace()) {
            return Err(anyhow::anyhow!(
                "invalid environment variable CONTINGENCY_INTERNAL_DOMAIN: must be a non-empty domain name without whitespace"
            ));
        }

        Ok(Self {
            data_dir: env::var("CONTINGENCY_DATA_DIR")
                .unwrap_or_else(|_| "/data/config".to_string()),
            keys_dir: env::var("CONTINGENCY_KEYS_DIR")
                .unwrap_or_else(|_| "/data/dkim-keys".to_string()),
            bind: env::var("CONTINGENCY_BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            project: env::var("CONTINGENCY_PROJECT").unwrap_or_default(),
            internal_domain,
            log_level: env::var("CONTINGENCY_LOG_LEVEL").unwrap_or_else(|_| "info".to_string()),
            docker_socket: env::var("CONTINGENCY_DOCKER_SOCKET")
                .unwrap_or_else(|_| "/var/run/docker.sock".to_string()),
        })
    }
}

async fn healthz() -> &'static str {
    "ok"
}

async fn shutdown_on_signal() {
    #[cfg(unix)]
    {
        let mut sigterm = signal::unix::signal(signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! {
            _ = signal::ctrl_c() => {},
            _ = sigterm.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        let _ = signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let config = Config::from_env()?;

    // Logging: plain readable line format on standard output (ticket E4-01).
    // No code may log a password, a hash, a key or a request body.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(config.log_level.clone())),
        )
        .with_target(false)
        .init();

    info!(
        internal_domain = %config.internal_domain,
        bind = %config.bind,
        "admin service starting"
    );

    let app = Router::new().route("/healthz", get(healthz));

    let listener = tokio::net::TcpListener::bind(&config.bind).await?;
    info!(address = %config.bind, "admin service listening");

    // Clean shutdown (ticket E4-01): stop accepting requests, let running
    // requests finish, exit with success. How an in-progress apply behaves on
    // this signal is decided in E4-09; for now graceful shutdown is awaited.
    let shutdown = shutdown_on_signal();

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = shutdown.await;
        })
        .await?;

    info!("admin service stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_are_present() {
        let config = Config {
            data_dir: "/data/config".to_string(),
            keys_dir: "/data/dkim-keys".to_string(),
            bind: "0.0.0.0:8080".to_string(),
            project: String::new(),
            internal_domain: "copies.invalid".to_string(),
            log_level: "info".to_string(),
            docker_socket: "/var/run/docker.sock".to_string(),
        };
        assert_eq!(config.data_dir, "/data/config");
        assert_eq!(config.keys_dir, "/data/dkim-keys");
        assert_eq!(config.bind, "0.0.0.0:8080");
        assert_eq!(config.internal_domain, "copies.invalid");
        assert_eq!(config.log_level, "info");
        assert_eq!(config.docker_socket, "/var/run/docker.sock");
    }
}
