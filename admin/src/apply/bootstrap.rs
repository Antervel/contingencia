// The start from empty volumes (ticket E5-02, step 4).
//
// mta, imap and dkim wait for admin to be healthy and read the generated
// files at start. On a new installation the config volume is empty, so the
// admin service writes the configuration of the current state (or of the
// empty state, before the setup page has run) before it listens: when it
// answers its health check, every generated file exists. Only missing files
// are written; a file that exists but differs is the reconcile's business
// (ticket E4-09), which runs once the mail services are healthy.

use std::fs;
use std::io;
use std::path::Path;

use crate::apply::plan::StateSet;
use crate::render;
use crate::state::{Mail, Settings, SCHEMA_VERSION};

/// The settings used to render before the setup page has run: the defaults
/// of the setup form, no administrator. Never written to the state.
fn empty_settings(l_name: &str, public_hostname: &str) -> Settings {
    Settings {
        schema_version: SCHEMA_VERSION,
        public_hostname: public_hostname.to_ascii_lowercase(),
        main: "main".to_string(),
        l_name: l_name.to_ascii_lowercase(),
        queue_lifetime_days: 100,
        accept_any_recipient: true,
        dkim_selector: "backup".to_string(),
        submission_rate_limit: 1,
        admin_password_hash: String::new(),
    }
}

/// The state to render from: the state files if they are readable,
/// otherwise the empty state.
fn current_state(data_dir: &Path, l_name: &str, public_hostname: &str) -> StateSet {
    let settings = Settings::read(&data_dir.join("settings.toml"))
        .unwrap_or_else(|_| empty_settings(l_name, public_hostname));
    let mail = Mail::read(&data_dir.join("mail.toml")).unwrap_or_default();
    StateSet { settings, mail }
}

/// The relative paths of the generated files every mail service needs.
pub fn required_files() -> Vec<String> {
    let state = StateSet {
        settings: empty_settings("l.invalid", "h.invalid"),
        mail: Mail::default(),
    };
    render::render_set(&state.settings, &state.mail, &[])
        .files
        .into_iter()
        .map(|f| f.path)
        .collect()
}

/// The required generated files that do not exist.
pub fn missing_files(data_dir: &Path) -> Vec<String> {
    required_files()
        .into_iter()
        .filter(|p| !data_dir.join(p).is_file())
        .collect()
}

/// Write the missing generated files (atomically, each with its mode).
/// Returns the files written.
pub fn ensure_generated(
    data_dir: &Path,
    keys_dir: &Path,
    l_name: &str,
    public_hostname: &str,
) -> io::Result<Vec<String>> {
    let state = current_state(data_dir, l_name, public_hostname);
    let keys = crate::apply::keys::signing_keys(&state, keys_dir);
    let set = render::render_set(&state.settings, &state.mail, &keys);
    let mut written = Vec::new();
    for file in set.files {
        let path = data_dir.join(&file.path);
        if path.exists() {
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("bootstrap-tmp");
        fs::write(&tmp, &file.content)?;
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(file.mode))?;
        }
        fs::rename(&tmp, &path)?;
        written.push(file.path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("bootstrap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_empty_volume_gets_every_generated_file() {
        let d = dir("empty");
        assert!(!missing_files(&d).is_empty());
        let written =
            ensure_generated(&d, &d.join("keys"), "copies.invalid", "backup.test").unwrap();
        assert_eq!(written.len(), required_files().len());
        assert!(missing_files(&d).is_empty());
        // The empty state: no users, no domains.
        assert_eq!(
            fs::read_to_string(d.join("generated/dovecot/users")).unwrap(),
            ""
        );
        assert_eq!(
            fs::read_to_string(d.join("generated/postfix/relay_domains")).unwrap(),
            ""
        );
        // No state file is created: the setup page still runs.
        assert!(!d.join("settings.toml").exists());
        assert!(!d.join("mail.toml").exists());
    }

    #[test]
    fn existing_files_are_left_alone() {
        let d = dir("existing");
        fs::create_dir_all(d.join("generated/postfix")).unwrap();
        fs::write(d.join("generated/postfix/relay_domains"), "kept\n").unwrap();
        let written =
            ensure_generated(&d, &d.join("keys"), "copies.invalid", "backup.test").unwrap();
        assert!(!written.contains(&"generated/postfix/relay_domains".to_string()));
        assert_eq!(
            fs::read_to_string(d.join("generated/postfix/relay_domains")).unwrap(),
            "kept\n"
        );
        assert!(
            ensure_generated(&d, &d.join("keys"), "copies.invalid", "backup.test")
                .unwrap()
                .is_empty()
        );
    }
}
