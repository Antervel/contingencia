// State schema migration at start (ticket E5-09, step 11).
//
// Before anything reads the state, the service compares the schema version
// declared in `settings.toml` (the version of the whole state) with the one
// this release knows (`SCHEMA_VERSION`):
//   - equal: nothing to do;
//   - newer: refused with a clear message, nothing written (the state of a
//     newer release; a rollback restores the backup taken before the upgrade);
//   - older: a safety copy of both state files is written and read back
//     first, then each migration step runs in order, the result is validated
//     as the new schema, and only then the files are replaced (atomically).
// A failure at any point leaves the state files as they were.
//
// The production build has no migration step (schema 1). The test build
// (`--features test-migration`) knows schema 2: an added optional field,
// to prove the mechanism (docs/UPGRADE.md, docs/FINDINGS-E5.md E5-09).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{write_state_file, Settings, SCHEMA_VERSION};

/// Folder of the safety copies, inside the configuration folder (so a backup
/// of the configuration includes them).
pub const SAFETY_DIR: &str = "migration-safety";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MigrateError {
    #[error(
        "settings.toml has schema version {found}, newer than this release knows ({known}): \
         it was written by a newer release. Start that release again, or restore the backup \
         taken before the upgrade (docs/UPGRADE.md, rollback). Nothing was changed"
    )]
    Newer { found: u32, known: u32 },

    #[error(
        "cannot migrate the state from schema version {from} to {to}: {message}. \
         The state files were not changed{copy}"
    )]
    Failed {
        from: u32,
        to: u32,
        message: String,
        copy: String,
    },
}

/// What a migration did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Migrated {
    pub from: u32,
    pub to: u32,
    pub safety_copy: PathBuf,
}

/// One migration step: the settings document of version N becomes version
/// N+1 (the step sets the new `schema_version` itself).
type Step = fn(&mut toml::Table) -> Result<(), String>;

/// The steps, index 0 = from schema 1 to 2, and so on.
#[cfg(not(feature = "test-migration"))]
const STEPS: &[Step] = &[];

#[cfg(feature = "test-migration")]
const STEPS: &[Step] = &[test_step_1_to_2];

/// The test migration (schema 1 to 2): an added optional field. The test
/// build can be made to fail here (CONTINGENCY_TEST_MIGRATION_FAIL=1), to
/// test an upgrade whose migration fails.
#[cfg(feature = "test-migration")]
fn test_step_1_to_2(settings: &mut toml::Table) -> Result<(), String> {
    if std::env::var("CONTINGENCY_TEST_MIGRATION_FAIL").as_deref() == Ok("1") {
        return Err("the test migration was told to fail".to_string());
    }
    settings.insert("schema_version".to_string(), toml::Value::Integer(2));
    settings.insert("site_note".to_string(), toml::Value::String(String::new()));
    Ok(())
}

/// The schema version a settings document declares, read leniently (the
/// strict reader of this release would refuse an older or newer document).
fn declared_version(text: &str) -> Option<u32> {
    let table: toml::Table = text.parse().ok()?;
    table
        .get("schema_version")?
        .as_integer()
        .and_then(|v| u32::try_from(v).ok())
}

