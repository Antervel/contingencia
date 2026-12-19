// Whole-stack tests for the apply pipeline (tickets E4-07
// and E4-08 acceptance): run the pipeline against the
// running compose stack through the real Docker control,
// writing into the same `config` and `dkim-keys` volumes
// the mta, imap and dkim services read.
//
// They run inside the `stack-test` container of the
// compose file (profile "stacktest"), which mounts the two
// volumes and the Docker socket and sets
// CONTINGENCY_DATA_DIR and CONTINGENCY_KEYS_DIR:
//
//   docker compose --profile stacktest run --rm stack-test
//
// They are ignored in the normal unit test run and must
// run one at a time (they share one stack).

use crate::apply::exec::pipeline::Executor;
use crate::apply::exec::result::ApplyResult;
use crate::apply::keys::{key_paths, signing_keys};
use crate::apply::plan::StateSet;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::real::RealDockerControl;
use crate::docker::service::Service;
use crate::render;
use crate::state::{Domain, Mail, Mailbox, Settings};
use base64::Engine;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const NEW_DOMAIN: &str = "new.test";
const NEW_USER: &str = "eve";
const NEW_PASSWORD: &str = "stack-test-Passw0rd";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("CONTINGENCY_DATA_DIR").expect("CONTINGENCY_DATA_DIR"))
}

fn keys_dir() -> PathBuf {
    PathBuf::from(std::env::var("CONTINGENCY_KEYS_DIR").expect("CONTINGENCY_KEYS_DIR"))
}

fn executor() -> Executor {
    Executor::new(data_dir()).with_keys_dir(keys_dir())
}

fn reference_state() -> StateSet {
    let settings = Settings::from_toml(
        &fs::read_to_string(repo_root().join("reference/state/settings.example.toml")).unwrap(),
    )
    .unwrap();
    let mail = Mail::from_toml(
        &fs::read_to_string(repo_root().join("reference/state/mail.example.toml")).unwrap(),
    )
    .unwrap();
    StateSet { settings, mail }
}

fn with_mailbox(state: &StateSet, domain: &str, local_part: &str) -> StateSet {
    let mailbox = Mailbox {
        local_part: local_part.to_string(),
        password_hash: crate::secrets::hash_mailbox_password(NEW_PASSWORD).unwrap(),
    };
    let mail = state
        .mail
        .add_mailbox(&state.settings, domain, mailbox)
        .unwrap();
    StateSet {
        settings: state.settings.clone(),
        mail,
    }
}

fn with_new_domain(state: &StateSet) -> StateSet {
    let domain = Domain {
        domain: NEW_DOMAIN.to_string(),
        enabled: true,
        catch_all: false,
        mailboxes: vec![Mailbox {
            local_part: NEW_USER.to_string(),
            password_hash: crate::secrets::hash_mailbox_password(NEW_PASSWORD).unwrap(),
        }],
    };
    let mail = state.mail.add_domain(&state.settings, domain).unwrap();
    StateSet {
        settings: state.settings.clone(),
        mail,
    }
}

async fn connect() -> RealDockerControl {
    let control = RealDockerControl::connect()
        .await
        .expect("the Docker socket must be reachable from the stack-test container");
    assert!(control.connected().await);
    control
}

/// Put the stack in the given state: write its rendered
/// files into the config volume (the keys of the keys
/// volume included), reload the mail server and restart
/// the signer so both read them, and remove the key of the
/// test domain left by an earlier run.
async fn reset_stack(control: &mut RealDockerControl, state: &StateSet) {
    let new_key_dir = keys_dir().join(NEW_DOMAIN);
    if new_key_dir.exists() {
        fs::remove_dir_all(&new_key_dir).unwrap();
    }
    let keys = signing_keys(state, &keys_dir());
    let set = render::render_set(&state.settings, &state.mail, &keys);
    for file in &set.files {
        let path = data_dir().join(&file.path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &file.content).unwrap();
    }
    let _ = fs::remove_file(data_dir().join(crate::apply::delete::PENDING_FILE_NAME));
    state
        .settings
        .write_file(&data_dir().join("settings.toml"))
        .unwrap();
    state
        .mail
        .write_file(&data_dir().join("mail.toml"), &state.settings)
        .unwrap();
    let reload = control
        .run_command(Service::Mta, KnownCommand::Reload, &[], None)
        .await
        .unwrap();
    assert_eq!(reload.exit_code, 0, "postfix reload: {}", reload.stderr);
    control
        .restart(Service::Dkim, true, Duration::from_secs(60))
        .await
        .expect("dkim restart");
}

