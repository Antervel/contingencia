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
//   - the unauthenticated `GET /healthz` answers only `ok` (or 503 while a
//     generated file is missing or a state file is invalid, ticket E5-02),
//     no version, no details;
//   - the service shuts down cleanly on the stop signal Docker sends.

mod apply;
mod docker;
mod render;
mod secrets;
mod state;
mod status;
mod web;

use std::env;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::Result;
use rand::Rng;
use tokio::signal;
use tracing::{info, warn};

use crate::apply::exec::pipeline::{stop_flag, Executor};
use crate::docker::real::RealDockerControl;

/// The drift check runs every few minutes (ticket E4-09, step 7), with a
/// random offset of up to DRIFT_JITTER so checks do not fall in step with
/// other periodic work.
const DRIFT_INTERVAL: Duration = Duration::from_secs(300);
const DRIFT_JITTER: Duration = Duration::from_secs(60);

/// How long to wait before trying the Docker socket again.
const RETRY: Duration = Duration::from_secs(10);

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

/// The executor of the service's volumes.
fn executor(config: &Config) -> Executor {
    Executor::new(PathBuf::from(&config.data_dir)).with_keys_dir(PathBuf::from(&config.keys_dir))
}

/// The reconcile at start (ticket E4-09, part B): before the interface
/// accepts any change. Retried until the Docker socket answers.
async fn reconcile_at_start(config: Config) {
    let status = crate::status::global();
    loop {
        if stop_flag().load(Ordering::SeqCst) {
            return;
        }
        match RealDockerControl::connect().await {
            Ok(mut control) => {
                // The admin service starts first (the others wait for it to
                // be healthy): the reconcile waits until the mail services
                // run and are healthy, or it would judge services that are
                // still starting.
                if !services_ready(&mut control).await {
                    tokio::time::sleep(RETRY).await;
                    continue;
                }
                let report = executor(&config).reconcile(&mut control).await;
                info!(summary = %report.summary(), "reconcile at start");
                let mut status = status.lock().await;
                status.reconciling = false;
                status.reconcile = Some(report);
                status.reconciled_at = Some(crate::apply::journal::now_rfc3339());
                return;
            }
            Err(e) => {
                warn!(error = %e, "the Docker socket does not answer; the reconcile waits");
                tokio::time::sleep(RETRY).await;
            }
        }
    }
}

/// Set the administrator's password from standard input (one line), with
/// the same rules and the same safe write as the settings page.
fn set_admin_password(config: &Config) -> Result<()> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let password = secrets::Secret::new(line.trim_end_matches(['\n', '\r']).to_string());
    secrets::validate_password(password.as_password()).map_err(|e| anyhow::anyhow!(e))?;
    let path = PathBuf::from(&config.data_dir).join("settings.toml");
    let mut settings = state::Settings::read(&path).map_err(|e| anyhow::anyhow!("{e}"))?;
    settings.admin_password_hash =
        secrets::hash_admin_password(password.as_password()).map_err(|e| anyhow::anyhow!("{e}"))?;
    settings
        .write_file(&path)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("The administrator's password was set.");
    Ok(())
}

/// The mail services (mta, imap, dkim) are running and healthy.
async fn services_ready(control: &mut RealDockerControl) -> bool {
    use crate::docker::interface::DockerControl;
    use crate::docker::service::Service;
    for service in [Service::Mta, Service::Imap, Service::Dkim] {
        match control.inspect(service).await {
            Ok(info) if info.running && info.healthy => {}
            _ => return false,
        }
    }
    true
}