/// Migrate the state in `config_dir` to this release's schema, if needed.
/// `stamp` names the safety copy (a time, made safe for a file name).
/// A missing or unreadable settings file is left to the normal reader.
pub fn migrate_at_start(config_dir: &Path, stamp: &str) -> Result<Option<Migrated>, MigrateError> {
    let settings_path = config_dir.join("settings.toml");
    let Ok(text) = fs::read_to_string(&settings_path) else {
        return Ok(None);
    };
    let Some(found) = declared_version(&text) else {
        return Ok(None);
    };
    if found == SCHEMA_VERSION {
        return Ok(None);
    }
    if found > SCHEMA_VERSION {
        return Err(MigrateError::Newer {
            found,
            known: SCHEMA_VERSION,
        });
    }
    let failed = |message: String, copy: &str| MigrateError::Failed {
        from: found,
        to: SCHEMA_VERSION,
        message,
        copy: copy.to_string(),
    };
    if found == 0 || (SCHEMA_VERSION - found) as usize > STEPS.len() {
        return Err(failed(
            format!("this release has no migration from schema version {found}"),
            "",
        ));
    }

    // 1. The safety copy, written and read back before anything changes.
    let stamp: String = stamp
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let copy_dir = config_dir
        .join(SAFETY_DIR)
        .join(format!("schema-{found}-{stamp}"));
    safety_copy(config_dir, &copy_dir).map_err(|e| {
        failed(
            format!(
                "the safety copy could not be written in {}: {e}",
                copy_dir.display()
            ),
            "",
        )
    })?;
    let copy_note = format!("; the safety copy is in {}", copy_dir.display());

    // 2. The steps, on the parsed document; then the result must be a valid
    //    state of this release.
    let mut table: toml::Table = text
        .parse()
        .map_err(|e| failed(format!("settings.toml cannot be parsed: {e}"), &copy_note))?;
    for step in &STEPS[(found - 1) as usize..(SCHEMA_VERSION - 1) as usize] {
        step(&mut table).map_err(|e| failed(e, &copy_note))?;
    }
    let migrated = toml::to_string(&table).map_err(|e| {
        failed(
            format!("cannot write the migrated settings: {e}"),
            &copy_note,
        )
    })?;
    let settings = Settings::from_toml(&migrated).map_err(|e| {
        failed(
            format!("the migrated settings are not valid: {e}"),
            &copy_note,
        )
    })?;

    // 3. Only now the file is replaced (atomic rename; mail.toml has no
    //    version and no step changes it yet).
    write_state_file(&settings_path, &settings.to_canonical())
        .map_err(|e| failed(e.to_string(), &copy_note))?;
    Ok(Some(Migrated {
        from: found,
        to: SCHEMA_VERSION,
        safety_copy: copy_dir,
    }))
}

