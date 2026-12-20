#![allow(dead_code)]
// Verification of a state against the live services
// (ticket E4-08, part A).
//
// The verification runs after the reloads and before the
// commit. It has three levels:
// - Structure: every required service is running and
//   healthy; the mail server's own configuration check
//   passes; the signer's start-up record lists exactly
//   the signing domains of the new render (its key table).
// - Lookups: every key of every key/value texthash table
//   of the new render answers its exact value in the live
//   mail server, and every key the change removed answers
//   nothing; every user of the new user file answers its
//   exact home in the mailbox server, and every removed
//   user answers nothing.
// - Authentication: the changed passwords log in (all of
//   them up to LOGIN_SAMPLE, a sample above that), the
//   delivery name of each tested mailbox does not, and a
//   removed mailbox does not.
//
// The lookups are batched (ticket E4-08, step 2): one
// `postmap -q -` per table with the keys on standard
// input, and one `doveadm user -f home` per
// USERS_PER_LOOKUP names, so a change of 1000 mailboxes
// needs a handful of commands.

use crate::apply::exec::pipeline::is_texthash_file;
use crate::docker::interface::{DockerControl, ServiceInfo};
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use crate::render;
use crate::secrets::Secret;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

/// The most changed passwords tested by login (ticket E4-08,
/// step 3: every changed password when 20 or fewer changed,
/// a sample of 20 above that, all of them structurally).
pub const LOGIN_SAMPLE: usize = 20;

/// The most refused logins tried per verification (a delivery name, a
/// removed mailbox): each costs Dovecot's growing failure delay.
pub const NEGATIVE_LOGIN_SAMPLE: usize = 2;

/// The most names in one user lookup: keeps the command line
/// short (about 40 bytes per name).
pub const USERS_PER_LOOKUP: usize = 200;

/// The exit code of `doveadm auth test` for a failed login.
const AUTH_FAILED: i32 = 77;

/// The exit code of `doveadm user` when a user does not exist.
const USER_MISSING: i32 = 67;

/// A password set by the request being applied: the only place the
/// plaintext exists, so the only logins the verification can test.
pub struct Login {
    /// The login name, `<mailbox>@<domain>`.
    pub user: String,
    /// The plaintext password.
    pub password: Secret,
}

/// What the verification covered (ticket E4-08, step 3); shown
/// to the administrator with every applied result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Mailboxes whose password was set or changed.
    pub changed: usize,
    /// Of those, the ones tested by login.
    pub by_login: usize,
    /// Mailboxes removed by the change.
    pub removed: usize,
    /// Of those, the ones whose login was tested to fail.
    pub removed_by_login: usize,
}

impl fmt::Display for Coverage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "verified {} of {} changed passwords by login, all {} structurally",
            self.by_login, self.changed, self.changed
        )?;
        if self.removed > 0 {
            write!(
                f,
                "; {} removed mailboxes checked absent ({} by login)",
                self.removed, self.removed_by_login
            )?;
        }
        Ok(())
    }
}

/// Run the verification of the new render against the live
/// services. `old_set` is the render the change started from (for
/// the removed entries); `logins` are the passwords set by this
/// request.
pub async fn verify<C: DockerControl>(
    control: &mut C,
    old_set: &render::RenderedSet,
    new_set: &render::RenderedSet,
    logins: &[Login],
) -> Result<Coverage, String> {
    verify_structure(control, new_set).await?;
    verify_settings(control, new_set).await?;
    verify_tables(control, old_set, new_set).await?;
    // Dovecot re-reads its user file at most once a second: a lookup in
    // the same second as the swap can still see the old file. A failed
    // user check is repeated once in a later second before it counts.
    if verify_users(control, old_set, new_set).await.is_err() {
        tokio::time::sleep(USER_RECHECK_DELAY).await;
        verify_users(control, old_set, new_set).await?;
    }
    verify_logins(control, old_set, new_set, logins).await
}

