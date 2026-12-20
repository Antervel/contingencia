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

use crate::apply::exec::pipeline::{Break, Executor};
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

    assert!(result.is_applied_and_verified(), "{result:?}");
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
    assert!(result.is_applied_and_verified(), "{result:?}");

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
    assert!(added.is_applied_and_verified(), "{added:?}");
    assert!(keys_dir().join(NEW_DOMAIN).is_dir());

    let result = executor()
        .apply(&mut control, with_domain, base.clone())
        .await;
    assert!(result.is_applied_and_verified(), "{result:?}");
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
    assert!(result.is_applied_and_verified(), "{result:?}");
    let pending = fs::read_to_string(data_dir().join(crate::apply::delete::PENDING_FILE_NAME))
        .unwrap_or_default();
    assert!(
        pending.trim().is_empty(),
        "pending deletions left: {pending}"
    );
    assert_live_files_match(&base);
}

/// The same local part in two domains: each copy lands in its own
/// mailbox (the delivery name carries the domain, reference/FORMAT.md).
/// Before the `^` names were restored, both domains shared one delivery
/// name and one mailbox received the other's copies.
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_same_local_part_in_two_domains_keeps_copies_apart() {
    let mut control = connect().await;
    let base = reference_state();
    reset_stack(&mut control, &base).await;
    let twins = with_mailbox(
        &with_mailbox(&base, "client.test", "twin"),
        "other.test",
        "twin",
    );
    let result = executor().apply(&mut control, base, twins.clone()).await;
    assert!(result.is_applied_and_verified(), "{result:?}");

    let client_subject = format!("stacktest-client-{}", unique());
    let other_subject = format!("stacktest-other-{}", unique());
    smtp_send(
        "sender@example.invalid",
        "twin@client.test",
        &client_subject,
    );
    smtp_send("sender@example.invalid", "twin@other.test", &other_subject);
    wait_for_sink_message(&client_subject);
    wait_for_sink_message(&other_subject);
    std::thread::sleep(Duration::from_secs(2));

    for (user, own, foreign) in [
        ("twin@client.test", &client_subject, &other_subject),
        ("twin@other.test", &other_subject, &client_subject),
    ] {
        let mut imap = Imap::login(user, NEW_PASSWORD);
        assert_eq!(imap.count_subject(own), 1, "{user} must hold its own copy");
        assert_eq!(
            imap.count_subject(foreign),
            0,
            "{user} must not hold the other copy"
        );
    }

    reset_stack(&mut control, &twins).await;
    let result = executor()
        .apply(&mut control, twins, reference_state())
        .await;
    assert!(result.is_applied_and_verified(), "{result:?}");
}

/// Deliberate breaks on the real stack (ticket E4-08, step 4): each
/// leaves the live system out of line with the state the apply claims.
/// The verification must detect it, and the rollback must bring back
/// the previous state and verify it.
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_deliberate_breaks_are_rolled_back() {
    let mut control = connect().await;
    let base = reference_state();
    let breaks = [
        (Break::SkipMtaReload, false),
        (
            Break::WrongTableValue {
                file: "generated/postfix/recipient_bcc".to_string(),
                key: "dave@client.test".to_string(),
                value: "alice^client.test@copies.invalid".to_string(),
            },
            false,
        ),
        (
            Break::DropUser {
                user: "dave@client.test".to_string(),
            },
            false,
        ),
        (Break::SkipSignerRestart, true),
        (Break::BrokenSignerConfig, true),
    ];
    for (b, new_domain) in breaks {
        reset_stack(&mut control, &base).await;
        let new = if new_domain {
            with_new_domain(&base)
        } else {
            with_mailbox(&base, "client.test", "dave")
        };
        let mut executor = executor();
        executor.breaks = vec![b.clone()];
        let start = Instant::now();
        let result = executor.apply(&mut control, base.clone(), new).await;
        println!("{b:?}: {result} ({:?})", start.elapsed());
        match result {
            ApplyResult::FailedAndRolledBack { .. } => {}
            other => panic!("{b:?}: expected rolled back and verified, got {other:?}"),
        }
        assert_live_files_match(&base);
        assert!(
            !keys_dir().join(NEW_DOMAIN).exists(),
            "{b:?}: the key created by the rolled-back apply must be removed"
        );
    }
}