/// Copy both state files into `copy_dir` (owner-only), flush them to disk and
/// read them back.
fn safety_copy(config_dir: &Path, copy_dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(copy_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(copy_dir, fs::Permissions::from_mode(0o700))?;
    }
    for name in ["settings.toml", "mail.toml"] {
        let source = config_dir.join(name);
        if !source.exists() {
            continue;
        }
        let bytes = fs::read(&source)?;
        let target = copy_dir.join(name);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o600))?;
        }
        if fs::read(&target)? != bytes {
            return Err(std::io::Error::other(format!(
                "{} differs after the copy",
                target.display()
            )));
        }
    }
    if let Ok(dir) = fs::File::open(copy_dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The failing-step switch is an environment variable: the tests that
    // run a migration take turns.
    #[cfg(feature = "test-migration")]
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("migrate-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn settings_text(version: u32) -> String {
        format!(
            "schema_version = {version}\npublic_hostname = \"backup.client.test\"\n\
             main = \"main.client.test\"\nl_name = \"l.test\"\nqueue_lifetime_days = 100\n\
             accept_any_recipient = false\ndkim_selector = \"contingency\"\n\
             submission_rate_limit = 1\n\n[admin]\npassword_hash = \"$argon2id$v=19$x\"\n"
        )
    }

    #[test]
    fn same_version_changes_nothing() {
        let d = dir("same");
        let text = settings_text(SCHEMA_VERSION);
        fs::write(d.join("settings.toml"), &text).unwrap();
        assert_eq!(migrate_at_start(&d, "t").unwrap(), None);
        assert_eq!(fs::read_to_string(d.join("settings.toml")).unwrap(), text);
        assert!(!d.join(SAFETY_DIR).exists());
    }

    #[test]
    fn missing_or_unparsable_settings_are_left_to_the_reader() {
        let d = dir("missing");
        assert_eq!(migrate_at_start(&d, "t").unwrap(), None);
        fs::write(d.join("settings.toml"), "not toml [").unwrap();
        assert_eq!(migrate_at_start(&d, "t").unwrap(), None);
    }

    #[test]
    fn a_newer_schema_is_refused_and_nothing_written() {
        let d = dir("newer");
        let text = settings_text(SCHEMA_VERSION + 1);
        fs::write(d.join("settings.toml"), &text).unwrap();
        let err = migrate_at_start(&d, "t").unwrap_err();
        assert_eq!(
            err,
            MigrateError::Newer {
                found: SCHEMA_VERSION + 1,
                known: SCHEMA_VERSION
            }
        );
        assert!(err.to_string().contains("newer than this release knows"));
        assert_eq!(fs::read_to_string(d.join("settings.toml")).unwrap(), text);
        assert!(!d.join(SAFETY_DIR).exists());
    }

    #[test]
    fn an_unknown_older_schema_is_refused() {
        let d = dir("zero");
        let text = settings_text(0);
        fs::write(d.join("settings.toml"), &text).unwrap();
        let err = migrate_at_start(&d, "t").unwrap_err();
        assert!(err
            .to_string()
            .contains("no migration from schema version 0"));
        assert_eq!(fs::read_to_string(d.join("settings.toml")).unwrap(), text);
    }

    #[cfg(feature = "test-migration")]
    #[test]
    fn the_test_migration_copies_first_then_writes_schema_2() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir("one-to-two");
        let old = settings_text(1);
        fs::write(d.join("settings.toml"), &old).unwrap();
        fs::write(d.join("mail.toml"), "# mail\n").unwrap();
        let done = migrate_at_start(&d, "2026-12-30T10:00:00Z")
            .unwrap()
            .unwrap();
        assert_eq!((done.from, done.to), (1, 2));
        assert_eq!(
            fs::read_to_string(done.safety_copy.join("settings.toml")).unwrap(),
            old
        );
        assert_eq!(
            fs::read_to_string(done.safety_copy.join("mail.toml")).unwrap(),
            "# mail\n"
        );
        let new = fs::read_to_string(d.join("settings.toml")).unwrap();
        assert!(new.contains("schema_version = 2\n"), "{new}");
        assert!(new.contains("site_note = \"\"\n"), "{new}");
        assert!(Settings::read(&d.join("settings.toml")).is_ok());
        // A second start: nothing to do.
        assert_eq!(migrate_at_start(&d, "later").unwrap(), None);
    }

    #[cfg(feature = "test-migration")]
    #[test]
    fn no_safety_copy_means_no_migration() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir("no-copy");
        let old = settings_text(1);
        fs::write(d.join("settings.toml"), &old).unwrap();
        // A file where the safety folder must go: the copy cannot be made.
        fs::write(d.join(SAFETY_DIR), "in the way").unwrap();
        let err = migrate_at_start(&d, "t").unwrap_err();
        assert!(err.to_string().contains("safety copy could not be written"));
        assert_eq!(fs::read_to_string(d.join("settings.toml")).unwrap(), old);
    }

    #[cfg(feature = "test-migration")]
    #[test]
    fn a_failing_step_leaves_the_files_and_keeps_the_copy() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = dir("step-fails");
        let old = settings_text(1);
        fs::write(d.join("settings.toml"), &old).unwrap();
        std::env::set_var("CONTINGENCY_TEST_MIGRATION_FAIL", "1");
        let err = migrate_at_start(&d, "t");
        std::env::remove_var("CONTINGENCY_TEST_MIGRATION_FAIL");
        let err = err.unwrap_err();
        assert!(err.to_string().contains("told to fail"), "{err}");
        assert!(err.to_string().contains("the safety copy is in"), "{err}");
        assert_eq!(fs::read_to_string(d.join("settings.toml")).unwrap(), old);
    }
}