/// The settings lines of a rendered set (`generated/postfix/settings.cf`):
/// parameter and value.
pub fn postfix_settings(set: &render::RenderedSet) -> Vec<(String, String)> {
    set.files
        .iter()
        .find(|f| f.path == "generated/postfix/settings.cf")
        .map(|f| {
            f.content
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .filter_map(|l| l.split_once(" = "))
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

/// The mail server runs with the rendered settings (ticket E4-11): each
/// parameter answers its exact value in `postconf` (a service parameter
/// in `postconf -P`).
async fn verify_settings<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
) -> Result<(), String> {
    for (name, value) in postfix_settings(new_set) {
        let command = if name.contains('/') {
            KnownCommand::PrintServiceSetting {
                setting: name.clone(),
            }
        } else {
            KnownCommand::PrintSetting {
                setting: name.clone(),
            }
        };
        let output = control
            .run_command(Service::Mta, command, &[], None)
            .await
            .map_err(|e| format!("read the setting {name}: {e}"))?;
        let expected = format!("{name} = {value}");
        if output.exit_code != 0 || output.stdout.trim() != expected {
            return Err(format!(
                "the mail server setting {name} is {:?}, expected {value:?}",
                output.stdout.trim()
            ));
        }
    }
    Ok(())
}

/// The window of the mail server log in which the reloads are counted
/// (seconds before the apply).
pub const RELOAD_WINDOW: i64 = 600;

/// The reload lines of the mail server's log since `since` (seconds since
/// the epoch): `postfix/master[...]: reload --`.
pub async fn count_mta_reloads<C: DockerControl>(
    control: &mut C,
    since: i64,
) -> Result<usize, String> {
    let logs = control
        .read_logs_since(Service::Mta, since)
        .await
        .map_err(|e| format!("read the mail server log: {e}"))?;
    Ok(logs
        .lines()
        .filter(|l| l.contains("postfix/master[") && l.contains("]: reload --"))
        .count())
}

/// The mail server reloaded its tables during the apply: the log window
/// `since` holds more reload lines than the `before` counted at the start.
/// The table lookups cannot show it: `postmap -q` reads the table files on
/// disk, not what the running mail server loaded. Counting in one fixed
/// window (rather than comparing times) does not depend on the clock.
pub async fn verify_mta_reloaded<C: DockerControl>(
    control: &mut C,
    since: i64,
    before: usize,
) -> Result<(), String> {
    if count_mta_reloads(control, since).await? <= before {
        return Err("the mail server did not reload its tables".to_string());
    }
    Ok(())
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

/// One entry of the rendered user file.
struct UserEntry {
    name: String,
    has_password: bool,
    home: String,
}

/// The entries of the user file of a rendered set
/// (`user:password:uid:gid:gecos:home:shell:extra`).
fn user_entries(set: &render::RenderedSet) -> Vec<UserEntry> {
    let content = set
        .files
        .iter()
        .find(|f| f.path == "generated/dovecot/users")
        .map(|f| f.content.as_str())
        .unwrap_or("");
    content
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let fields: Vec<&str> = l.split(':').collect();
            (fields.len() >= 6).then(|| UserEntry {
                name: fields[0].to_string(),
                has_password: !fields[1].is_empty(),
                home: fields[5].to_string(),
            })
        })
        .collect()
}

/// The users of a rendered set: name to home (the login name and
/// the delivery name of a mailbox share its home).
pub fn user_homes(set: &render::RenderedSet) -> BTreeMap<String, String> {
    user_entries(set)
        .into_iter()
        .map(|e| (e.name, e.home))
        .collect()
}

/// The password hashes of the user file of a rendered set: name to
/// hash (empty for a delivery name, which cannot log in).
pub fn user_hashes(set: &render::RenderedSet) -> BTreeMap<String, String> {
    let content = set
        .files
        .iter()
        .find(|f| f.path == "generated/dovecot/users")
        .map(|f| f.content.as_str())
        .unwrap_or("");
    content
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut fields = l.split(':');
            Some((fields.next()?.to_string(), fields.next()?.to_string()))
        })
        .collect()
}