/// The key files of a domain that has existed since the start never
/// change (ticket E4-08, step 10, hypothesis A6): not by re-applying
/// the same state, not by adding, removing and re-adding another
/// domain, and not by applying after a restart.
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_long_lived_keys_never_change() {
    let mut control = connect().await;
    let base = reference_state();
    reset_stack(&mut control, &base).await;
    let key_files = |dir: &Path| -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        for domain in ["client.test", "other.test"] {
            let (key, record) = key_paths(dir, domain);
            for path in [key, record] {
                if let Ok(content) = fs::read(&path) {
                    files.push((path, content));
                }
            }
        }
        files
    };
    let before = key_files(&keys_dir());
    assert!(!before.is_empty(), "the reference keys must exist");

    let with_new = with_new_domain(&base);
    let steps: [(&StateSet, &StateSet); 5] = [
        (&base, &base),
        (&base, &with_new),
        (&with_new, &base),
        (&base, &with_new),
        (&with_new, &base),
    ];
    for (old, new) in steps {
        let result = executor()
            .apply(&mut control, old.clone(), new.clone())
            .await;
        assert!(
            result.is_applied_and_verified() || result == ApplyResult::NothingToDo,
            "{result:?}"
        );
        assert_eq!(key_files(&keys_dir()), before, "a long-lived key changed");
    }
    control
        .restart(Service::Dkim, true, Duration::from_secs(60))
        .await
        .expect("dkim restart");
    let result = executor().apply(&mut control, base.clone(), base).await;
    assert_eq!(result, ApplyResult::NothingToDo);
    assert_eq!(key_files(&keys_dir()), before, "a long-lived key changed");
}

/// The time and the number of container commands of an apply that adds
/// 10, 100 and 1000 mailboxes, with their passwords (ticket E4-08,
/// step 2, hypothesis A11 part).
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_verify_timing() {
    let mut control = connect().await;
    let base = reference_state();
    let hash = crate::secrets::hash_mailbox_password(NEW_PASSWORD).unwrap();
    // The epic's limit is 1000 mailboxes in all: the last round fills the
    // installation up to it.
    let existing: usize = base.mail.domains.iter().map(|d| d.mailboxes.len()).sum();
    for count in [10usize, 100, 1000 - existing] {
        reset_stack(&mut control, &base).await;
        let mut new = base.clone();
        let domain = new
            .mail
            .domains
            .iter_mut()
            .find(|d| d.domain == "other.test")
            .unwrap();
        let mut logins = Vec::new();
        for i in 0..count {
            let local_part = format!("bulk{i:04}");
            domain.mailboxes.push(Mailbox {
                local_part: local_part.clone(),
                password_hash: hash.clone(),
            });
            logins.push(crate::apply::verify::Login {
                user: format!("{local_part}@other.test"),
                password: crate::secrets::Secret::new(NEW_PASSWORD),
            });
        }
        let mut counting = Counting {
            inner: &mut control,
            commands: 0,
        };
        let start = Instant::now();
        let result = executor()
            .apply_with_logins(&mut counting, base.clone(), new.clone(), &logins)
            .await;
        let elapsed = start.elapsed();
        let commands = counting.commands;
        println!("{count} mailboxes: {result} in {elapsed:?}, {commands} container commands");
        assert!(result.is_applied_and_verified(), "{result:?}");
        // Back to the reference state for the next round.
        let result = executor().apply(&mut control, new, base.clone()).await;
        assert!(result.is_applied_and_verified(), "{result:?}");
    }
}

/// A control layer that counts the container commands it runs.
struct Counting<'a> {
    inner: &'a mut RealDockerControl,
    commands: usize,
}

impl DockerControl for Counting<'_> {
    async fn run_command(
        &mut self,
        service: Service,
        command: KnownCommand,
        validated_args: &[String],
        stdin: Option<String>,
    ) -> Result<crate::docker::error::CommandOutput, crate::docker::error::ControlError> {
        self.commands += 1;
        self.inner
            .run_command(service, command, validated_args, stdin)
            .await
    }

    async fn restart(
        &mut self,
        service: Service,
        wait_healthy: bool,
        timeout: Duration,
    ) -> Result<(), crate::docker::error::ControlError> {
        self.inner.restart(service, wait_healthy, timeout).await
    }

    async fn inspect(
        &mut self,
        service: Service,
    ) -> Result<crate::docker::interface::ServiceInfo, crate::docker::error::ControlError> {
        self.inner.inspect(service).await
    }

    async fn read_logs(
        &mut self,
        service: Service,
        max_lines: usize,
    ) -> Result<String, crate::docker::error::ControlError> {
        self.inner.read_logs(service, max_lines).await
    }
}

// ---------------------------------------------------------------------
// Kill tests on the real stack (ticket E4-09, part D).
//
// The apply runs in a child process (this test binary, running the
// ignored test `stack_child_apply`), so it can really be killed: at a
// step boundary by the failpoints build (CONTINGENCY_FAILPOINT, exit
// 137), or at a random moment by SIGKILL. The parent then reconciles,
// as the service does at its next start, and checks the result.
// ---------------------------------------------------------------------

