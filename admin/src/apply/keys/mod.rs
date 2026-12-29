#![allow(dead_code)]
// Key creation and deletion (ticket E4-08, part B).
//
// The keys volume: one folder per signing domain, with the
// private key (`<domain>.key`) and the public record
// (`<domain>.txt`). The private key name is the one the
// generated key table points the signer at
// (`/keys/<domain>/<domain>.key`, reference/generated/dkim/
// keytable, technical.md section 4.3). The private key
// never appears in logs, progress, journal or the DNS
// text.

use crate::apply::plan::StateSet;
use crate::docker::interface::DockerControl;
use crate::docker::known_commands::KnownCommand;
use crate::docker::service::Service;
use base64::Engine;
use std::fs;
use std::path::{Path, PathBuf};

/// The keys volume for a config volume root: the
/// `dkim-keys` folder next to the config volume's
/// parent (for example `/data/config` and
/// `/data/dkim-keys`).
pub fn keys_dir_for(volume_root: &Path) -> PathBuf {
    match volume_root.parent() {
        Some(parent) => parent.join("dkim-keys"),
        None => volume_root.join("dkim-keys"),
    }
}

/// The key folder of a domain: `<keys_dir>/<domain>`.
pub fn key_dir(keys_dir: &Path, domain: &str) -> PathBuf {
    keys_dir.join(domain)
}

/// The key file paths of a domain: the private key
/// (`<domain>.key`, the file the key table names) and
/// the public record (`<domain>.txt`).
pub fn key_paths(keys_dir: &Path, domain: &str) -> (PathBuf, PathBuf) {
    let dir = key_dir(keys_dir, domain);
    (
        dir.join(format!("{domain}.key")),
        dir.join(format!("{domain}.txt")),
    )
}

/// Whether the key of a domain is present: the key
/// folder exists or any key file exists.
pub fn key_present(keys_dir: &Path, domain: &str) -> bool {
    if key_dir(keys_dir, domain).is_dir() {
        return true;
    }
    let (pem, txt) = key_paths(keys_dir, domain);
    pem.exists() || txt.exists()
}

/// Where the signer sees the keys volume: it is mounted
/// read-only at `/keys` in the dkim container, so the key
/// table names `/keys/<domain>/<domain>.key`.
pub const SIGNER_KEYS_MOUNT: &str = "/keys";

/// The signing keys of a state, as read from the keys
/// volume, for the renderer: one per enabled domain whose
/// private key is present. The public key is taken from the
/// domain's public record (`p=`); a key without a record
/// still signs, with an empty public key.
pub fn signing_keys(state: &StateSet, keys_dir: &Path) -> Vec<crate::render::DkimKey> {
    state
        .mail
        .domains
        .iter()
        .filter(|d| d.enabled)
        .filter_map(|d| {
            let domain = &d.domain;
            let (private_key, record) = key_paths(keys_dir, domain);
            if !private_key.is_file() {
                return None;
            }
            let public_key = fs::read_to_string(&record)
                .ok()
                .and_then(|txt| {
                    let start = txt.find("p=")? + 2;
                    let rest = &txt[start..];
                    let end = rest.find(|c: char| c == ';' || c.is_whitespace());
                    Some(rest[..end.unwrap_or(rest.len())].to_string())
                })
                .unwrap_or_default();
            Some(crate::render::DkimKey {
                domain: domain.clone(),
                selector: state.settings.dkim_selector.clone(),
                key_file: format!("{SIGNER_KEYS_MOUNT}/{domain}/{domain}.key"),
                public_key,
            })
        })
        .collect()
}

/// The domains of a state that have no key folder.
pub fn missing_key_domains(state: &StateSet, keys_dir: &Path) -> Vec<String> {
    state
        .mail
        .domains
        .iter()
        .filter(|d| !key_present(keys_dir, &d.domain))
        .map(|d| d.domain.clone())
        .collect()
}

// ---------------------------------------------------------------------
// The key generator output and the key pair check.
// ---------------------------------------------------------------------

