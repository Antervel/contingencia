// Helper binary for ticket E4-02 (part 3): render a state file in canonical form
// and print it.
//
// Usage: canon-state <settings.toml|mail.toml>
//
// The two small helper binaries (`check-state`, `canon-state`) are tools for
// tests and for the operator guide's emergency chapter; they stay out of the
// production image (decided in E4-02).

#[path = "../state/mod.rs"]
mod state;

use std::path::Path;

use state::{Mail, Settings, StateError};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 1 {
        eprintln!("usage: canon-state <settings.toml|mail.toml>");
        std::process::exit(2);
    }
    let path = Path::new(&args[0]);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string();
    let text = if stem.starts_with("settings") {
        Settings::read(path)?.to_canonical()
    } else if stem.starts_with("mail") {
        Mail::read(path)?.to_canonical()
    } else {
        return Err(StateError::InvalidStateFile {
            file: path.to_string_lossy().to_string(),
            message: "unsupported file name; expected settings.toml or mail.toml".to_string(),
        }
        .into());
    };
    print!("{text}");
    Ok(())
}