/// The changes the kill tests apply, by name.
fn change(name: &str) -> (StateSet, StateSet) {
    let base = reference_state();
    match name {
        "add-mailbox" => {
            let new = with_mailbox(&base, "client.test", "dave");
            (base, new)
        }
        "add-domain" => {
            let new = with_new_domain(&base);
            (base, new)
        }
        "remove-domain" => {
            let old = with_new_domain(&base);
            (old, base)
        }
        other => panic!("unknown change {other}"),
    }
}

/// The child: run one apply of the change named in
/// CONTINGENCY_CHILD_CHANGE. Only run by the kill tests.
#[tokio::test]
#[ignore = "child process of the kill tests"]
async fn stack_child_apply() {
    let Ok(name) = std::env::var("CONTINGENCY_CHILD_CHANGE") else {
        return;
    };
    // The exact states the parent expects (a new mailbox's password hash
    // has a random salt, so building them again here would differ).
    let _ = name;
    let (old, new) = (read_shared("old"), read_shared("new"));
    let mut control = connect().await;
    let result = executor().apply(&mut control, old, new).await;
    println!("child apply: {result}");
}

/// The folder through which the parent gives the child its states.
const SHARED_STATES: &str = "/tmp/kill-test-states";

/// Give the child the old and the new state of a change.
fn share_states(old: &StateSet, new: &StateSet) {
    fs::create_dir_all(SHARED_STATES).unwrap();
    for (name, state) in [("old", old), ("new", new)] {
        let dir = Path::new(SHARED_STATES);
        fs::write(
            dir.join(format!("{name}-settings.toml")),
            state.settings.to_canonical(),
        )
        .unwrap();
        fs::write(
            dir.join(format!("{name}-mail.toml")),
            state.mail.to_canonical(),
        )
        .unwrap();
    }
}

fn read_shared(name: &str) -> StateSet {
    let dir = Path::new(SHARED_STATES);
    StateSet {
        settings: Settings::read(&dir.join(format!("{name}-settings.toml"))).unwrap(),
        mail: Mail::read(&dir.join(format!("{name}-mail.toml"))).unwrap(),
    }
}

/// Start the child apply.
fn spawn_child(name: &str, failpoint: Option<&str>) -> std::process::Child {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "apply::exec::real_tests::stack_child_apply",
        ])
        .env("CONTINGENCY_CHILD_CHANGE", name)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match failpoint {
        Some(step) => command.env("CONTINGENCY_FAILPOINT", step),
        None => command.env_remove("CONTINGENCY_FAILPOINT"),
    };
    command.spawn().expect("start the child apply")
}

/// The keys of the domains that exist in both states.
fn long_lived_keys() -> Vec<Vec<u8>> {
    ["client.test", "other.test"]
        .iter()
        .flat_map(|d| {
            let (key, record) = key_paths(&keys_dir(), d);
            [fs::read(key).unwrap(), fs::read(record).unwrap()]
        })
        .collect()
}

/// After a kill, the reconcile (as at the next start) must leave the
/// system consistent with the old or the new state.
async fn reconcile_and_check(
    control: &mut RealDockerControl,
    old: &StateSet,
    new: &StateSet,
    keys_before: &[Vec<u8>],
    what: &str,
) -> &'static str {
    use crate::apply::exec::pipeline::{state_id, STAGING_PREFIX};
    use crate::apply::reconcile::current_state_id;
    let report = executor().reconcile(control).await;
    assert!(report.consistent(), "{what}: {report:?}");
    let on_disk = current_state_id(&data_dir());
    let outcome = if on_disk == Some(state_id(new)) {
        "new state (committed)"
    } else if on_disk == Some(state_id(old)) {
        "old state (not committed)"
    } else {
        panic!("{what}: the state is neither the old nor the new one");
    };
    let check = executor().check_drift(control).await;
    assert!(
        check.drift.is_empty() && check.stale_services.is_none(),
        "{what}: still drifting: {check:?}"
    );
    assert_eq!(
        long_lived_keys(),
        keys_before,
        "{what}: a long-lived key changed"
    );
    let leftovers: Vec<String> = fs::read_dir(data_dir())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(STAGING_PREFIX) || n.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{what}: leftovers {leftovers:?}");
    outcome
}

