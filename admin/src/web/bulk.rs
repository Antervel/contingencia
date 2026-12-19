// The bulk edit of a domain's mailboxes (ticket E4-13, part B): the text
// format, the parser, and the difference with the current mailboxes.
//
// Format (one mailbox per line):
//   <local part or full address>,<password>
// - lines beginning with `#` and blank lines are ignored;
// - a full address must belong to this domain (another domain is an error);
// - a blank password keeps the current one (an error for a new mailbox);
// - the password field follows the usual quoting of comma-separated files:
//   unquoted, it ends at the end of the line and its outer spaces are
//   removed; quoted ("..."), it is taken exactly, with "" for a quote, so
//   commas, quotes and outer spaces can be part of a password;
// - every mailbox of the domain that is not listed is deleted (the list is
//   the whole set);
// - at most MAX_LINES lines and MAX_BYTES bytes.

use crate::secrets::{self, Secret};
use std::collections::BTreeSet;

/// The most lines of a bulk list (the epic's limit: 1000 mailboxes).
pub const MAX_LINES: usize = 1000;
/// The largest bulk list (bytes).
pub const MAX_BYTES: usize = 512 * 1024;

/// One mailbox of a parsed list.
pub struct Line {
    pub line: usize,
    pub local_part: String,
    /// None: keep the current password.
    pub password: Option<Secret>,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the password.
        f.debug_struct("Line")
            .field("line", &self.line)
            .field("local_part", &self.local_part)
            .field("password_given", &self.password.is_some())
            .finish()
    }
}

/// A problem of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The line number (1-based; 0 for the whole text).
    pub line: usize,
    pub message: String,
}

/// The difference between a parsed list and the current mailboxes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: Vec<String>,
}

/// Split a line into the address field and the password field.
fn split(line: &str) -> Result<(&str, Option<String>), &'static str> {
    let Some((address, rest)) = line.split_once(',') else {
        return Ok((line.trim(), None));
    };
    let rest_trimmed = rest.trim_start();
    if let Some(quoted) = rest_trimmed.strip_prefix('"') {
        let mut password = String::new();
        let mut chars = quoted.chars().peekable();
        loop {
            match chars.next() {
                Some('"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    password.push('"');
                }
                Some('"') => break,
                Some(c) => password.push(c),
                None => return Err("a quoted password has no closing quote"),
            }
        }
        if !chars.collect::<String>().trim().is_empty() {
            return Err("there is text after the closing quote of the password");
        }
        return Ok((address.trim(), Some(password)));
    }
    let password = rest.trim();
    Ok((
        address.trim(),
        (!password.is_empty()).then(|| password.to_string()),
    ))
}

/// Parse a bulk list for `domain`. `existing` are the local parts the domain
/// has now. Every problem is reported, each with its line.
pub fn parse(
    text: &str,
    domain: &str,
    existing: &BTreeSet<String>,
) -> Result<Vec<Line>, Vec<Problem>> {
    let mut problems = Vec::new();
    if text.len() > MAX_BYTES {
        return Err(vec![Problem {
            line: 0,
            message: format!("The list is larger than {} KiB.", MAX_BYTES / 1024),
        }]);
    }
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let content = raw.trim_end_matches('\r');
        if content.trim().is_empty() || content.trim_start().starts_with('#') {
            continue;
        }
        count += 1;
        if count > MAX_LINES {
            problems.push(Problem {
                line: number,
                message: format!("More than {MAX_LINES} mailboxes."),
            });
            break;
        }
        let mut fail = |message: String| {
            problems.push(Problem {
                line: number,
                message,
            })
        };
        let (address, password) = match split(content) {
            Ok(parts) => parts,
            Err(e) => {
                fail(format!("Bad format: {e}."));
                continue;
            }
        };
        let address = address.to_lowercase();
        let local_part = match address.split_once('@') {
            Some((local, d)) if d == domain => local.to_string(),
            Some((_, d)) => {
                fail(format!(
                    "{address} belongs to {d}, not to {domain}; a line for another domain is not allowed."
                ));
                continue;
            }
            None => address.clone(),
        };
        if local_part == "_catchall" {
            fail(
                "The catch-all mailbox is managed with the catch-all setting on the domain page."
                    .to_string(),
            );
            continue;
        }
        if !crate::state::is_valid_local_part(&local_part) {
            fail(format!("{local_part} is not a valid mailbox name."));
            continue;
        }
        if !seen.insert(local_part.clone()) {
            fail(format!("{local_part} is listed more than once."));
            continue;
        }
        let password = match password {
            Some(p) => {
                if let Err(e) = secrets::validate_password(&p) {
                    fail(format!("The password of {local_part}: {e}"));
                    continue;
                }
                Some(Secret::new(p))
            }
            None if existing.contains(&local_part) => None,
            None => {
                fail(format!("{local_part} is new and needs a password."));
                continue;
            }
        };
        lines.push(Line {
            line: number,
            local_part,
            password,
        });
    }
    if problems.is_empty() {
        Ok(lines)
    } else {
        Err(problems)
    }
}

