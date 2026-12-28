#![allow(dead_code)]
// The apply journal (ticket E4-09, part A).
//
// A small, plain-text, append-only file in the data folder
// (`journal`) that records each apply: its start, each step as it
// begins and ends, the commit, the pending deletions and the result.
// Each line is written and flushed to disk before the action it
// announces begins (write-ahead), so after a crash the last lines
// say how far the apply got. It never holds a secret: step names,
// state identifiers, counts and result texts only.
//
// Line format (docs/JOURNAL.md):
//
//   <apply id> <time> <event> [<detail>]
//
// The file keeps the records of the last KEEP_APPLIES applies; it is
// rotated by writing the kept lines to a temporary file and renaming
// it over the journal. A last line without its newline (a write cut
// by a crash) is ignored by the reader and reported.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The file name of the journal in the data folder.
pub const JOURNAL_FILE_NAME: &str = "journal";

/// How many applies the journal keeps (the epic's open decision:
/// the last 20 results are kept and shown).
pub const KEEP_APPLIES: usize = 20;

/// One event of an apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The apply begins: the state identifiers before and after, and
    /// the plan summary.
    Begin {
        old_state: String,
        new_state: String,
        summary: String,
    },
    /// A step is about to run.
    StepBegin(String),
    /// A step ran.
    StepEnd(String),
    /// The new state file is about to be written (the commit point).
    CommitBegin(String),
    /// The new state file was written: the commit happened.
    Commit(String),
    /// The pending deletions written before the commit.
    Pending(usize),
    /// The apply ended, with its result.
    End(String),
    /// A reconcile begins.
    ReconcileBegin,
    /// A reconcile ended: what it found and fixed.
    Reconciled(String),
}

impl Event {
    fn name(&self) -> &'static str {
        match self {
            Event::Begin { .. } => "begin",
            Event::StepBegin(_) => "step-begin",
            Event::StepEnd(_) => "step-end",
            Event::CommitBegin(_) => "commit-begin",
            Event::Commit(_) => "commit",
            Event::Pending(_) => "pending",
            Event::End(_) => "end",
            Event::ReconcileBegin => "reconcile-begin",
            Event::Reconciled(_) => "reconciled",
        }
    }

    fn detail(&self) -> String {
        match self {
            Event::Begin {
                old_state,
                new_state,
                summary,
            } => format!("old={old_state} new={new_state} {summary}"),
            Event::StepBegin(s)
            | Event::StepEnd(s)
            | Event::CommitBegin(s)
            | Event::Commit(s)
            | Event::End(s)
            | Event::Reconciled(s) => s.clone(),
            Event::Pending(n) => n.to_string(),
            Event::ReconcileBegin => String::new(),
        }
    }

    fn parse(name: &str, detail: &str) -> Option<Event> {
        Some(match name {
            "begin" => {
                let mut parts = detail.splitn(3, ' ');
                let old_state = parts.next()?.strip_prefix("old=")?.to_string();
                let new_state = parts.next()?.strip_prefix("new=")?.to_string();
                Event::Begin {
                    old_state,
                    new_state,
                    summary: parts.next().unwrap_or("").to_string(),
                }
            }
            "step-begin" => Event::StepBegin(detail.to_string()),
            "step-end" => Event::StepEnd(detail.to_string()),
            "commit-begin" => Event::CommitBegin(detail.to_string()),
            "commit" => Event::Commit(detail.to_string()),
            "pending" => Event::Pending(detail.parse().ok()?),
            "end" => Event::End(detail.to_string()),
            "reconcile-begin" => Event::ReconcileBegin,
            "reconciled" => Event::Reconciled(detail.to_string()),
            _ => return None,
        })
    }
}

/// One line of the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub time: String,
    pub event: Event,
}

