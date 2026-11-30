// Helper binary for ticket E4-02 (part 2): check a state file and print either
// "ok" or the list of problems found.
//
// Usage: check-state <settings.toml|mail.toml>
//
// The two small helper binaries (`check-state`, `canon-state`) are tools for
// tests and for the operator guide's emergency chapter; they stay out of the
// production image (decided in E4-02).

#[path = "../state/mod.rs"]
mod state;

use std::path::Path;

use state::{Mail, Settings, StateError};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 {
        eprintln!("usage: check-state <settings.toml|mail.toml>");
        std::process::exit(2);
    }
    let path = Path::new(&args[0]);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    let result: Result<(), StateError> = if stem.starts_with("settings") {
        Settings::read(path).map(|_| ())
    } else if stem.starts_with("mail") {
        Mail::read(path).map(|_| ())
    } else {
        Err(StateError::InvalidStateFile {
            file: file_name.clone(),
            message: "unsupported file name; expected settings.toml or mail.toml".to_string(),
        })
    };
    match result {
        Ok(_) => {
            println!("ok");
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
