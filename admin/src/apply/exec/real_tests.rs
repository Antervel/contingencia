// Real-stack tests for the apply pipeline (ticket E4-07
// acceptance): run the pipeline against the prototype
// stack through the real Docker control. These tests
// are skipped when the Docker socket is not reachable.

use crate::apply::exec::pipeline::Executor;
use crate::apply::exec::result::ApplyResult;
use crate::apply::plan::StateSet;
use crate::docker::real::RealDockerControl;
use crate::render;
use crate::state::{Mail, Settings};
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn load_old_state() -> StateSet {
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

fn add_dave(state: StateSet) -> StateSet {
    // The small change of the real-stack tests: add one
    // mailbox (dave) to the client.test domain.
    let mailbox = state
        .mail
        .domains
        .iter()
        .find(|d| d.domain == "client.test")
        .expect("client.test domain")
        .mailboxes
        .iter()
        .find(|m| m.local_part == "alice")
        .expect("alice mailbox")
        .clone();
    let mut dave = mailbox;
    dave.local_part = "dave".to_string();
    let mail = state
        .mail
        .add_mailbox(&state.settings, "client.test", dave)
        .unwrap();
    StateSet {
        settings: state.settings,
        mail,
    }
}

fn write_live_files(volume_root: &Path, state: &StateSet) {
    let set = render::render_set(&state.settings, &state.mail, &[]);
    for file in &set.files {
        let path = volume_root.join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, &file.content).unwrap();
    }
}

#[tokio::test]
async fn real_stack_apply_add_mailbox() {
    // Skip when the prototype stack is not available.
    let mut control = match RealDockerControl::connect().await {
        Ok(c) => c,
        Err(_) => return,
    };
    if !control.connected().await {
        return;
    }
    let repo = repo_root();
    let old = load_old_state();
    let new = add_dave(old.clone());
    let volume_root = repo.join("prototype").join("config");
    // Set up the live files from the old state (the live
    // prototype files already match; rewrite them so the
    // test is self-contained).
    write_live_files(&volume_root, &old);
    let executor = Executor::new(volume_root.clone());
    let start = std::time::Instant::now();
    let result = executor.apply(&mut control, old, new.clone()).await;
    let elapsed = start.elapsed();
    assert_eq!(result, ApplyResult::AppliedAndVerified);
    // The total time of the apply is recorded (the test
    // prints it; the limit is TOTAL_TIMEOUT).
    println!("real-stack apply total time: {elapsed:?}");
    // The commit point: the new state file is written.
    assert!(volume_root.join("settings.toml").exists());
    assert!(volume_root.join("mail.toml").exists());
    // The live files are the ones the new state renders.
    let new_set = render::render_set(&new.settings, &new.mail, &[]);
    for file in &new_set.files {
        let live = fs::read_to_string(volume_root.join(&file.path))
            .unwrap_or_else(|e| panic!("live file {} missing: {e}", file.path));
        assert_eq!(
            live, file.content,
            "live file {} differs from the render",
            file.path
        );
    }
}