impl fmt::Display for Record {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let detail = one_line(&self.event.detail());
        if detail.is_empty() {
            write!(f, "{} {} {}", self.id, self.time, self.event.name())
        } else {
            write!(
                f,
                "{} {} {} {detail}",
                self.id,
                self.time,
                self.event.name()
            )
        }
    }
}

impl Record {
    fn parse(line: &str) -> Option<Record> {
        let mut parts = line.splitn(4, ' ');
        let id = parts.next()?.to_string();
        let time = parts.next()?.to_string();
        let name = parts.next()?;
        let detail = parts.next().unwrap_or("");
        Some(Record {
            id,
            time,
            event: Event::parse(name, detail)?,
        })
    }
}

/// What the reader found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reading {
    /// The records, in order.
    pub records: Vec<Record>,
    /// The last line had no newline (a write cut by a crash) and was
    /// ignored.
    pub damaged_tail: bool,
    /// Lines that could not be read (reported, skipped).
    pub unreadable: usize,
}

/// The records of one apply, from the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyRecord {
    pub id: String,
    pub records: Vec<Record>,
}

impl ApplyRecord {
    /// The state identifiers the apply started from and aimed at.
    pub fn states(&self) -> Option<(&str, &str)> {
        self.records.iter().find_map(|r| match &r.event {
            Event::Begin {
                old_state,
                new_state,
                ..
            } => Some((old_state.as_str(), new_state.as_str())),
            _ => None,
        })
    }

    /// The apply ended (it wrote its result).
    pub fn finished(&self) -> bool {
        self.records
            .iter()
            .any(|r| matches!(r.event, Event::End(_)))
    }

    /// The commit happened (the new state file was written).
    pub fn committed(&self) -> bool {
        self.records
            .iter()
            .any(|r| matches!(r.event, Event::Commit(_)))
    }

    /// The last step that began.
    pub fn last_step(&self) -> Option<&str> {
        self.records.iter().rev().find_map(|r| match &r.event {
            Event::StepBegin(s) => Some(s.as_str()),
            _ => None,
        })
    }

    /// The result text, if the apply ended.
    pub fn result(&self) -> Option<&str> {
        self.records.iter().rev().find_map(|r| match &r.event {
            Event::End(s) | Event::Reconciled(s) => Some(s.as_str()),
            _ => None,
        })
    }
}

/// The journal of a data folder.
#[derive(Debug, Clone)]
pub struct Journal {
    path: PathBuf,
    keep: usize,
}

impl Journal {
    /// A mark that changes whenever the journal is written (its size and
    /// time): a reader compares two marks to see if an apply or a
    /// reconcile wrote in between. None when the journal does not exist.
    pub fn mark(&self) -> Option<(u64, std::time::SystemTime)> {
        let meta = std::fs::metadata(&self.path).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    }