/// The contract of the key generator output: the output
/// contains the private key PEM (the block from
/// `-----BEGIN PRIVATE KEY-----` to
/// `-----END PRIVATE KEY-----`) followed by the public
/// record (the text after the end marker).
pub fn parse_key_generator_output(output: &str) -> Result<(String, String), String> {
    const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
    const END: &str = "-----END PRIVATE KEY-----";
    let b = output
        .find(BEGIN)
        .ok_or_else(|| "no private key PEM in the key generator output".to_string())?;
    let e_rel = output[b..]
        .find(END)
        .ok_or_else(|| "no private key end in the key generator output".to_string())?;
    let e = b + e_rel;
    // Trimmed: the generator's lines end with a newline, and a blank line
    // after the header or before the footer is not standard PEM (OpenSSL 3
    // refuses such a file; OpenDKIM accepts it). Found in E5-08.
    let body = output[b + BEGIN.len()..e].trim();
    if body.is_empty() {
        return Err("empty private key PEM body".to_string());
    }
    let pem = format!("{BEGIN}\n{body}\n{END}\n");
    let rest = output[e + END.len()..].trim();
    if rest.is_empty() {
        return Err("no public record in the key generator output".to_string());
    }
    Ok((pem, rest.to_string()))
}

/// Check that the public record corresponds to the
/// private key (the check recorded in E2-03 and E2-09).
pub fn check_key_pair(private_pem: &str, public_record: &str) -> Result<(), String> {
    let (n1, e1) = pkcs8_private_key_params(private_pem)
        .ok_or_else(|| "cannot read the private key".to_string())?;
    let (n2, e2) = spki_record_params(public_record)
        .ok_or_else(|| "cannot read the public record".to_string())?;
    if (n1, e1) != (n2, e2) {
        return Err("the public record does not correspond to the private key".to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Minimal DER reading (enough for an RSA PKCS#8 private key
// and an RSA SubjectPublicKeyInfo).
// ---------------------------------------------------------------------

fn der_read_tlv(data: &[u8], pos: &mut usize) -> Option<(u8, Vec<u8>)> {
    if *pos >= data.len() {
        return None;
    }
    let tag = data[*pos];
    *pos += 1;
    if *pos >= data.len() {
        return None;
    }
    let first = data[*pos];
    *pos += 1;
    let len = match first {
        0x80 => return None,
        b if b < 0x80 => b as usize,
        _ => {
            let n = (first & 0x7f) as usize;
            if *pos + n > data.len() {
                return None;
            }
            let mut len = 0usize;
            for i in 0..n {
                len = (len << 8) | data[*pos + i] as usize;
            }
            *pos += n;
            len
        }
    };
    if *pos + len > data.len() {
        return None;
    }
    let content = data[*pos..*pos + len].to_vec();
    *pos += len;
    Some((tag, content))
}

fn der_sequence_content(data: &[u8]) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    let (tag, content) = der_read_tlv(data, &mut pos)?;
    if tag != 0x30 || pos != data.len() {
        return None;
    }
    Some(content)
}

/// The INTEGER contents of a DER sequence content (in
/// order).
fn collect_integer_contents(seq_content: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut pos = 0usize;
    let mut out: Vec<Vec<u8>> = Vec::new();
    while pos < seq_content.len() {
        let (tag, content) = der_read_tlv(seq_content, &mut pos)?;
        if tag == 0x02 {
            out.push(content);
        }
    }
    Some(out)
}

/// The RSA public key parameters of an RSAPublicKey
/// sequence content: (modulus, publicExponent).
fn rsa_public_key_params(seq_content: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let ints = collect_integer_contents(seq_content)?;
    if ints.len() < 2 {
        return None;
    }
    Some((ints[0].clone(), ints[1].clone()))
}

fn pem_der(pem: &str) -> Option<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
    const END: &str = "-----END PRIVATE KEY-----";
    let b = pem.find(BEGIN)?;
    let e_rel = pem[b..].find(END)?;
    let e = b + e_rel;
    let body = &pem[b + BEGIN.len()..e];
    let b64: String = body
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '=' || *c == '+' || *c == '/')
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .ok()
}

fn pkcs8_private_key_params(pem: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let der = pem_der(pem)?;
    let seq_content = der_sequence_content(&der)?;
    let mut pos = 0usize;
    // version INTEGER
    let (_, _) = der_read_tlv(&seq_content, &mut pos)?;
    // algorithm identifier SEQUENCE
    let (_, _) = der_read_tlv(&seq_content, &mut pos)?;
    // privateKey OCTET STRING: its content is the DER
    // of the RSAPrivateKey sequence
    let (_, pk_octet) = der_read_tlv(&seq_content, &mut pos)?;
    let rsa_seq_content = der_sequence_content(&pk_octet)?;
    // RSAPrivateKey ::= SEQUENCE { version, modulus,
    // publicExponent, ... }: the public key parameters
    // are the second and third INTEGERs.
    let ints = collect_integer_contents(&rsa_seq_content)?;
    if ints.len() < 3 {
        return None;
    }
    Some((ints[1].clone(), ints[2].clone()))
}

fn spki_record_params(record: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let b = record.find("p=")?;
    let rest = record[b + 2..].trim();
    let b64: String = rest
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '=' || *c == '+' || *c == '/')
        .collect();
    let der = base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .ok()?;
    let seq_content = der_sequence_content(&der)?;
    let mut pos = 0usize;
    // algorithm identifier SEQUENCE
    let (_, _) = der_read_tlv(&seq_content, &mut pos)?;
    // subjectPublicKey BIT STRING
    let (_, bitstr) = der_read_tlv(&seq_content, &mut pos)?;
    if bitstr.is_empty() || bitstr[0] != 0 {
        return None;
    }
    let rsa_seq_content = der_sequence_content(&bitstr[1..])?;
    rsa_public_key_params(&rsa_seq_content)
}

