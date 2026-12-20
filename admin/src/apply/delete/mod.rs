// Mail-data deletion (ticket E4-08, part C): the
// pending-deletions list and the deletion of the
// listed mailbox directories after the commit.

#![allow(dead_code)]

use crate::apply::plan::StateSet;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use std::fs;
use std::path::{Path, PathBuf};

/// The name of the pending-deletions file (plain
/// text, one line per mailbox, no secrets).
pub const PENDING_FILE_NAME: &str = "pending-deletions";

/// The most mailboxes deleted by one helper call.
pub const DELETE_BATCH: usize = 100;

/// The path of the pending-deletions file in the
/// data folder (the config volume root).
pub fn pending_file_path(volume_root: &Path) -> PathBuf {
    volume_root.join(PENDING_FILE_NAME)
}

/// Parse a pending-deletions line ("domain:local_part").
pub fn parse_line(line: &str) -> Option<(String, String)> {
    let (domain, local_part) = line.split_once(':')?;
    if domain.is_empty() || local_part.is_empty() {
        return None;
    }
    Some((domain.to_string(), local_part.to_string()))
}

/// The line for one mailbox.
pub fn format_line(domain: &str, local_part: &str) -> String {
    format!("{domain}:{local_part}")
}

/// Write the pending-deletions file with one line
/// per mailbox.
pub fn write_pending(volume_root: &Path, mailboxes: &[(String, String)]) -> Result<(), String> {
    let path = pending_file_path(volume_root);
    let content = mailboxes
        .iter()
        .map(|(d, l)| format_line(d, l))
        .collect::<Vec<_>>()
        .join("\n");
    let content = if content.is_empty() {
        String::new()
    } else {
        format!("{content}\n")
    };
    fs::write(&path, content).map_err(|e| format!("write {}: {e}", path.display()))
}

/// Whether the mailbox is present in the given
/// (committed) state.
pub fn mailbox_in_state(state: &StateSet, domain: &str, local_part: &str) -> bool {
    state
        .mail
        .domains
        .iter()
        .any(|d| d.domain == domain && d.mailboxes.iter().any(|m| m.local_part == local_part))
}

/// The outcome of the post-commit deletion pass: the
/// lines that remain in the pending-deletions file
/// and the warnings for the deletions that failed.
pub struct DeletionOutcome {
    pub remaining: Vec<(String, String)>,
    pub warnings: Vec<String>,
}