    /// The journal of the data folder `root`.
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join(JOURNAL_FILE_NAME),
            keep: KEEP_APPLIES,
        }
    }

    /// The journal file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append one record and flush it to disk before returning, so
    /// the action it announces runs only once it is recorded.
    pub fn record(&self, id: &str, event: Event) -> io::Result<()> {
        let record = Record {
            id: id.to_string(),
            time: now_rfc3339(),
            event,
        };
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        // A crash may have left a last line without its newline; the
        // new record starts on a line of its own.
        if ends_without_newline(&self.path)? {
            file.write_all(b"\n")?;
        }
        file.write_all(format!("{record}\n").as_bytes())?;
        file.sync_data()
    }

    /// Read the journal. A missing file is an empty journal.
    pub fn read(&self) -> io::Result<Reading> {
        let content = match fs::read_to_string(&self.path) {
            Ok(content) => content,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Reading::default()),
            Err(e) => return Err(e),
        };
        let mut reading = Reading::default();
        let complete = match content.rfind('\n') {
            Some(end) => {
                reading.damaged_tail = end + 1 < content.len();
                &content[..end + 1]
            }
            None => {
                reading.damaged_tail = !content.is_empty();
                ""
            }
        };
        for line in complete.lines().filter(|l| !l.is_empty()) {
            match Record::parse(line) {
                Some(record) => reading.records.push(record),
                None => reading.unreadable += 1,
            }
        }
        Ok(reading)
    }

    /// The records grouped by apply, oldest first.
    pub fn applies(&self) -> io::Result<Vec<ApplyRecord>> {
        let mut applies: Vec<ApplyRecord> = Vec::new();
        for record in self.read()?.records {
            match applies.iter_mut().find(|a| a.id == record.id) {
                Some(apply) => apply.records.push(record),
                None => applies.push(ApplyRecord {
                    id: record.id.clone(),
                    records: vec![record],
                }),
            }
        }
        Ok(applies)
    }

    /// Whether the last apply or reconcile recorded has not ended (no
    /// `end` or `reconciled` line yet): one is running, or one was
    /// interrupted and the reconcile at the next start handles it.
    pub fn in_progress(&self) -> bool {
        match self.last_apply() {
            Ok(Some(last)) => !last
                .records
                .iter()
                .any(|r| matches!(r.event, Event::End(_) | Event::Reconciled(_))),
            _ => false,
        }
    }

    /// The last apply recorded.
    pub fn last_apply(&self) -> io::Result<Option<ApplyRecord>> {
        Ok(self.applies()?.pop())
    }

    /// Keep only the records of the last `keep` applies: the kept lines
    /// go to a temporary file, which is synced and renamed over the
    /// journal (a crash leaves either the old or the new file).
    pub fn rotate(&self) -> io::Result<()> {
        let applies = self.applies()?;
        if applies.len() <= self.keep {
            return Ok(());
        }
        let mut kept = String::new();
        for apply in &applies[applies.len() - self.keep..] {
            for record in &apply.records {
                kept.push_str(&format!("{record}\n"));
            }
        }
        let tmp = self.path.with_extension("tmp");
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(kept.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&tmp, &self.path)
    }
}