// ---------------------------------------------------------------------
// Creation, deletion and the explicit replace operation.
// ---------------------------------------------------------------------

/// Create the key of a domain (ticket E4-08, part B, step 6):
/// the key is created only when the domain's key folder
/// does not exist (and no key file exists); the key
/// generator is run in the signer's container, the pair
/// is checked, and the files are written into the keys
/// volume with a temporary name and an atomic rename.
pub async fn create_key<C: DockerControl>(
    control: &mut C,
    keys_dir: &Path,
    domain: &str,
) -> Result<(), String> {
    // Idempotence: only create the key when the domain's
    // key folder does not exist.
    if key_present(keys_dir, domain) {
        return Ok(());
    }
    // 1. Run the key generator in the signer's container.
    let command = KnownCommand::RunKeyGenerator {
        domain: domain.to_string(),
    };
    let args = command.args(&[]);
    let output = control
        .run_command(Service::Dkim, command, &args, None)
        .await
        .map_err(|e| format!("run the key generator for {domain}: {e}"))?;
    if output.exit_code != 0 {
        return Err(format!(
            "the key generator for {domain} failed with exit code {}",
            output.exit_code
        ));
    }
    // 2. Capture the private key and the public record.
    let (private_pem, public_record) = parse_key_generator_output(&output.stdout)
        .map_err(|e| format!("key generator output for {domain}: {e}"))?;
    // 3. Check the pair.
    check_key_pair(&private_pem, &public_record)
        .map_err(|e| format!("key pair check for {domain}: {e}"))?;
    // 4. Write the files into the keys volume with a
    //    temporary name and an atomic rename (no
    //    existing file is replaced).
    let (pem_path, record_path) = key_paths(keys_dir, domain);
    let dir = key_dir(keys_dir, domain);
    let folder_created = !dir.exists();
    if let Err(e) = fs::create_dir_all(&dir) {
        return Err(format!("create key folder {domain}: {e}"));
    }
    let tmp_pem = dir.join(format!(".{domain}.key.tmp"));
    let tmp_record = dir.join(format!(".{domain}.txt.tmp"));
    if let Err(e) = write_private_key(&tmp_pem, &private_pem) {
        cleanup_key_tmp(&[&tmp_pem, &tmp_record]);
        remove_key_folder(&dir, folder_created);
        return Err(format!("write the private key of {domain}: {e}"));
    }
    if let Err(e) = fs::write(&tmp_record, &public_record) {
        cleanup_key_tmp(&[&tmp_pem, &tmp_record]);
        remove_key_folder(&dir, folder_created);
        return Err(format!("write the public record of {domain}: {e}"));
    }
    // No existing file is replaced.
    if pem_path.exists() || record_path.exists() {
        cleanup_key_tmp(&[&tmp_pem, &tmp_record]);
        remove_key_folder(&dir, folder_created);
        return Err(format!("key file already exists for {domain}"));
    }
    if let Err(e) = fs::rename(&tmp_pem, &pem_path) {
        cleanup_key_tmp(&[&tmp_pem, &tmp_record]);
        remove_key_folder(&dir, folder_created);
        return Err(format!("install the private key of {domain}: {e}"));
    }
    if let Err(e) = fs::rename(&tmp_record, &record_path) {
        // Remove the private key installed by this
        // run (only what this run created).
        let _ = fs::remove_file(&pem_path);
        cleanup_key_tmp(&[&tmp_pem, &tmp_record]);
        remove_key_folder(&dir, folder_created);
        return Err(format!("install the public record of {domain}: {e}"));
    }
    Ok(())
}

