// List of known commands (Epic 4, ticket E4-05, part A).
//
// The list of known commands is written once, in this one file (ticket
// E4-05, step 3). Each entry records the program, the fixed arguments,
// where validated values go, whether standard input is used, the
// timeout and the maximum output size.

/// The timeout for a known command.
pub const KNOWN_COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The maximum output size of a known command (bytes).
pub const KNOWN_COMMAND_MAX_OUTPUT: usize = 64 * 1024;

/// The maximum output size of a batched lookup (bytes): the answers for a
/// whole table at the scale target of the epic (1000 mailboxes, about 100
/// bytes per line, several tables) fit with room to spare.
pub const BATCH_LOOKUP_MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// The longest time of a batched lookup.
pub const BATCH_LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// A known command (ticket E4-05, step 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownCommand {
    /// Check the configuration: `postconf -n` (mta).
    CheckConfig,
    /// Reload the mail server: `apply-settings reload` (mta), the fixed helper
    /// that applies the rendered settings with postconf, then runs `postfix
    /// reload` (ticket E4-11).
    Reload,
    /// Query a table for one or several keys: `postmap -q <key> <file>` (mta).
    QueryTable { key: String, file: String },
    /// Query a table for many keys at once (ticket E4-08, step 2):
    /// `postmap -q - <file>` (mta), the keys on standard input, one per
    /// line; the answer is one `key<TAB>value` line per key found.
    QueryTableBatch { file: String },
    /// Print the effective value of a setting: `postconf <setting>` (mta).
    PrintSetting { setting: String },
    /// Print the effective value of a service parameter of master.cf:
    /// `postconf -P <service>/<type>/<parameter>` (mta).
    PrintServiceSetting { setting: String },
    /// List the queue in machine-readable form: `postqueue -j` (mta).
    ListQueue,
    /// Flush the queue: `postqueue -f` (mta).
    FlushQueue,
    /// Look up a user (one or several names): `doveadm user <user>` (imap).
    LookUpUser { user: String },
    /// Look up the home of several users at once (ticket E4-08, step 2):
    /// `doveadm user -f home <user>...` (imap). One home line per user found;
    /// a missing user is named on standard error, and the exit code is 67
    /// when any is missing.
    LookUpUserHomes { users: Vec<String> },
    /// Test authentication for a user: `doveadm auth test <user>` with
    /// the password on standard input (imap).
    TestAuth { user: String },
    /// Delete mailbox directories through the fixed helper (imap), many at once:
    /// it answers one "deleted <domain> <local_part>" line per mailbox handled.
    DeleteMailbox { pairs: Vec<(String, String)> },
    /// List the mailbox directories for the orphan check through the fixed
    /// helper `list-mailboxes` (imap): one `<domain> <local_part>` per line.
    ListMailboxes,
    /// Run the key generator for a domain (dkim).
    RunKeyGenerator { domain: String },
    /// Print the loaded domains (dkim).
    ListDkimDomains,
    /// The offline signing probe for a domain (dkim).
    OfflineSigningProbe { domain: String },
}

impl KnownCommand {
    /// The service the command belongs to.
    pub fn service(&self) -> crate::docker::service::Service {
        match self {
            KnownCommand::CheckConfig
            | KnownCommand::Reload
            | KnownCommand::QueryTable { .. }
            | KnownCommand::QueryTableBatch { .. }
            | KnownCommand::PrintSetting { .. }
            | KnownCommand::PrintServiceSetting { .. }
            | KnownCommand::ListQueue
            | KnownCommand::FlushQueue => crate::docker::service::Service::Mta,
            KnownCommand::LookUpUser { .. }
            | KnownCommand::LookUpUserHomes { .. }
            | KnownCommand::TestAuth { .. }
            | KnownCommand::DeleteMailbox { .. }
            | KnownCommand::ListMailboxes => crate::docker::service::Service::Imap,
            KnownCommand::RunKeyGenerator { .. }
            | KnownCommand::ListDkimDomains
            | KnownCommand::OfflineSigningProbe { .. } => crate::docker::service::Service::Dkim,
        }
    }