/// Every rendered file of the state is live in the config
/// volume, byte for byte.
fn assert_live_files_match(state: &StateSet) {
    let keys = signing_keys(state, &keys_dir());
    let set = render::render_set(&state.settings, &state.mail, &keys);
    for file in &set.files {
        let live = fs::read_to_string(data_dir().join(&file.path))
            .unwrap_or_else(|e| panic!("live file {} missing: {e}", file.path));
        assert_eq!(
            live, file.content,
            "live file {} differs from the render",
            file.path
        );
    }
}

#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_add_mailbox() {
    let mut control = connect().await;
    let old = reference_state();
    reset_stack(&mut control, &old).await;
    let new = with_mailbox(&old, "client.test", "dave");

    let start = Instant::now();
    let result = executor().apply(&mut control, old, new.clone()).await;
    println!("apply (add mailbox) took {:?}", start.elapsed());

    assert_eq!(result, ApplyResult::AppliedAndVerified);
    assert_live_files_match(&new);
    // The state files are the commit point.
    let committed = fs::read_to_string(data_dir().join("mail.toml")).unwrap();
    assert!(committed.contains("dave"));
}

#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_add_domain_creates_a_key_the_signer_uses() {
    let mut control = connect().await;
    let old = reference_state();
    reset_stack(&mut control, &old).await;
    let new = with_new_domain(&old);

    let start = Instant::now();
    let result = executor().apply(&mut control, old, new.clone()).await;
    println!("apply (add domain) took {:?}", start.elapsed());
    assert_eq!(result, ApplyResult::AppliedAndVerified);

    // The key is in the keys volume, under the name the
    // key table gives the signer.
    let (private_key, record) = key_paths(&keys_dir(), NEW_DOMAIN);
    assert!(private_key.is_file(), "{} missing", private_key.display());
    assert!(record.is_file(), "{} missing", record.display());
    // Readable by the signer's group, by no one else.
    assert_eq!(file_mode(&private_key), 0o640);
    let keytable = fs::read_to_string(data_dir().join("generated/dkim/keytable")).unwrap();
    let expected_line = format!(
        "{NEW_DOMAIN}:{}:/keys/{NEW_DOMAIN}/{NEW_DOMAIN}.key",
        new.settings.dkim_selector
    );
    assert!(
        keytable.contains(&expected_line),
        "key table does not name the new key:\n{keytable}"
    );
    assert_live_files_match(&new);

    // The restarted signer signs the new domain's mail:
    // send as the new mailbox through submission and read
    // the copy the sink received.
    let subject = format!("stacktest-{}", unique());
    smtp_submit(
        &format!("{NEW_USER}@{NEW_DOMAIN}"),
        NEW_PASSWORD,
        "bob@client.test",
        &subject,
    );
    let raw = wait_for_sink_message(&subject);
    // The DKIM-Signature header, unfolded (its first line
    // and the continuation lines that start with space).
    let mut lines = raw
        .lines()
        .skip_while(|l| !l.starts_with("DKIM-Signature:"));
    let first = lines
        .next()
        .unwrap_or_else(|| panic!("no DKIM signature on the sent message:\n{raw}"));
    let signature: String = std::iter::once(first)
        .chain(lines.take_while(|l| l.starts_with(' ') || l.starts_with('\t')))
        .collect::<Vec<_>>()
        .join("")
        .split_whitespace()
        .collect();
    assert!(
        signature.contains(&format!("d={NEW_DOMAIN};")),
        "signature is not for {NEW_DOMAIN}: {signature}"
    );
    assert!(
        signature.contains(&format!("s={};", new.settings.dkim_selector)),
        "signature selector is not {}: {signature}",
        new.settings.dkim_selector
    );
}

#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_remove_domain_deletes_its_key() {
    let mut control = connect().await;
    let base = reference_state();
    reset_stack(&mut control, &base).await;
    // First add the domain (creates the key), then remove it.
    let with_domain = with_new_domain(&base);
    let added = executor()
        .apply(&mut control, base.clone(), with_domain.clone())
        .await;
    assert_eq!(added, ApplyResult::AppliedAndVerified);
    assert!(keys_dir().join(NEW_DOMAIN).is_dir());

    let result = executor()
        .apply(&mut control, with_domain, base.clone())
        .await;
    assert_eq!(result, ApplyResult::AppliedAndVerified);
    assert!(
        !keys_dir().join(NEW_DOMAIN).exists(),
        "the key folder of the removed domain is still there"
    );
    assert_live_files_match(&base);
}