/// The kill matrix on the real stack (hypothesis A5): the child apply is
/// killed at every step boundary of each change.
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_kill_matrix() {
    let mut control = connect().await;
    for name in ["add-mailbox", "add-domain", "remove-domain"] {
        let (old, new) = change(name);
        share_states(&old, &new);
        reset_stack(&mut control, &old).await;
        let status = spawn_child(name, None).wait().unwrap();
        assert!(status.success(), "{name}: the clean child apply failed");
        let last = executor().journal.last_apply().unwrap().unwrap();
        assert!(last.committed(), "{name}: the clean apply did not commit");
        let mut steps: Vec<String> = Vec::new();
        for record in last.records {
            if let crate::apply::journal::Event::StepBegin(step) = record.event {
                if !steps.contains(&step) {
                    steps.push(step);
                }
            }
        }
        for step in &steps {
            reset_stack(&mut control, &old).await;
            let keys_before = long_lived_keys();
            let status = spawn_child(name, Some(step)).wait().unwrap();
            assert_eq!(status.code(), Some(137), "{name}: not killed at {step}");
            let what = format!("{name} killed at {step}");
            let outcome = reconcile_and_check(&mut control, &old, &new, &keys_before, &what).await;
            println!("{name}\t{step}\t{outcome}");
        }
    }
    reset_stack(&mut control, &reference_state()).await;
}

/// External kills (ticket E4-09, step 11): the child apply is killed with
/// SIGKILL at a random moment, CONTINGENCY_KILL_ITERATIONS times (default
/// 100), alternating the changes.
#[tokio::test]
#[ignore = "whole-stack test: run in the stack-test container"]
async fn stack_random_kills() {
    use rand::Rng;
    let iterations: usize = std::env::var("CONTINGENCY_KILL_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let mut control = connect().await;
    let names = ["add-mailbox", "add-domain", "remove-domain"];
    // How long a clean apply of each change takes.
    let mut durations = Vec::new();
    for name in names {
        let (old, new) = change(name);
        share_states(&old, &new);
        reset_stack(&mut control, &old).await;
        let start = Instant::now();
        assert!(spawn_child(name, None).wait().unwrap().success());
        durations.push(start.elapsed());
    }
    let mut outcomes = std::collections::BTreeMap::new();
    for i in 0..iterations {
        let n = i % names.len();
        let (old, new) = change(names[n]);
        share_states(&old, &new);
        reset_stack(&mut control, &old).await;
        let keys_before = long_lived_keys();
        let delay = rand::thread_rng().gen_range(0..=durations[n].as_millis() as u64);
        let mut child = spawn_child(names[n], None);
        std::thread::sleep(Duration::from_millis(delay));
        let _ = child.kill();
        let _ = child.wait();
        let what = format!("{} killed after {delay} ms (iteration {i})", names[n]);
        let outcome = reconcile_and_check(&mut control, &old, &new, &keys_before, &what).await;
        println!("{}\t{delay}\t{outcome}", names[n]);
        *outcomes.entry((names[n], outcome)).or_insert(0) += 1;
    }
    println!("{iterations} kills: {outcomes:?}");
    reset_stack(&mut control, &reference_state()).await;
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

/// A minimal IMAP client: log in and count the messages with a subject.
struct Imap {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    tag: u32,
}

impl Imap {
    fn login(user: &str, password: &str) -> Self {
        let stream = TcpStream::connect("imap:143").expect("connect to imap");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut imap = Self {
            reader: BufReader::new(stream.try_clone().unwrap()),
            writer: stream,
            tag: 0,
        };
        let mut greeting = String::new();
        imap.reader.read_line(&mut greeting).unwrap();
        imap.command(&format!("LOGIN \"{user}\" \"{password}\""));
        imap.command("SELECT INBOX");
        imap
    }

    /// Send a command and return its untagged lines; the command must
    /// succeed.
    fn command(&mut self, line: &str) -> Vec<String> {
        self.tag += 1;
        let tag = format!("t{}", self.tag);
        self.writer
            .write_all(
                format!(
                    "{tag} {line}
"
                )
                .as_bytes(),
            )
            .unwrap();
        let mut untagged = Vec::new();
        loop {
            let mut reply = String::new();
            self.reader.read_line(&mut reply).unwrap();
            if let Some(status) = reply.strip_prefix(&format!("{tag} ")) {
                assert!(status.starts_with("OK"), "IMAP {line}: {status}");
                return untagged;
            }
            untagged.push(reply);
        }
    }

    fn count_subject(&mut self, subject: &str) -> usize {
        self.command(&format!("SEARCH SUBJECT \"{subject}\""))
            .iter()
            .filter_map(|l| l.strip_prefix("* SEARCH"))
            .map(|ids| ids.split_whitespace().count())
            .sum()
    }
}

fn file_mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}