/// Whether a file exists, is not empty and does not end with a newline.
fn ends_without_newline(path: &Path) -> io::Result<bool> {
    match fs::read(path) {
        Ok(content) => Ok(content.last().is_some_and(|b| *b != b'\n')),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// A detail on one line (a newline would start a false record).
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

/// The identifier of a state: a 64-bit FNV-1a hash of the two state
/// files, in hexadecimal. It tells whether the state on disk is the
/// one an apply aimed at; it is not a security measure.
pub fn state_id(settings_toml: &str, mail_toml: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in settings_toml
        .as_bytes()
        .iter()
        .chain(&[0u8])
        .chain(mail_toml.as_bytes())
    {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The current time in seconds since the Unix epoch.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The current time in UTC, RFC 3339, to the second.
pub fn now_rfc3339() -> String {
    rfc3339(unix_now())
}

/// Seconds since the Unix epoch as RFC 3339 UTC.
fn rfc3339(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(name: &str) -> Journal {
        let dir = std::env::temp_dir().join(format!("journal-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Journal::new(&dir)
    }

    #[test]
    fn rfc3339_formats_known_instants() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339(1_798_675_200), "2026-12-31T00:00:00Z");
        assert_eq!(rfc3339(1_798_675_199), "2026-12-30T23:59:59Z");
    }

    #[test]
    fn state_id_changes_with_either_file() {
        let a = state_id("s", "m");
        assert_eq!(a, state_id("s", "m"));
        assert_ne!(a, state_id("s2", "m"));
        assert_ne!(a, state_id("s", "m2"));
        // The separator keeps the two files apart.
        assert_ne!(state_id("ab", "c"), state_id("a", "bc"));
    }

    #[test]
    fn records_round_trip() {
        let j = journal("roundtrip");
        let events = vec![
            Event::Begin {
                old_state: "aa".to_string(),
                new_state: "bb".to_string(),
                summary: "add mailbox dave@client.test".to_string(),
            },
            Event::StepBegin("reload:mta".to_string()),
            Event::StepEnd("reload:mta".to_string()),
            Event::Pending(2),
            Event::CommitBegin("bb".to_string()),
            Event::Commit("bb".to_string()),
            Event::End("Applied and verified".to_string()),
            Event::ReconcileBegin,
            Event::Reconciled("nothing to fix".to_string()),
        ];
        for e in &events {
            j.record("7", e.clone()).unwrap();
        }
        let reading = j.read().unwrap();
        assert!(!reading.damaged_tail);
        assert_eq!(reading.unreadable, 0);
        let read: Vec<Event> = reading.records.into_iter().map(|r| r.event).collect();
        assert_eq!(read, events);
    }

    #[test]
    fn a_detail_never_spans_two_lines() {
        let j = journal("oneline");
        j.record("1", Event::End("line one\nline two".to_string()))
            .unwrap();
        let reading = j.read().unwrap();
        assert_eq!(reading.records.len(), 1);
        assert_eq!(
            reading.records[0].event,
            Event::End("line one line two".to_string())
        );
    }

    #[test]
    fn a_cut_last_line_is_ignored_and_reported() {
        let j = journal("cut");
        j.record("1", Event::StepBegin("swap".to_string())).unwrap();
        let mut file = OpenOptions::new().append(true).open(j.path()).unwrap();
        file.write_all(b"1 2026-12-19T00:00:00Z step-e").unwrap();
        let reading = j.read().unwrap();
        assert!(reading.damaged_tail);
        assert_eq!(reading.records.len(), 1);
        // The next record starts on its own line.
        j.record("2", Event::StepBegin("stage".to_string()))
            .unwrap();
        let reading = j.read().unwrap();
        assert!(!reading.damaged_tail);
        assert_eq!(reading.unreadable, 1);
        assert_eq!(reading.records.len(), 2);
    }

    #[test]
    fn missing_empty_and_garbage_journals_read() {
        let j = journal("garbage");
        assert_eq!(j.read().unwrap(), Reading::default());
        fs::write(j.path(), "").unwrap();
        assert_eq!(j.read().unwrap(), Reading::default());
        fs::write(j.path(), "garbage\n\u{0}\u{1}\n").unwrap();
        let reading = j.read().unwrap();
        assert!(reading.records.is_empty());
        assert_eq!(reading.unreadable, 2);
        assert!(j.last_apply().unwrap().is_none());
    }

    #[test]
    fn the_last_apply_tells_how_far_it_got() {
        let j = journal("last");
        j.record(
            "3",
            Event::Begin {
                old_state: "aa".to_string(),
                new_state: "bb".to_string(),
                summary: String::new(),
            },
        )
        .unwrap();
        j.record("3", Event::StepBegin("swap".to_string())).unwrap();
        let last = j.last_apply().unwrap().unwrap();
        assert_eq!(last.states(), Some(("aa", "bb")));
        assert!(!last.finished());
        assert!(!last.committed());
        assert_eq!(last.last_step(), Some("swap"));
        j.record("3", Event::Commit("bb".to_string())).unwrap();
        j.record("3", Event::End("Applied".to_string())).unwrap();
        let last = j.last_apply().unwrap().unwrap();
        assert!(last.committed());
        assert!(last.finished());
        assert_eq!(last.result(), Some("Applied"));
    }

    #[test]
    fn rotation_keeps_the_last_applies() {
        let mut j = journal("rotate");
        j.keep = 3;
        for id in 0..5 {
            j.record(&id.to_string(), Event::End(format!("result {id}")))
                .unwrap();
        }
        j.rotate().unwrap();
        let ids: Vec<String> = j.applies().unwrap().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, vec!["2", "3", "4"]);
        assert!(!j.path().with_extension("tmp").exists());
    }
}