/// The difference with the current mailboxes (the catch-all mailbox is
/// never part of it). A listed password for an existing mailbox counts as a
/// change.
pub fn diff(lines: &[Line], existing: &BTreeSet<String>) -> Diff {
    let mut d = Diff::default();
    let listed: BTreeSet<&str> = lines.iter().map(|l| l.local_part.as_str()).collect();
    for line in lines {
        match (existing.contains(&line.local_part), &line.password) {
            (false, _) => d.created.push(line.local_part.clone()),
            (true, Some(_)) => d.changed.push(line.local_part.clone()),
            (true, None) => d.unchanged.push(line.local_part.clone()),
        }
    }
    for local in existing {
        if local != "_catchall" && !listed.contains(local.as_str()) {
            d.deleted.push(local.clone());
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn existing(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn password(line: &Line) -> &str {
        line.password
            .as_ref()
            .map(|p| p.as_password())
            .unwrap_or("")
    }

    #[test]
    fn the_format_reads_local_parts_full_addresses_and_comments() {
        let text =
            "# the list\n\nalice,alice-password-1\nbob@client.test, bob-password-12 \ncarol\n";
        let lines = parse(text, "client.test", &existing(&["carol"])).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(password(&lines[0]), "alice-password-1");
        assert_eq!(
            password(&lines[1]),
            "bob-password-12",
            "unquoted: outer spaces removed"
        );
        assert!(
            lines[2].password.is_none(),
            "blank: keep the current password"
        );
    }

    #[test]
    fn quoted_passwords_keep_commas_quotes_spaces_and_any_script() {
        let text = "a,\"pass,word \"\"1\"\"  \"\nb,\" Пароль-пароль \"\n";
        let lines = parse(text, "client.test", &existing(&[])).unwrap();
        assert_eq!(password(&lines[0]), "pass,word \"1\"  ");
        assert_eq!(password(&lines[1]), " Пароль-пароль ");
    }

    #[test]
    fn every_problem_is_reported_with_its_line() {
        let text = "alice,alice-password-1\n\
                    zoe@other.test,zoe-password-12\n\
                    Alice,another-pass-1\n\
                    bad name,some-password-1\n\
                    newbie\n\
                    short,abc\n\
                    _catchall,catch-password-1\n\
                    q,\"unclosed\n";
        let problems = parse(text, "client.test", &existing(&[])).unwrap_err();
        let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![2, 3, 4, 5, 6, 7, 8], "{problems:?}");
        assert!(problems[0].message.contains("another domain"));
        assert!(
            problems[1].message.contains("more than once"),
            "case-insensitive duplicate"
        );
        assert!(problems[3].message.contains("needs a password"));
        assert!(problems[5].message.contains("catch-all"));
    }

    #[test]
    fn too_many_lines_are_refused() {
        let mut text = String::new();
        for i in 0..=MAX_LINES {
            text.push_str(&format!("u{i},password-{i:06}\n"));
        }
        let problems = parse(&text, "client.test", &existing(&[])).unwrap_err();
        assert!(problems.iter().any(|p| p.message.contains("More than")));
    }

    #[test]
    fn the_difference_counts_created_changed_deleted_and_unchanged() {
        let now = existing(&["alice", "bob", "carol", "_catchall"]);
        let text = "alice,alice-password-9\nbob\ndave,dave-password-1\n";
        let lines = parse(text, "client.test", &now).unwrap();
        let d = diff(&lines, &now);
        assert_eq!(d.created, vec!["dave"]);
        assert_eq!(d.changed, vec!["alice"]);
        assert_eq!(d.unchanged, vec!["bob"]);
        assert_eq!(
            d.deleted,
            vec!["carol"],
            "the catch-all is never deleted by a list"
        );
    }
}