/// Write the private key readable by its owner and group
/// only (mode 640): the signer reads it through the shared
/// group of the keys volume (technical.md section 6).
fn write_private_key(path: &Path, pem: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, pem)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o640))
}

fn cleanup_key_tmp(paths: &[&Path]) {
    for p in paths {
        let _ = fs::remove_file(*p);
    }
}

fn remove_key_folder(dir: &Path, folder_created: bool) {
    if folder_created {
        let _ = fs::remove_dir(dir);
    }
}

/// Delete the key folder of a domain (ticket E4-08,
/// part B, step 9): the folder is removed; a missing
/// folder is already gone (Ok).
pub fn delete_key_folder(keys_dir: &Path, domain: &str) -> Result<(), String> {
    let dir = key_dir(keys_dir, domain);
    if !dir.exists() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("remove the key folder of {domain}: {e}"))
}

/// The explicit replace operation (ticket E4-08,
/// step 8): a new key is made only through an explicit
/// administrator action that warns the DNS record
/// must be updated afterwards; without the explicit
/// `confirm` argument it fails.
pub async fn replace_key<C: DockerControl>(
    control: &mut C,
    keys_dir: &Path,
    domain: &str,
    confirm: bool,
) -> Result<(), String> {
    if !confirm {
        return Err("confirm replace required".to_string());
    }
    // Remove the existing key, then create a new one.
    delete_key_folder(keys_dir, domain)?;
    create_key(control, keys_dir, domain).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apply::plan::testutil::base_state;
    use crate::docker::fake::{FakeDockerControl, ScriptedOutcome};
    use crate::docker::known_commands::KnownCommand;

    fn fixture_pem() -> String {
        include_str!("testdata/fixture-private.key").to_string()
    }

    fn fixture_record() -> String {
        include_str!("testdata/fixture-record.txt").to_string()
    }

    fn generator_output() -> String {
        format!("{}\n{}", fixture_pem(), fixture_record())
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn check_key_pair_accepts_the_fixture_pair() {
        check_key_pair(&fixture_pem(), &fixture_record()).unwrap();
    }

    #[test]
    fn check_key_pair_rejects_a_wrong_record() {
        let wrong = "v=DKIM1; k=rsa; p=AAAA";
        assert!(check_key_pair(&fixture_pem(), wrong).is_err());
    }

    #[test]
    fn parse_key_generator_output_extracts_pem_and_record() {
        let output = generator_output();
        let (pem, record) = parse_key_generator_output(&output).unwrap();
        assert!(pem.contains("-----BEGIN PRIVATE KEY-----"));
        assert!(pem.contains("-----END PRIVATE KEY-----"));
        assert!(record.contains("v=DKIM1;"));
        // Standard PEM: no blank line (E5-08).
        assert!(!pem.contains("\n\n"), "a blank line in the PEM: {pem:?}");
        assert!(pem.starts_with("-----BEGIN PRIVATE KEY-----\nMII"));
    }

    #[test]
    fn key_paths_and_presence() {
        let dir = temp_dir("keys-test-paths");
        let (pem, txt) = key_paths(&dir, "client.test");
        assert_eq!(pem, dir.join("client.test").join("client.test.key"));
        assert_eq!(txt, dir.join("client.test").join("client.test.txt"));
        assert!(!key_present(&dir, "client.test"));
        fs::create_dir_all(pem.parent().unwrap()).unwrap();
        assert!(key_present(&dir, "client.test"));
    }

    #[test]
    fn missing_key_domains_lists_the_domains_without_keys() {
        let state = base_state();
        let dir = temp_dir("keys-test-missing");
        assert_eq!(
            missing_key_domains(&state, &dir),
            vec!["client.test".to_string()]
        );
    }

    #[tokio::test]
    async fn create_key_creates_the_files() {
        let dir = temp_dir("keys-test-create");
        let mut control = FakeDockerControl::new();
        control.script.push(ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: generator_output(),
            stderr: String::new(),
        });
        create_key(&mut control, &dir, "client.test").await.unwrap();
        let (pem, txt) = key_paths(&dir, "client.test");
        assert!(pem.exists());
        assert!(txt.exists());
        let pem_content = fs::read_to_string(&pem).unwrap();
        assert!(pem_content.contains("-----BEGIN PRIVATE KEY-----"));
        let txt_content = fs::read_to_string(&txt).unwrap();
        assert!(txt_content.contains("v=DKIM1;"));
        assert!(control
            .calls
            .iter()
            .any(|c| matches!(&c.command, KnownCommand::RunKeyGenerator { .. })));
    }

    #[tokio::test]
    async fn create_key_is_idempotent() {
        let dir = temp_dir("keys-test-idempotent");
        let (pem, txt) = key_paths(&dir, "client.test");
        fs::create_dir_all(pem.parent().unwrap()).unwrap();
        fs::write(&pem, "x").unwrap();
        fs::write(&txt, "y").unwrap();
        let mut control = FakeDockerControl::new();
        create_key(&mut control, &dir, "client.test").await.unwrap();
        assert!(control.calls.is_empty());
    }

    #[tokio::test]
    async fn create_key_with_a_wrong_pair_leaves_no_files() {
        let dir = temp_dir("keys-test-badpair");
        let mut control = FakeDockerControl::new();
        control.script.push(ScriptedOutcome::Ok {
            exit_code: 0,
            stdout: format!("{}\nv=DKIM1; k=rsa; p=AAAA", fixture_pem()),
            stderr: String::new(),
        });
        let result = create_key(&mut control, &dir, "client.test").await;
        assert!(result.is_err());
        assert!(!key_paths(&dir, "client.test").0.exists());
        assert!(!key_paths(&dir, "client.test").1.exists());
    }

    #[tokio::test]
    async fn create_key_when_the_generator_fails() {
        let dir = temp_dir("keys-test-genfail");
        let mut control = FakeDockerControl::new();
        control.script.push(ScriptedOutcome::Ok {
            exit_code: 1,
            stdout: String::new(),
            stderr: String::new(),
        });
        let result = create_key(&mut control, &dir, "client.test").await;
        assert!(result.is_err());
        assert!(!key_paths(&dir, "client.test").0.exists());
    }

    #[tokio::test]
    async fn delete_key_folder_removes_the_folder() {
        let dir = temp_dir("keys-test-delete");
        let (pem, _txt) = key_paths(&dir, "client.test");
        fs::create_dir_all(pem.parent().unwrap()).unwrap();
        fs::write(&pem, "x").unwrap();
        delete_key_folder(&dir, "client.test").unwrap();
        assert!(!key_dir(&dir, "client.test").exists());
        // A missing folder is already gone.
        assert!(delete_key_folder(&dir, "client.test").is_ok());
    }

    #[tokio::test]
    async fn replace_key_requires_the_confirm_argument() {
        let dir = temp_dir("keys-test-replace");
        let mut control = FakeDockerControl::new();
        let result = replace_key(&mut control, &dir, "client.test", false)
            .await
            .unwrap_err();
        assert!(result.contains("confirm replace required"));
    }
}