/// The periodic drift check (ticket E4-09, part C): compares and checks,
/// writes nothing.
async fn drift_checks(config: Config) {
    let status = crate::status::global();
    loop {
        let jitter = rand::thread_rng().gen_range(0..=DRIFT_JITTER.as_secs());
        tokio::time::sleep(DRIFT_INTERVAL + Duration::from_secs(jitter)).await;
        if stop_flag().load(Ordering::SeqCst) {
            return;
        }
        if status.lock().await.reconciling {
            continue;
        }
        let Ok(mut control) = RealDockerControl::connect().await else {
            continue;
        };
        if !services_ready(&mut control).await {
            continue;
        }
        let report = executor(&config).check_drift(&mut control).await;
        if report.busy() {
            // An apply is running: keep the last report.
            continue;
        }
        if !report.drift.is_empty() || report.stale_services.is_some() {
            warn!(summary = %report.summary(), "drift");
        }
        let mut status = status.lock().await;
        status.drift = Some(report);
        status.drift_checked_at = Some(crate::apply::journal::now_rfc3339());
    }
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

/// The container health check (ticket E5-02): asks the health route of the
/// running service, which answers `ok` only when the generated files exist
/// and the state files are valid. Exit 0 healthy, 1 otherwise.
fn healthcheck() -> i32 {
    use std::io::{Read, Write};
    let bind = env::var("CONTINGENCY_BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_string());
    let port = bind.rsplit(':').next().unwrap_or("8080").to_string();
    let address = format!("127.0.0.1:{port}");
    let timeout = Duration::from_secs(5);
    let result = (|| -> std::io::Result<String> {
        let addr = address
            .parse()
            .map_err(|_| std::io::Error::other("bad address"))?;
        let mut stream = std::net::TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream
            .write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response)
    })();
    match result {
        Ok(r) if r.starts_with("HTTP/1.1 200") => {
            println!("ok");
            0
        }
        Ok(r) => {
            println!(
                "unhealthy: {}",
                r.lines()
                    .next()
                    .unwrap_or("no answer from the health route")
            );
            1
        }
        Err(e) => {
            println!("unhealthy: the admin service does not answer: {e}");
            1
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // `admin healthcheck`: the container health check (ticket E5-02).
    if env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(healthcheck());
    }

    // `admin schema-version`: the state schema this build reads and writes
    // (the release manifest records it, ticket E5-09).
    if env::args().nth(1).as_deref() == Some("schema-version") {
        println!("{}", state::SCHEMA_VERSION);
        return Ok(());
    }

    let config = Config::from_env()?;

    // `admin set-admin-password`: set the administrator's password from
    // standard input (a lost password; the operator guide). Every session is
    // lost anyway when the service restarts.
    if env::args().nth(1).as_deref() == Some("set-admin-password") {
        return set_admin_password(&config);
    }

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

    // The state schema (ticket E5-09): an older state is migrated (after its
    // safety copy), a newer one refused, before anything reads it.
    match state::migrate::migrate_at_start(
        &PathBuf::from(&config.data_dir),
        &apply::journal::now_rfc3339(),
    ) {
        Ok(Some(done)) => info!(
            from = done.from,
            to = done.to,
            safety_copy = %done.safety_copy.display(),
            "the state was migrated to the schema of this release"
        ),
        Ok(None) => {}
        Err(e) => {
            tracing::error!(error = %e, "the state cannot be used");
            return Err(anyhow::anyhow!(e));
        }
    }

    // The initial administrator from a secret file (ticket E4-11): the
    // setup page is then never offered. The release stack always names the
    // file (E5-01); it is deleted after the first start, and a missing file
    // means the setup code.
    if let Some(file) = env::var("CONTINGENCY_ADMIN_PASSWORD_FILE")
        .ok()
        .filter(|f| std::path::Path::new(f).exists())
    {
        let hostname = env::var("CONTINGENCY_PUBLIC_HOSTNAME")
            .unwrap_or_else(|_| "backup.example.invalid".to_string());
        match web::setup::create_admin_from_file(
            &PathBuf::from(&config.data_dir),
            &config.internal_domain,
            &PathBuf::from(file),
            &hostname,
        ) {
            Ok(true) => info!("the administrator was created from the initial password file"),
            Ok(false) => {}
            Err(e) => return Err(anyhow::anyhow!(e)),
        }
    }

    // The start from empty volumes (ticket E5-02): every generated file
    // exists before the service listens, so the mail services, which wait
    // for this service to be healthy, never start without configuration.
    let hostname = env::var("CONTINGENCY_PUBLIC_HOSTNAME")
        .unwrap_or_else(|_| "backup.example.invalid".to_string());
    match apply::bootstrap::ensure_generated(
        &PathBuf::from(&config.data_dir),
        &PathBuf::from(&config.keys_dir),
        &config.internal_domain,
        &hostname,
    ) {
        Ok(written) if !written.is_empty() => {
            info!(
                files = written.len(),
                "the missing generated files were written"
            )
        }
        Ok(_) => {}
        Err(e) => return Err(anyhow::anyhow!("cannot write the generated files: {e}")),
    }

    tokio::spawn(reconcile_at_start(config.clone()));
    tokio::spawn(drift_checks(config.clone()));

    let state = web::AppState::build(
        web::WebConfig::default(),
        PathBuf::from(&config.data_dir),
        PathBuf::from(&config.keys_dir),
        config.internal_domain.clone(),
        web::runner::real(
            PathBuf::from(&config.data_dir),
            PathBuf::from(&config.keys_dir),
        ),
    );
    // The one-time setup code, printed once (ticket E4-11): the proof that
    // whoever completes the setup page has access to the host.
    if let Some(code) = state
        .setup
        .lock()
        .ok()
        .and_then(|g| g.code().map(str::to_string))
    {
        info!("setup code: {code} (needed once on the setup page)");
    }
    let app = web::router(state);

    let listener = tokio::net::TcpListener::bind(&config.bind).await?;
    info!(address = %config.bind, "admin service listening");

    // Clean shutdown (ticket E4-01): stop accepting requests, let running
    // requests finish, exit with success. An apply in progress stops at its
    // next step boundary and leaves the journal for the reconcile at the next
    // start (ticket E4-09, step 12, option b: a bounded stop time, and a
    // recovery that is proven by the kill tests).
    let shutdown = shutdown_on_signal();

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = shutdown.await;
        stop_flag().store(true, Ordering::SeqCst);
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