/// The login lines of a rendered set: login name to the whole line
/// (a changed line means a changed password).
fn login_lines(set: &render::RenderedSet) -> BTreeMap<String, String> {
    let content = set
        .files
        .iter()
        .find(|f| f.path == "generated/dovecot/users")
        .map(|f| f.content.as_str())
        .unwrap_or("");
    content
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut fields = l.split(':');
            let name = fields.next()?;
            let hash = fields.next()?;
            (!hash.is_empty()).then(|| (name.to_string(), l.to_string()))
        })
        .collect()
}

/// The pause before a failed user check is repeated (longer than
/// Dovecot's one-second re-read interval for its user file).
#[cfg(not(test))]
pub const USER_RECHECK_DELAY: std::time::Duration = std::time::Duration::from_millis(1500);
#[cfg(test)]
pub const USER_RECHECK_DELAY: std::time::Duration = std::time::Duration::from_millis(10);

/// How long a service that is not yet healthy is waited for.
#[cfg(not(test))]
const HEALTH_WAIT: std::time::Duration = std::time::Duration::from_secs(90);
#[cfg(test)]
const HEALTH_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

/// The structure checks: service health, the mail
/// server's configuration check and the signer's start-up
/// record.
async fn verify_structure<C: DockerControl>(
    control: &mut C,
    new_set: &render::RenderedSet,
) -> Result<(), String> {
    // Every required service must be running and healthy. A service that
    // is still starting (a restart, or a reconcile right after a kill during
    // one) is given HEALTH_WAIT to become healthy.
    for service in [Service::Mta, Service::Imap, Service::Dkim] {
        let deadline = std::time::Instant::now() + HEALTH_WAIT;
        let info: ServiceInfo = loop {
            let info: ServiceInfo = control
                .inspect(service)
                .await
                .map_err(|e| format!("inspect {service:?} failed: {e}"))?;
            if (info.running && info.healthy) || std::time::Instant::now() >= deadline {
                break info;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        };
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

/// The table checks: one batched lookup per key/value texthash
/// table. Every key of the new table must answer its exact value;
/// every key of the old table that the new one dropped must answer
/// nothing.
async fn verify_tables<C: DockerControl>(
    control: &mut C,
    old_set: &render::RenderedSet,
    new_set: &render::RenderedSet,
) -> Result<(), String> {
    for file in &new_set.files {
        if !is_texthash_file(&file.path) {
            continue;
        }
        let expected = table_entries(&file.content);
        let kept: HashSet<&str> = expected.iter().map(|(k, _)| k.as_str()).collect();
        let removed: Vec<String> = old_set
            .files
            .iter()
            .find(|f| f.path == file.path)
            .map(|f| table_entries(&f.content))
            .unwrap_or_default()
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| !kept.contains(k.as_str()))
            .collect();
        if expected.is_empty() && removed.is_empty() {
            continue;
        }
        let mut keys: Vec<&str> = expected.iter().map(|(k, _)| k.as_str()).collect();
        keys.extend(removed.iter().map(String::as_str));
        let mut stdin = keys.join("\n");
        stdin.push('\n');
        let command = KnownCommand::QueryTableBatch {
            file: live_texthash_map_spec(&file.path),
        };
        let output = control
            .run_command(Service::Mta, command, &[], Some(stdin))
            .await
            .map_err(|e| format!("lookup in {}: {e}", file.path))?;
        // postmap -q - exits 0 when a key was found, 1 when none was.
        if output.exit_code != 0 && output.exit_code != 1 {
            return Err(format!(
                "lookup in {} failed (exit code {})",
                file.path, output.exit_code
            ));
        }
        if output.output_cut {
            return Err(format!("lookup in {}: the answer was cut", file.path));
        }
        let answers: BTreeMap<&str, &str> = output
            .stdout
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .collect();
        for (key, value) in &expected {
            match answers.get(key.as_str()) {
                Some(answer) if answer.trim() == value => {}
                Some(answer) => {
                    return Err(format!(
                        "lookup of {key} in {} returned {:?}, expected {value:?}",
                        file.path,
                        answer.trim()
                    ))
                }
                None => {
                    return Err(format!(
                        "lookup of {key} in {} returned nothing, expected {value:?}",
                        file.path
                    ))
                }
            }
        }
        for key in &removed {
            if let Some(answer) = answers.get(key.as_str()) {
                return Err(format!(
                    "removed key {key} in {} still answers {:?}",
                    file.path,
                    answer.trim()
                ));
            }
        }
    }
    Ok(())
}

/// The user checks: every user of the new user file answers its
/// exact home, every user the change removed answers nothing. A
/// login name and its delivery name share a home, so they are looked
/// up in separate batches, where each home appears once.
async fn verify_users<C: DockerControl>(
    control: &mut C,
    old_set: &render::RenderedSet,
    new_set: &render::RenderedSet,
) -> Result<(), String> {
    let entries = user_entries(new_set);
    for has_password in [true, false] {
        let group: Vec<&UserEntry> = entries
            .iter()
            .filter(|e| e.has_password == has_password)
            .collect();
        for chunk in group.chunks(USERS_PER_LOOKUP) {
            let users: Vec<String> = chunk.iter().map(|e| e.name.clone()).collect();
            let output = look_up_homes(control, users).await?;
            let homes: BTreeSet<&str> = output.stdout.lines().filter(|l| !l.is_empty()).collect();
            for entry in chunk {
                if !homes.contains(entry.home.as_str()) {
                    return Err(format!(
                        "user {} is not answered with its home {} (exit code {})",
                        entry.name, entry.home, output.exit_code
                    ));
                }
            }
            if output.exit_code != 0 {
                return Err(format!(
                    "user lookup failed (exit code {}): {}",
                    output.exit_code,
                    output.stderr.trim()
                ));
            }
        }
    }
    let new_names: HashSet<String> = entries.into_iter().map(|e| e.name).collect();
    let removed: Vec<String> = user_entries(old_set)
        .into_iter()
        .map(|e| e.name)
        .filter(|n| !new_names.contains(n))
        .collect();
    for chunk in removed.chunks(USERS_PER_LOOKUP) {
        let output = look_up_homes(control, chunk.to_vec()).await?;
        let found: Vec<&str> = output.stdout.lines().filter(|l| !l.is_empty()).collect();
        if !found.is_empty() || output.exit_code != USER_MISSING {
            return Err(format!(
                "removed users {chunk:?} still answer (homes {found:?}, exit code {})",
                output.exit_code
            ));
        }
    }
    Ok(())
}

async fn look_up_homes<C: DockerControl>(
    control: &mut C,
    users: Vec<String>,
) -> Result<crate::docker::error::CommandOutput, String> {
    let output = control
        .run_command(
            Service::Imap,
            KnownCommand::LookUpUserHomes { users },
            &[],
            None,
        )
        .await
        .map_err(|e| format!("user lookup: {e}"))?;
    if output.exit_code != 0 && output.exit_code != USER_MISSING {
        return Err(format!(
            "user lookup failed (exit code {})",
            output.exit_code
        ));
    }
    if output.output_cut {
        return Err("user lookup: the answer was cut".to_string());
    }
    Ok(output)
}

/// The authentication checks (ticket E4-08, step 1): the changed
/// passwords given by this request log in, and the delivery name of
/// each tested mailbox does not; a removed mailbox does not log in.
async fn verify_logins<C: DockerControl>(
    control: &mut C,
    old_set: &render::RenderedSet,
    new_set: &render::RenderedSet,
    logins: &[Login],
) -> Result<Coverage, String> {
    let old_lines = login_lines(old_set);
    let new_lines = login_lines(new_set);
    let changed: Vec<&String> = new_lines
        .iter()
        .filter(|(name, line)| old_lines.get(*name) != Some(line))
        .map(|(name, _)| name)
        .collect();
    let removed: Vec<&String> = old_lines
        .keys()
        .filter(|name| !new_lines.contains_key(*name))
        .collect();
    // The delivery name of a mailbox is the passwordless entry with
    // the same home as its login.
    let entries = user_entries(new_set);
    let delivery_by_home: BTreeMap<&str, &str> = entries
        .iter()
        .filter(|e| !e.has_password)
        .map(|e| (e.home.as_str(), e.name.as_str()))
        .collect();
    let delivery_names: BTreeMap<&str, &str> = entries
        .iter()
        .filter(|e| e.has_password)
        .filter_map(|e| {
            delivery_by_home
                .get(e.home.as_str())
                .map(|d| (e.name.as_str(), *d))
        })
        .collect();

    let testable: Vec<&Login> = logins
        .iter()
        .filter(|l| changed.iter().any(|c| **c == l.user))
        .collect();
    let tested = sample(&testable, LOGIN_SAMPLE);
    for (index, login) in tested.iter().enumerate() {
        let code = test_auth(control, &login.user, login.password.as_password()).await?;
        if code != 0 {
            return Err(format!(
                "login of {} with its new password failed",
                login.user
            ));
        }
        // A refused login costs Dovecot's failure delay (2 s, growing with
        // repeated failures), so only the first few are tried; every
        // delivery name has an empty password field in the verified user
        // file, which is the structural check for the rest.
        if index >= NEGATIVE_LOGIN_SAMPLE {
            continue;
        }
        if let Some(delivery) = delivery_names.get(login.user.as_str()) {
            let code = test_auth(control, delivery, login.password.as_password()).await?;
            if code != AUTH_FAILED {
                return Err(format!("the delivery name {delivery} can log in"));
            }
        }
    }

    // The removed users answer nothing in the user lookup (checked above);
    // a few are also tried by login.
    let removed_tested = sample(&removed, NEGATIVE_LOGIN_SAMPLE);
    for user in &removed_tested {
        let probe = crate::secrets::generate_mailbox_password();
        let code = test_auth(control, user, &probe).await?;
        if code != AUTH_FAILED {
            return Err(format!("the removed mailbox {user} can still log in"));
        }
    }

    Ok(Coverage {
        changed: changed.len(),
        by_login: tested.len(),
        removed: removed.len(),
        removed_by_login: removed_tested.len(),
    })
}

/// Test one login; the password goes on standard input, never on the
/// command line. Returns the exit code: 0 logged in, 77 refused.
async fn test_auth<C: DockerControl>(
    control: &mut C,
    user: &str,
    password: &str,
) -> Result<i32, String> {
    let output = control
        .run_command(
            Service::Imap,
            KnownCommand::TestAuth {
                user: user.to_string(),
            },
            &[],
            Some(password.to_string()),
        )
        .await
        .map_err(|e| format!("login test of {user}: {e}"))?;
    if output.exit_code != 0 && output.exit_code != AUTH_FAILED {
        return Err(format!(
            "login test of {user} could not run (exit code {})",
            output.exit_code
        ));
    }
    Ok(output.exit_code)
}

/// At most `max` items, spread evenly over the list (all of them when
/// the list is not longer).
fn sample<'a, T>(items: &[&'a T], max: usize) -> Vec<&'a T> {
    if items.len() <= max {
        return items.to_vec();
    }
    (0..max).map(|i| items[i * items.len() / max]).collect()
}