/// Delete the mailbox data of the pending list (the
/// plan's delete-mailbox-data steps). Each deletion
/// is independent: a failure does not stop the others.
/// A mailbox that is present in the new state is
/// never deleted (the safety check); such a line is
/// removed. The file is rewritten with the remaining
/// lines.
pub async fn delete_pending<C: DockerControl>(
    control: &mut C,
    volume_root: &Path,
    new_state: &StateSet,
    pending: &[(String, String)],
) -> DeletionOutcome {
    let mut remaining = Vec::new();
    let mut warnings = Vec::new();
    // Safety check: never delete a mailbox that is present in the
    // committed state.
    let to_delete: Vec<(String, String)> = pending
        .iter()
        .filter(|(d, l)| !mailbox_in_state(new_state, d, l))
        .cloned()
        .collect();
    // In batches (one command per mailbox was too slow for a large
    // removal, ticket E4-15); the helper reports each mailbox it handled.
    for batch in to_delete.chunks(DELETE_BATCH) {
        let command = KnownCommand::DeleteMailbox {
            pairs: batch.to_vec(),
        };
        let args = command.args(&[]);
        let output = control
            .run_command(Service::Imap, command, &args, None)
            .await;
        let deleted: std::collections::HashSet<(String, String)> = match &output {
            Ok(output) => output
                .stdout
                .lines()
                .filter_map(|l| l.strip_prefix("deleted "))
                .filter_map(|rest| rest.split_once(' '))
                .map(|(d, l)| (d.to_string(), l.trim().to_string()))
                .collect(),
            Err(_) => Default::default(),
        };
        for (domain, local_part) in batch {
            if !deleted.contains(&(domain.clone(), local_part.clone())) {
                remaining.push((domain.clone(), local_part.clone()));
                warnings.push(format!("delete-mailbox for {domain}:{local_part} failed"));
            }
        }
    }
    // Rewrite the file with the remaining lines.
    let _ = write_pending(volume_root, &remaining);
    DeletionOutcome {
        remaining,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::base_state;

    #[test]
    fn parse_line_roundtrip() {
        let (d, l) = parse_line("client.test:bob").expect("line");
        assert_eq!(d, "client.test");
        assert_eq!(l, "bob");
        assert!(parse_line("bad").is_none());
        assert!(parse_line(":bob").is_none());
    }

    #[test]
    fn write_pending_writes_lines() {
        let dir = std::env::temp_dir().join("delete-test-write-pending");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        write_pending(&dir, &[(("client.test".to_string()), ("bob".to_string()))]).unwrap();
        let content = fs::read_to_string(pending_file_path(&dir)).unwrap();
        assert_eq!(content, "client.test:bob\n");
        // An empty list writes an empty file.
        write_pending(&dir, &[]).unwrap();
        let content = fs::read_to_string(pending_file_path(&dir)).unwrap();
        assert!(content.is_empty());
    }

    #[tokio::test]
    async fn delete_pending_success() {
        let dir = std::env::temp_dir().join("delete-test-pending-success");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // The new state without bob (so the safety check passes).
        let state = base_state();
        let new = remove_mailbox(state, "client.test", "bob");
        let mut control = crate::docker::fake::FakeDockerControl::new();
        let pending = vec![("client.test".to_string(), "bob".to_string())];
        let outcome = delete_pending(&mut control, &dir, &new, &pending).await;
        assert!(outcome.remaining.is_empty());
        assert!(outcome.warnings.is_empty());
        // The delete-mailbox command was called for the
        // removed mailbox.
        assert!(control
            .calls
            .iter()
            .any(|c| matches!(&c.command, KnownCommand::DeleteMailbox { .. })));
        // The pending file was rewritten empty.
        let content = fs::read_to_string(pending_file_path(&dir)).unwrap();
        assert!(content.is_empty());
    }

    #[tokio::test]
    async fn delete_pending_failure_keeps_the_line() {
        let dir = std::env::temp_dir().join("delete-test-pending-failure");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let state = base_state();
        let new = remove_mailbox(state, "client.test", "bob");
        let mut control = crate::docker::fake::FakeDockerControl::new();
        control
            .script
            .push(crate::docker::fake::ScriptedOutcome::Err(
                crate::docker::error::ControlError::CommandNotFound,
            ));
        let pending = vec![("client.test".to_string(), "bob".to_string())];
        let outcome = delete_pending(&mut control, &dir, &new, &pending).await;
        assert_eq!(outcome.remaining.len(), 1);
        assert_eq!(outcome.remaining[0].0, "client.test");
        assert_eq!(outcome.remaining[0].1, "bob");
        assert_eq!(outcome.warnings.len(), 1);
        // The pending file still contains the line.
        let content = fs::read_to_string(pending_file_path(&dir)).unwrap();
        assert_eq!(content, "client.test:bob\n");
    }

    #[tokio::test]
    async fn delete_pending_skips_a_present_mailbox() {
        let dir = std::env::temp_dir().join("delete-test-pending-present");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let state = base_state(); // bob is present
        let pending = vec![("client.test".to_string(), "bob".to_string())];
        let mut control = crate::docker::fake::FakeDockerControl::new();
        let outcome = delete_pending(&mut control, &dir, &state, &pending).await;
        assert!(outcome.remaining.is_empty());
        assert!(outcome.warnings.is_empty());
        // No delete-mailbox call.
        assert!(!control
            .calls
            .iter()
            .any(|c| matches!(&c.command, KnownCommand::DeleteMailbox { .. })));
    }

    /// base_state() with the given mailbox removed from its
    /// domain.
    fn remove_mailbox(
        state: crate::apply::plan::StateSet,
        domain: &str,
        local_part: &str,
    ) -> crate::apply::plan::StateSet {
        let mut new = state.clone();
        if let Some(d) = new.mail.domains.iter_mut().find(|d| d.domain == domain) {
            d.mailboxes.retain(|m| m.local_part != local_part);
        }
        new
    }
}