    /// The program of the command.
    pub fn program(&self) -> &'static str {
        match self {
            KnownCommand::CheckConfig => "postconf",
            KnownCommand::Reload => "apply-settings",
            KnownCommand::QueryTable { .. } => "postmap",
            KnownCommand::QueryTableBatch { .. } => "postmap",
            KnownCommand::PrintSetting { .. } => "postconf",
            KnownCommand::PrintServiceSetting { .. } => "postconf",
            KnownCommand::ListQueue | KnownCommand::FlushQueue => "postqueue",
            KnownCommand::LookUpUser { .. } => "doveadm",
            KnownCommand::LookUpUserHomes { .. } => "doveadm",
            KnownCommand::TestAuth { .. } => "doveadm",
            KnownCommand::DeleteMailbox { .. } => "delete-mailbox",
            KnownCommand::ListMailboxes => "list-mailboxes",
            KnownCommand::RunKeyGenerator { .. } => "dkim-gen",
            KnownCommand::ListDkimDomains => "dkim-list",
            KnownCommand::OfflineSigningProbe { .. } => "dkim-verify",
        }
    }

    /// The fixed arguments (without the validated values).
    pub fn fixed_args(&self) -> Vec<&'static str> {
        match self {
            KnownCommand::CheckConfig => vec!["-n"],
            KnownCommand::Reload => vec!["reload"],
            KnownCommand::QueryTable { .. } => vec!["-q"],
            KnownCommand::QueryTableBatch { .. } => vec!["-q", "-"],
            KnownCommand::PrintSetting { .. } => vec![],
            KnownCommand::PrintServiceSetting { .. } => vec!["-P"],
            KnownCommand::ListQueue => vec!["-j"],
            KnownCommand::FlushQueue => vec!["-f"],
            KnownCommand::LookUpUser { .. } => vec!["user"],
            KnownCommand::LookUpUserHomes { .. } => vec!["user", "-f", "home"],
            KnownCommand::TestAuth { .. } => vec!["auth", "test"],
            KnownCommand::DeleteMailbox { .. } => vec![],
            KnownCommand::ListMailboxes => vec![],
            KnownCommand::RunKeyGenerator { .. } => vec![],
            KnownCommand::ListDkimDomains => vec![],
            KnownCommand::OfflineSigningProbe { .. } => vec![],
        }
    }

    /// Whether the command reads the password from standard input
    /// (the authentication test reads the password on standard input).
    pub fn uses_stdin(&self) -> bool {
        matches!(
            self,
            KnownCommand::TestAuth { .. } | KnownCommand::QueryTableBatch { .. }
        )
    }

    /// The timeout of a known command.
    pub fn timeout(&self) -> std::time::Duration {
        match self {
            KnownCommand::QueryTableBatch { .. } | KnownCommand::LookUpUserHomes { .. } => {
                BATCH_LOOKUP_TIMEOUT
            }
            // A refused login waits out Dovecot's failure delay, which grows
            // with repeated failures (up to 15 s).
            KnownCommand::TestAuth { .. } => BATCH_LOOKUP_TIMEOUT,
            _ => KNOWN_COMMAND_TIMEOUT,
        }
    }

    /// The maximum output size of a known command.
    pub fn max_output(&self) -> usize {
        match self {
            KnownCommand::QueryTableBatch { .. } | KnownCommand::LookUpUserHomes { .. } => {
                BATCH_LOOKUP_MAX_OUTPUT
            }
            _ => KNOWN_COMMAND_MAX_OUTPUT,
        }
    }

    /// The validated arguments for the command.
    pub fn args(&self, validated: &[String]) -> Vec<String> {
        let mut args: Vec<String> = vec![self.program().to_string()];
        args.extend(self.fixed_args().iter().map(|s| s.to_string()));
        match self {
            KnownCommand::QueryTable { key, file } => {
                args.push(key.clone());
                args.push(file.clone());
            }
            KnownCommand::QueryTableBatch { file } => {
                args.push(file.clone());
            }
            KnownCommand::PrintSetting { setting } => {
                args.push(setting.clone());
            }
            KnownCommand::PrintServiceSetting { setting } => {
                args.push(setting.clone());
            }
            KnownCommand::LookUpUser { user } => {
                args.push(user.clone());
            }
            KnownCommand::LookUpUserHomes { users } => {
                args.extend(users.iter().cloned());
            }
            KnownCommand::TestAuth { user } => {
                args.push(user.clone());
            }
            KnownCommand::DeleteMailbox { pairs } => {
                for (domain, local_part) in pairs {
                    args.push(domain.clone());
                    args.push(local_part.clone());
                }
            }
            KnownCommand::RunKeyGenerator { domain } => {
                args.push(domain.clone());
            }
            KnownCommand::OfflineSigningProbe { domain } => {
                args.push(domain.clone());
            }
            _ => {}
        }
        let _ = validated;
        args
    }
}