/// The lookup entries of a key/value texthash table:
/// each line is `<key> <value>`; the lookup key is
/// the first whitespace-separated token.
pub(crate) fn table_entries(content: &str) -> Vec<(String, String)> {
    // A table may repeat a key; a lookup is by key, so
    // the first entry for a key is the one compared (the
    // postmap lookup answer for a key is the first table
    // entry).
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
    use crate::apply::plan::testutil::{base_state, mailbox};
    use crate::docker::fake::{FakeDockerControl, FakeLive};
    use crate::render;

    /// A state rendered with a signing key for each of its domains.
    fn set_of(state: &crate::apply::plan::StateSet) -> render::RenderedSet {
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

    /// The base state, and the base state with mailbox `dave` added to
    /// its first domain (password `dave-password-1`).
    fn change() -> (render::RenderedSet, render::RenderedSet, String) {
        let old = base_state();
        let mut new = old.clone();
        let mut dave = mailbox("dave");
        dave.password_hash = crate::secrets::hash_mailbox_password("dave-password-1").unwrap();
        new.mail.domains[0].mailboxes.push(dave);
        let user = format!("dave@{}", new.mail.domains[0].domain);
        (set_of(&old), set_of(&new), user)
    }

    fn dave_login(user: &str, password: &str) -> Vec<Login> {
        vec![Login {
            user: user.to_string(),
            password: Secret::new(password),
        }]
    }

    /// A fake whose live system has loaded `set`, with dave's password.
    fn live_fake(set: &render::RenderedSet, user: &str) -> FakeDockerControl {
        let mut control = FakeDockerControl::new();
        control.live = Some(FakeLive::loaded(set, &[(user, "dave-password-1")]));
        control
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
        assert_eq!(signing_domains(&set_of(&state)), expected);
        // Without keys, nothing is signed.
        let unsigned = render::render_set(&state.settings, &state.mail, &[]);
        assert!(signing_domains(&unsigned).is_empty());
    }

    #[test]
    fn sample_spreads_over_the_list() {
        let items: Vec<usize> = (0..100).collect();
        let refs: Vec<&usize> = items.iter().collect();
        let picked = sample(&refs, 20);
        assert_eq!(picked.len(), 20);
        assert_eq!(*picked[0], 0);
        assert_eq!(*picked[19], 95);
        assert_eq!(sample(&refs[..5], 20).len(), 5);
    }

    #[tokio::test]
    async fn verify_passes_when_the_live_system_matches() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        let coverage = verify(
            &mut control,
            &old,
            &new,
            &dave_login(&user, "dave-password-1"),
        )
        .await
        .unwrap();
        assert_eq!(
            coverage,
            Coverage {
                changed: 1,
                by_login: 1,
                removed: 0,
                removed_by_login: 0
            }
        );
        assert_eq!(
            coverage.to_string(),
            "verified 1 of 1 changed passwords by login, all 1 structurally"
        );
    }

    /// The lookups are batched: one command per table and a couple per
    /// user group, whatever the number of keys.
    #[tokio::test]
    async fn verify_batches_the_lookups() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        verify(&mut control, &old, &new, &[]).await.unwrap();
        let tables = new
            .files
            .iter()
            .filter(|f| is_texthash_file(&f.path) && !table_entries(&f.content).is_empty())
            .count();
        let lookups = control
            .calls
            .iter()
            .filter(|c| matches!(c.command, KnownCommand::QueryTableBatch { .. }))
            .count();
        assert_eq!(lookups, tables);
        assert!(!control
            .calls
            .iter()
            .any(|c| matches!(c.command, KnownCommand::QueryTable { .. })));
    }

    #[tokio::test]
    async fn verify_fails_when_a_service_is_unhealthy() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        control.set_service_state(Service::Mta, crate::docker::fake::ServiceState::Unhealthy);
        assert!(verify(&mut control, &old, &new, &[]).await.is_err());
    }

    // ---- Deliberate breaks (ticket E4-08, step 4): each kind of
    //      check must be able to fail. ----

    #[tokio::test]
    async fn verify_fails_when_the_signer_lists_a_wrong_domain_set() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        control
            .live
            .as_mut()
            .unwrap()
            .dkim_domains
            .insert("extra.test".to_string());
        assert!(verify(&mut control, &old, &new, &[]).await.is_err());
        let mut control = live_fake(&new, &user);
        control.live.as_mut().unwrap().dkim_domains.clear();
        assert!(verify(&mut control, &old, &new, &[]).await.is_err());
    }

    #[tokio::test]
    async fn verify_fails_when_a_table_value_is_wrong() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        let live = control.live.as_mut().unwrap();
        let table = live
            .tables
            .get_mut("texthash:/config/generated/postfix/recipient_bcc")
            .unwrap();
        *table.get_mut(&user).unwrap() = "someone-else@copies.invalid".to_string();
        let error = verify(&mut control, &old, &new, &[]).await.unwrap_err();
        assert!(error.contains("returned"), "{error}");
    }

    /// A table not reloaded: the live system still answers the old
    /// table, which lacks the new mailbox.
    #[tokio::test]
    async fn verify_fails_when_a_table_was_not_reloaded() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        let stale = FakeLive::loaded(&old, &[]);
        let spec = "texthash:/config/generated/postfix/virtual_mailboxes";
        control
            .live
            .as_mut()
            .unwrap()
            .tables
            .insert(spec.to_string(), stale.tables.get(spec).unwrap().clone());
        let error = verify(&mut control, &old, &new, &[]).await.unwrap_err();
        assert!(error.contains("returned nothing"), "{error}");
    }

    /// A removed key that still answers (the reverse change: dave is
    /// removed, the live table still has him).
    #[tokio::test]
    async fn verify_fails_when_a_removed_key_still_answers() {
        let (with_dave, without_dave, _) = {
            let (old, new, user) = change();
            (new, old, user)
        };
        let mut control = FakeDockerControl::new();
        let mut live = FakeLive::loaded(&without_dave, &[]);
        let spec = "texthash:/config/generated/postfix/recipient_bcc";
        live.tables.insert(
            spec.to_string(),
            FakeLive::loaded(&with_dave, &[])
                .tables
                .get(spec)
                .unwrap()
                .clone(),
        );
        control.live = Some(live);
        let error = verify(&mut control, &with_dave, &without_dave, &[])
            .await
            .unwrap_err();
        assert!(error.contains("still answers"), "{error}");
    }

    #[tokio::test]
    async fn verify_fails_when_a_mailbox_is_missing_from_the_user_file() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        control.live.as_mut().unwrap().users.remove(&user);
        let error = verify(&mut control, &old, &new, &[]).await.unwrap_err();
        assert!(error.contains("is not answered"), "{error}");
    }

    #[tokio::test]
    async fn verify_fails_when_a_removed_user_still_answers() {
        let (with_dave, without_dave, user) = {
            let (old, new, user) = change();
            (new, old, user)
        };
        let mut control = FakeDockerControl::new();
        let mut live = FakeLive::loaded(&without_dave, &[]);
        live.users
            .insert(user.clone(), "/var/mail/vhosts/x/dave".to_string());
        control.live = Some(live);
        let error = verify(&mut control, &with_dave, &without_dave, &[])
            .await
            .unwrap_err();
        assert!(error.contains("still answer"), "{error}");
    }

    #[tokio::test]
    async fn verify_fails_when_the_new_password_does_not_log_in() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        let error = verify(
            &mut control,
            &old,
            &new,
            &dave_login(&user, "another-password"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("failed"), "{error}");
    }

    #[tokio::test]
    async fn verify_fails_when_the_delivery_name_logs_in() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        let delivery = user_entries(&new)
            .into_iter()
            .find(|e| !e.has_password && e.name.starts_with("dave^"))
            .unwrap()
            .name;
        control
            .live
            .as_mut()
            .unwrap()
            .passwords
            .insert(delivery, "dave-password-1".to_string());
        let error = verify(
            &mut control,
            &old,
            &new,
            &dave_login(&user, "dave-password-1"),
        )
        .await
        .unwrap_err();
        assert!(error.contains("delivery name"), "{error}");
    }

    #[tokio::test]
    async fn verify_fails_when_a_removed_mailbox_still_logs_in() {
        // The fake's TestAuth accepts any password listed for the
        // user; a removed user with a working login is simulated by
        // accepting every probe (the probe is random, so the check
        // is made to answer "logged in" for any password).
        struct AlwaysLogsIn(FakeDockerControl);
        impl DockerControl for AlwaysLogsIn {
            async fn run_command(
                &mut self,
                service: Service,
                command: KnownCommand,
                validated_args: &[String],
                stdin: Option<String>,
            ) -> Result<crate::docker::error::CommandOutput, crate::docker::error::ControlError>
            {
                if matches!(command, KnownCommand::TestAuth { .. }) {
                    return Ok(crate::docker::error::CommandOutput {
                        exit_code: 0,
                        stdout: String::new(),
                        stderr: String::new(),
                        output_cut: false,
                    });
                }
                self.0
                    .run_command(service, command, validated_args, stdin)
                    .await
            }
            async fn restart(
                &mut self,
                service: Service,
                wait_healthy: bool,
                timeout: std::time::Duration,
            ) -> Result<(), crate::docker::error::ControlError> {
                self.0.restart(service, wait_healthy, timeout).await
            }
            async fn inspect(
                &mut self,
                service: Service,
            ) -> Result<ServiceInfo, crate::docker::error::ControlError> {
                self.0.inspect(service).await
            }
            async fn read_logs(
                &mut self,
                service: Service,
                max_lines: usize,
            ) -> Result<String, crate::docker::error::ControlError> {
                self.0.read_logs(service, max_lines).await
            }
        }
        let (with_dave, without_dave, _) = {
            let (old, new, user) = change();
            (new, old, user)
        };
        let mut inner = FakeDockerControl::new();
        inner.live = Some(FakeLive::loaded(&without_dave, &[]));
        let mut control = AlwaysLogsIn(inner);
        let error = verify(&mut control, &with_dave, &without_dave, &[])
            .await
            .unwrap_err();
        assert!(error.contains("can still log in"), "{error}");
    }

    /// Above LOGIN_SAMPLE changed passwords, a sample is tested by login
    /// and the coverage says so.
    #[tokio::test]
    async fn verify_samples_logins_above_the_limit() {
        let old = base_state();
        let mut new = old.clone();
        let mut passwords = Vec::new();
        for i in 0..30 {
            let mut m = mailbox(&format!("user{i:02}"));
            m.password_hash = crate::secrets::hash_mailbox_password("bulk-password-1").unwrap();
            new.mail.domains[0].mailboxes.push(m);
            passwords.push(format!("user{i:02}@{}", new.mail.domains[0].domain));
        }
        let (old_set, new_set) = (set_of(&old), set_of(&new));
        let pairs: Vec<(&str, &str)> = passwords
            .iter()
            .map(|u| (u.as_str(), "bulk-password-1"))
            .collect();
        let mut control = FakeDockerControl::new();
        control.live = Some(FakeLive::loaded(&new_set, &pairs));
        let logins: Vec<Login> = passwords
            .iter()
            .map(|u| Login {
                user: u.clone(),
                password: Secret::new("bulk-password-1"),
            })
            .collect();
        let coverage = verify(&mut control, &old_set, &new_set, &logins)
            .await
            .unwrap();
        assert_eq!(coverage.changed, 30);
        assert_eq!(coverage.by_login, LOGIN_SAMPLE);
        assert_eq!(
            coverage.to_string(),
            "verified 20 of 30 changed passwords by login, all 30 structurally"
        );
    }

    /// The plaintext passwords travel on standard input only: never in a
    /// recorded command line.
    #[tokio::test]
    async fn verify_passes_passwords_on_standard_input_only() {
        let (old, new, user) = change();
        let mut control = live_fake(&new, &user);
        verify(
            &mut control,
            &old,
            &new,
            &dave_login(&user, "dave-password-1"),
        )
        .await
        .unwrap();
        let recorded: Vec<String> = control
            .calls
            .iter()
            .map(|c| format!("{:?} {:?}", c.command, c.args))
            .collect();
        let texts: Vec<&str> = recorded.iter().map(String::as_str).collect();
        crate::secrets::assert_no_sentinel(&texts, "dave-password-1");
        assert!(control
            .calls
            .iter()
            .any(|c| matches!(c.command, KnownCommand::TestAuth { .. }) && c.stdin_given));
    }
}
