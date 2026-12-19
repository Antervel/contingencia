#![allow(dead_code)]
// Verification of a state against the live services
// (ticket E4-08, part A).
//
// The verification runs after the reloads and before the
// commit. It has two levels:
// - Structure: every required service is running and
//   healthy; the mail server's own configuration check
//   passes; the signer's start-up record lists exactly
//   the signing domains of the new render (its key table).
// - Lookups: for every key/value texthash table of the
//   new render, every key is looked up in the live
//   mail server and the answer is compared with the
//   expected value; every user of the new state is
//   looked up in the dovecot container.

use crate::apply::exec::pipeline::is_texthash_file;
use crate::apply::plan::StateSet;
use crate::docker::interface::{DockerControl, ServiceInfo};
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use crate::render;
use std::collections::HashSet;

/// Run the verification of the new state against the
/// live services.
pub async fn verify<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
    new: &StateSet,
) -> Result<(), String> {
    verify_structure(control, new_set).await?;
    verify_lookups(control, new_set, new).await
}

/// The signing domains of a rendered set: the domains of
/// its key table (an enabled domain with a key in the keys
/// volume; a domain without a key is not signed, which is
/// a status condition, not an apply failure).
pub fn signing_domains(set: &render::RenderedSet) -> HashSet<String> {
    set.files
        .iter()
        .find(|f| f.path == "generated/dkim/keytable")
        .map(|f| {
            f.content
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .filter_map(|l| l.split_whitespace().nth(1))
                .filter_map(|spec| spec.split(':').next())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The structure checks: service health, the mail
// server's configuration check and the signer's start-up
/// record.
async fn verify_structure<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
) -> Result<(), String> {
    // Every required service must be running and
    // healthy.
    for service in [Service::Mta, Service::Imap, Service::Dkim] {
        let info: ServiceInfo = control
            .inspect(service)
            .await
            .map_err(|e| format!("inspect {service:?} failed: {e}"))?;
        if !info.running || !info.healthy {
            return Err(format!(
                "service {service:?} is not running/healthy (running: {}, healthy: {})",
                info.running, info.healthy
            ));
        }
    }
    // The mail server's own configuration check.
    let command = KnownCommand::CheckConfig;
    let output = control
        .run_command(Service::Mta, command, &[], None)
        .await
        .map_err(|e| format!("run the check config command: {e}"))?;
    if output.exit_code != 0 {
        return Err(format!(
            "check config failed (exit code {})",
            output.exit_code
        ));
    }
    // The signer's start-up record lists exactly the
    // signing domains of the new render.
    let command = KnownCommand::ListDkimDomains;
    let output = control
        .run_command(Service::Dkim, command, &[], None)
        .await
        .map_err(|e| format!("run the list dkim domains command: {e}"))?;
    if output.exit_code != 0 {
        return Err(format!(
            "list dkim domains failed (exit code {})",
            output.exit_code
        ));
    }
    let listed: HashSet<String> = output
        .stdout
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let expected = signing_domains(new_set);
    if listed != expected {
        return Err(format!(
            "the signer start-up record lists {:?}, the state requires {:?}",
            listed, expected
        ));
    }
    Ok(())
}

/// The lookup checks: every key of every key/value
/// texthash table of the new render must return the
/// expected value in the live mail server, and every
/// user of the new state must be found in the
/// dovecot container.
async fn verify_lookups<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
    new: &StateSet,
) -> Result<(), String> {
    // Postfix table lookups.
    for file in &new_set.files {
        if !is_texthash_file(&file.path) {
            continue;
        }
        for (key, value) in table_entries(&file.content) {
            let command = KnownCommand::QueryTable {
                key: key.clone(),
                file: live_texthash_map_spec(&file.path),
            };
            let output = control
                .run_command(Service::Mta, command, &[], None)
                .await
                .map_err(|e| format!("lookup of {key} in {}: {e}", file.path))?;
            if output.exit_code != 0 {
                return Err(format!(
                    "lookup of {key} in {} failed (exit code {})",
                    file.path, output.exit_code
                ));
            }
            if output.stdout.trim() != value {
                return Err(format!(
                    "lookup of {key} in {} returned {:?}, expected {:?}",
                    file.path,
                    output.stdout.trim(),
                    value
                ));
            }
        }
    }
    // Dovecot user lookups (the users of the new
    // state must exist in the live dovecot).
    for domain in &new.mail.domains {
        for mailbox in &domain.mailboxes {
            let user = format!("{}@{}", mailbox.local_part, domain.domain);
            let command = KnownCommand::LookUpUser { user: user.clone() };
            let output = control
                .run_command(Service::Imap, command, &[], None)
                .await
                .map_err(|e| format!("look up user {user}: {e}"))?;
            if output.exit_code != 0 {
                return Err(format!(
                    "look up user {user} failed (exit code {})",
                    output.exit_code
                ));
            }
        }
    }
    Ok(())
}

/// The lookup entries of a key/value texthash table:
/// each line is `<key> <value>`; the lookup key is
/// the first whitespace-separated token.
pub(crate) fn table_entries(content: &str) -> Vec<(String, String)> {
    // A table may repeat a key (the render fixture does);
    // a lookup is by key, so the first entry for a
    // key is the one compared (the postmap lookup
    // answer for a key is the first table entry).
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let key = match parts.next() {
            Some(k) if !k.is_empty() => k.to_string(),
            _ => continue,
        };
        if !seen.insert(key.clone()) {
            continue;
        }
        if let Some(value) = parts.next() {
            out.push((key, value.trim().to_string()));
        }
    }
    out
}