#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_remove_mailbox_deletes_its_mail() {
    let mut control = connect().await;
    let base = reference_state();
    let with_dave = with_mailbox(&base, "client.test", "dave");
    reset_stack(&mut control, &with_dave).await;

    // Mail for dave: the copy lands in dave's mailbox
    // folder, the original is relayed to the sink.
    let subject = format!("stacktest-{}", unique());
    smtp_send("sender@example.invalid", "dave@client.test", &subject);
    wait_for_sink_message(&subject);
    std::thread::sleep(Duration::from_secs(2));

    let result = executor()
        .apply(&mut control, with_dave, base.clone())
        .await;
    // AppliedWithWarnings would mean the delete-mailbox
    // helper did not find or could not delete the folder.
    assert_eq!(result, ApplyResult::AppliedAndVerified);
    let pending = fs::read_to_string(data_dir().join(crate::apply::delete::PENDING_FILE_NAME))
        .unwrap_or_default();
    assert!(
        pending.trim().is_empty(),
        "pending deletions left: {pending}"
    );
    assert_live_files_match(&base);
}

// ---------------------------------------------------------------------
// Minimal SMTP and sink (Mailpit API) clients.
// ---------------------------------------------------------------------

fn unique() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

struct Smtp {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Smtp {
    fn connect(addr: &str) -> Self {
        let stream = TcpStream::connect(addr).unwrap_or_else(|e| panic!("connect {addr}: {e}"));
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut smtp = Self {
            reader: BufReader::new(stream.try_clone().unwrap()),
            writer: stream,
        };
        smtp.expect(220);
        smtp
    }

    /// Read one (possibly multi-line) reply and check its code.
    fn expect(&mut self, code: u16) -> String {
        let mut reply = String::new();
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).unwrap();
            reply.push_str(&line);
            if line.len() < 4 || line.as_bytes()[3] != b'-' {
                break;
            }
        }
        assert!(
            reply.starts_with(&code.to_string()),
            "expected {code}, got: {reply}"
        );
        reply
    }

    fn command(&mut self, line: &str, code: u16) -> String {
        self.writer
            .write_all(format!("{line}\r\n").as_bytes())
            .unwrap();
        self.expect(code)
    }

    fn message(&mut self, from: &str, to: &str, subject: &str) {
        self.command(&format!("MAIL FROM:<{from}>"), 250);
        self.command(&format!("RCPT TO:<{to}>"), 250);
        self.command("DATA", 354);
        let body = format!(
            "From: <{from}>\r\nTo: <{to}>\r\nSubject: {subject}\r\n\r\nwhole-stack test\r\n.\r\n"
        );
        self.writer.write_all(body.as_bytes()).unwrap();
        self.expect(250);
        self.command("QUIT", 221);
    }
}

/// Send through authenticated submission (port 587).
fn smtp_submit(user: &str, password: &str, to: &str, subject: &str) {
    let mut smtp = Smtp::connect("mta:587");
    smtp.command("EHLO stack-test", 250);
    let token = base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{password}"));
    smtp.command(&format!("AUTH PLAIN {token}"), 235);
    smtp.message(user, to, subject);
}

/// Send as an outside sender (port 25).
fn smtp_send(from: &str, to: &str, subject: &str) {
    let mut smtp = Smtp::connect("mta:25");
    smtp.command("EHLO stack-test", 250);
    smtp.message(from, to, subject);
}

fn http_get(path: &str) -> String {
    let mut stream = TcpStream::connect("main:8025").expect("connect to the sink API");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.0\r\nHost: main\r\n\r\n").as_bytes())
        .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default()
}

/// Wait until the sink has the message with the subject
/// and return its raw source.
fn wait_for_sink_message(subject: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let found = http_get(&format!("/api/v1/search?query=subject:{subject}"));
        if let Some(start) = found.find("\"ID\":\"") {
            let rest = &found[start + 6..];
            let id = &rest[..rest.find('"').unwrap()];
            return http_get(&format!("/api/v1/message/{id}/raw")).replace("\r\n", "\n");
        }
        assert!(
            Instant::now() < deadline,
            "the sink never received the message {subject}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn file_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}