impl KnownCommand {
    /// The list of all known commands (the single source of truth).
    pub fn all() -> Vec<KnownCommand> {
        vec![
            KnownCommand::CheckConfig,
            KnownCommand::Reload,
            KnownCommand::QueryTable {
                key: String::new(),
                file: String::new(),
            },
            KnownCommand::QueryTableBatch {
                file: String::new(),
            },
            KnownCommand::PrintSetting {
                setting: String::new(),
            },
            KnownCommand::PrintServiceSetting {
                setting: String::new(),
            },
            KnownCommand::ListQueue,
            KnownCommand::FlushQueue,
            KnownCommand::LookUpUser {
                user: String::new(),
            },
            KnownCommand::LookUpUserHomes { users: Vec::new() },
            KnownCommand::TestAuth {
                user: String::new(),
            },
            KnownCommand::DeleteMailbox { pairs: Vec::new() },
            KnownCommand::ListMailboxes,
            KnownCommand::RunKeyGenerator {
                domain: String::new(),
            },
            KnownCommand::ListDkimDomains,
            KnownCommand::OfflineSigningProbe {
                domain: String::new(),
            },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_of_known_commands() {
        for command in KnownCommand::all() {
            let service = command.service();
            assert!(
                service.allows_run_command()
                    || matches!(
                        command,
                        KnownCommand::DeleteMailbox { .. }
                            | KnownCommand::TestAuth { .. }
                            | KnownCommand::LookUpUser { .. }
                    ),
                "command {command:?} must be allowed for its service"
            );
        }
    }

    #[test]
    fn check_config_args() {
        assert_eq!(KnownCommand::CheckConfig.args(&[]), vec!["postconf", "-n"]);
    }

    #[test]
    fn query_table_args() {
        let command = KnownCommand::QueryTable {
            key: "alice".to_string(),
            file: "/tmp/x".to_string(),
        };
        assert_eq!(command.args(&[]), vec!["postmap", "-q", "alice", "/tmp/x"]);
    }

    /// No known command runs a shell: every program is a fixed binary or
    /// a fixed helper, and user values are separate arguments (ticket
    /// E4-15, step 6).
    #[test]
    fn no_known_command_uses_a_shell() {
        for command in KnownCommand::all() {
            let program = command.program();
            assert!(
                !matches!(
                    program,
                    "sh" | "bash" | "dash" | "/bin/sh" | "/bin/bash" | "env"
                ),
                "{command:?} runs {program}"
            );
            assert!(!program.contains(' '), "{command:?}: {program}");
        }
    }

    /// The Docker API is used only by the control layer (ticket E4-15,
    /// step 6): no other source file names the Docker library.
    #[test]
    fn only_the_control_layer_talks_to_docker() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        let mut pending = vec![src.clone()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.starts_with(src.join("docker"))
                {
                    let content = std::fs::read_to_string(&path).unwrap();
                    if content.contains("bollard") {
                        offenders.push(path.display().to_string());
                    }
                }
            }
        }
        assert!(
            offenders.is_empty(),
            "Docker used outside docker/: {offenders:?}"
        );
    }

    /// The exact command lines of the commands the verification relies
    /// on (the login test once ran `doveadm <user>`, a usage error,
    /// because its fixed arguments were missing; the fake did not see it).
    #[test]
    fn verification_command_lines() {
        let user = "alice@client.test".to_string();
        assert_eq!(
            KnownCommand::TestAuth { user: user.clone() }.args(&[]),
            vec!["doveadm", "auth", "test", "alice@client.test"]
        );
        assert_eq!(
            KnownCommand::LookUpUserHomes {
                users: vec![user.clone(), "bob@client.test".to_string()]
            }
            .args(&[]),
            vec![
                "doveadm",
                "user",
                "-f",
                "home",
                "alice@client.test",
                "bob@client.test"
            ]
        );
        assert_eq!(
            KnownCommand::QueryTableBatch {
                file: "texthash:/config/x".to_string()
            }
            .args(&[]),
            vec!["postmap", "-q", "-", "texthash:/config/x"]
        );
        assert_eq!(
            KnownCommand::ListMailboxes.args(&[]),
            vec!["list-mailboxes"]
        );
        assert_eq!(KnownCommand::ListDkimDomains.args(&[]), vec!["dkim-list"]);
    }

    #[test]
    fn test_auth_uses_stdin() {
        assert!(KnownCommand::TestAuth {
            user: "alice".to_string()
        }
        .uses_stdin());
        assert!(!KnownCommand::CheckConfig.uses_stdin());
    }

    #[test]
    fn shell_metacharacters_arrive_as_one_literal_argument() {
        // The no-shell rule: a value containing shell characters must
        // arrive in the container as one literal argument, never be
        // interpreted by a shell.
        let command = KnownCommand::LookUpUser {
            user: "a; touch /tmp/pwned".to_string(),
        };
        let args = command.args(&[]);
        assert_eq!(
            args,
            vec![
                "doveadm".to_string(),
                "user".to_string(),
                "a; touch /tmp/pwned".to_string()
            ]
        );
        assert_eq!(
            args.len(),
            3,
            "the program, the fixed argument and the one literal argument"
        );
    }
}