/// The map spec of a live texthash file (the file is
/// at `/config/<file.path>`).
fn live_texthash_map_spec(file_path: &str) -> String {
    format!("texthash:/config/{file_path}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::exec::pipeline::is_texthash_file;
    use crate::apply::plan::testutil::base_state;
    use crate::docker::fake::{FakeDockerControl, ScriptMatch, ScriptedOutcome};
    use crate::render;

    /// The base state rendered with a signing key for each
    /// of its domains.
    fn base_set() -> render::RenderedSet {
        let state = base_state();
        let keys: Vec<render::DkimKey> = state
            .mail
            .domains
            .iter()
            .map(|d| render::DkimKey {
                domain: d.domain.clone(),
                selector: state.settings.dkim_selector.clone(),
                key_file: format!("/keys/{0}/{0}.key", d.domain),
                public_key: String::new(),
            })
            .collect();
        render::render_set(&state.settings, &state.mail, &keys)
    }

    #[test]
    fn signing_domains_are_the_key_table_domains() {
        let state = base_state();
        let expected: HashSet<String> = state
            .mail
            .domains
            .iter()
            .map(|d| d.domain.clone())
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(signing_domains(&base_set()), expected);
        // Without keys, nothing is signed.
        let unsigned = render::render_set(&state.settings, &state.mail, &[]);
        assert!(signing_domains(&unsigned).is_empty());
    }

    /// What the first table lookup of the verification
    /// should return.
    enum FirstEntry {
        Correct,
        Wrong(String),
        Fail,
    }

    fn ok_out(stdout: String) -> ScriptedOutcome {
        ScriptedOutcome::Ok {
            exit_code: 0,
            stdout,
            stderr: String::new(),
        }
    }

    fn fail_out() -> ScriptedOutcome {
        ScriptedOutcome::Ok {
            exit_code: 1,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    /// Push the correct verification outputs,
    /// except for the first table lookup, which
    /// follows `first`.
    fn push_verify_matches(
        control: &mut FakeDockerControl,
        set: &render::RenderedSet,
        state: &crate::apply::plan::StateSet,
        first: FirstEntry,
    ) {
        // CheckConfig
        control.push_script_match(ScriptMatch::CheckConfig, ok_out(String::new()));
        // ListDkimDomains: the signing domains of the set.
        let domains: Vec<String> = signing_domains(set).into_iter().collect();
        control.push_script_match(ScriptMatch::ListDkimDomains, ok_out(domains.join("\n")));
        // The table lookups of the key/value texthash
        // tables (in file order, key order).
        let mut first_entry = true;
        for file in &set.files {
            if !is_texthash_file(&file.path) {
                continue;
            }
            for (key, value) in table_entries(&file.content) {
                let file_spec = format!("texthash:/config/{}", file.path);
                let outcome = if first_entry {
                    first_entry = false;
                    match &first {
                        FirstEntry::Correct => ok_out(value.clone()),
                        FirstEntry::Wrong(w) => ok_out(w.clone()),
                        FirstEntry::Fail => fail_out(),
                    }
                } else {
                    ok_out(value.clone())
                };
                control.push_script_match(
                    ScriptMatch::QueryTable {
                        key: key.clone(),
                        file: file_spec,
                    },
                    outcome,
                );
            }
        }
        // The user lookups (one per mailbox).
        for domain in &state.mail.domains {
            for mailbox in &domain.mailboxes {
                let user = format!("{}@{}", mailbox.local_part, domain.domain);
                control.push_script_match(ScriptMatch::LookUpUser { user }, ok_out(String::new()));
            }
        }
    }

    #[test]
    fn table_entries_takes_the_first_token_as_key() {
        let entries = table_entries("# comment\n\nkey1 value1\nkey2 value2\nlistline\n");
        assert_eq!(
            entries,
            vec![
                ("key1".to_string(), "value1".to_string()),
                ("key2".to_string(), "value2".to_string())
            ]
        );
    }

    #[tokio::test]
    async fn verify_fails_when_a_service_is_unhealthy() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        control.set_service_state(Service::Mta, crate::docker::fake::ServiceState::Unhealthy);
        let result = verify(&mut control, &set, &state).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn verify_fails_when_the_signer_domain_list_is_wrong() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        // The first two run_command calls are CheckConfig
        // and ListDkimDomains.
        control.script.push(ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
        });
        control.script.push(ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: String::new(),
            stderr: String::new(),
        });
        let result = verify(&mut control, &set, &state).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn verify_passes_when_all_checks_answer_correctly() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        push_verify_matches(&mut control, &set, &state, FirstEntry::Correct);
        let result = verify(&mut control, &set, &state).await;
        assert_eq!(result, Ok(()));
    }

    #[tokio::test]
    async fn verify_fails_when_a_lookup_answer_is_wrong() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        push_verify_matches(
            &mut control,
            &set,
            &state,
            FirstEntry::Wrong("wrong value".to_string()),
        );
        let result = verify(&mut control, &set, &state).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn verify_fails_when_a_lookup_answer_is_missing() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        push_verify_matches(&mut control, &set, &state, FirstEntry::Fail);
        let result = verify(&mut control, &set, &state).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn verify_fails_when_the_signer_lists_an_extra_domain() {
        let set = base_set();
        let state = base_state();
        let mut control = FakeDockerControl::new();
        // Correct CheckConfig.
        control.push_script_match(ScriptMatch::CheckConfig, ok_out(String::new()));
        // The signer start-up record lists an extra domain.
        control.push_script_match(
            ScriptMatch::ListDkimDomains,
            ok_out("client.test\nextra.test".to_string()),
        );
        // The table lookups and user lookups.
        push_verify_matches(&mut control, &set, &state, FirstEntry::Correct);
        // The ListDkimDomains match was pushed before,
        // so it wins (first matching pattern).
        let result = verify(&mut control, &set, &state).await;
        assert!(result.is_err());
    }
}
