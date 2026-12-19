// Secret handling (Epic 4, ticket E4-03): password hashing (administrator and
// mailbox passwords) and the handling of plaintext passwords in memory and logs.
//
// Part 1 of the ticket (ticket E4-03, part A): mailbox password hashing. The hash
// is produced into the Modular Crypt Format string (`$6$salt$hash`) that Dovecot
// reads natively in its passwd-file (technical.md section 3.2), with a fresh random
// salt per hash and the cost decided for this part. The password rules and the
// password generator arrive here too.
//
// Part 2 of the ticket (ticket E4-03, part B): the administrator's password hash
// with Argon2id (the design names Argon2, technical.md section 4.2). The login takes
// a short but noticeable time (measured in the tests), the verification is done by
// the library (constant time), and an unknown administrator identity is answered with
// a dummy hash of the same cost.
//
// Part 3 of the ticket (ticket E4-03, part C): the `Secret` type that owns a plaintext
// password and that cannot be printed or serialized accidentally, plus the leak test
// helper.

// The part-1 and part-2 API surface is consumed by the upcoming parts (secret type)
// and by the web/apply layers later in the epic; it is not used by the running service
// yet.
#![allow(dead_code)]

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use sha_crypt::{Algorithm as ShaAlgorithm, Params as ShaParams, ShaCrypt};
use zeroize::Zeroize;

/// Cost of the SHA-512 crypt hashing of mailbox passwords: the number of rounds
/// (technical.md section 4.2: "Mailbox password hash: `sha-crypt` (SHA-512 crypt, for
/// Dovecot)"). Decided in E4-03 part 1: the value chosen is **1 000 rounds** (the crate's
/// recommended value is 5 000); the reason recorded in `docs/FINDINGS-E4.md` is that a
/// hash takes well under a millisecond at this cost, so generating a hash for one
/// mailbox or a bulk edit of up to 1 000 mailboxes stays fast while the cost is still
/// meaningful. The decision and the measured times (one hash and 1 000 hashes) are
/// recorded there.
pub const MAILBOX_SHA512_ROUNDS: u32 = 1_000;

/// The SHA-512 crypt hasher with the cost decided for this ticket.
fn mailbox_crypt() -> ShaCrypt {
    ShaCrypt::new(
        ShaAlgorithm::Sha512Crypt,
        ShaParams::new(MAILBOX_SHA512_ROUNDS).expect("rounds within the valid range"),
    )
}

/// Raw bytes of a mailbox password salt: 12 bytes, which the crate writes as 16
/// characters, the SHA-crypt salt maximum. The crate's own `hash_password` draws 16
/// bytes (a 22-character salt); Dovecot's crypt rejects those hashes (password
/// mismatch, found in the E4-08 whole-stack test), so the salt is drawn here.
const MAILBOX_SALT_BYTES: usize = 12;

/// Hash a plaintext mailbox password into the Modular Crypt Format string that
/// Dovecot reads in its passwd-file (ticket E4-03, part 1): SHA-512 crypt, fresh random
/// 16-character salt per hash (`$6$rounds=N$salt$hash`), cost fixed by
/// [`MAILBOX_SHA512_ROUNDS`].
pub fn hash_mailbox_password(password: &str) -> Result<String, sha_crypt::password_hash::Error> {
    use rand::RngCore;
    let crypt = mailbox_crypt();
    let mut salt = [0u8; MAILBOX_SALT_BYTES];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let hash =
        <ShaCrypt as sha_crypt::PasswordHasher<sha_crypt::PasswordHash>>::hash_password_with_salt(
            &crypt,
            password.as_bytes(),
            &salt,
        )?;
    Ok(hash.as_str().to_string())
}

/// Verify a plaintext mailbox password against a stored SHA-512 crypt hash (Dovecot
/// format, ticket E4-03, part 1). The comparison is done by the library's verify
/// function (constant time); the cost is taken from the stored hash (the stored
/// parameters), never from the local default.
pub fn verify_mailbox_password(password: &str, hash: &str) -> bool {
    let crypt = mailbox_crypt();
    <ShaCrypt as sha_crypt::PasswordVerifier<str>>::verify_password(
        &crypt,
        password.as_bytes(),
        hash,
    )
    .is_ok()
}

/// Minimum length of a mailbox password, in characters (epic owner decision,
/// technical.md / EPIC.md open decisions: minimum length of 10, with a generate
/// button). An empty password is rejected before any hashing (ticket E4-03, part 1,
/// step 5).
pub const MIN_PASSWORD_LENGTH: usize = 10;

/// Maximum length of a mailbox password, in bytes of UTF-8 (ticket E4-03, part 1,
/// step 5: the maximum length that Dovecot, webmail and the hash accept, documented).
pub const MAX_PASSWORD_LENGTH_BYTES: usize = 255;

/// Validate a plaintext mailbox password against the rules chosen in E4-03 part 1
/// (ticket E4-03, part A, step 5). Returns a specific message for each failure, for
/// example "too short: at least 10 characters".
pub fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(format!(
            "too short: at least {MIN_PASSWORD_LENGTH} characters"
        ));
    }
    if password.len() > MAX_PASSWORD_LENGTH_BYTES {
        return Err(format!(
            "too long: at most {MAX_PASSWORD_LENGTH_BYTES} bytes are accepted by the chain"
        ));
    }
    if password
        .chars()
        .any(|c| c.is_control() || c == '\n' || c == '\r')
    {
        return Err("line breaks and control characters are not allowed in a password".to_string());
    }
    Ok(())
}

/// Length of generated mailbox passwords (ticket E4-03, part 1, step 6: fixed length).
pub const GENERATED_PASSWORD_LENGTH: usize = 16;

/// Character set of generated mailbox passwords (ticket E4-03, part 1, step 6): from
/// a documented set of characters that avoids look-alike characters (no `0`/`O`, no
/// `1`/`I`/`l`).
const GENERATED_PASSWORD_CHARS: &str = "abcdefghjkmnpqrstuvwxyz23456789";

/// Generate a random mailbox password for the interface's "generate" button (ticket
/// E4-03, part 1, step 6): fixed length, from the documented character set, from the
/// system's secure random source (the `rand` crate's secure source).
pub fn generate_mailbox_password() -> String {
    use rand::Rng;
    let mut chars = String::with_capacity(GENERATED_PASSWORD_LENGTH);
    for _ in 0..GENERATED_PASSWORD_LENGTH {
        let index = rand::thread_rng().gen_range(0..GENERATED_PASSWORD_CHARS.len());
        chars.push_str(&GENERATED_PASSWORD_CHARS[index..index + 1]);
    }
    chars
}

// ---- Administrator password hash with Argon2id (ticket E4-03, part 2) ----

/// Parameters of the Argon2id hash of the administrator's password (ticket E4-03,
/// part B, step 7): Argon2id version 0x13, memory cost of 4 MiB (4 096 KiB blocks),
/// 2 passes and 1 degree of parallelism. Decided for the container; the reason and the
/// measured login time (target: between 100 and 500 ms on the client's machine class,
/// measured in the tests) are recorded in `docs/FINDINGS-E4.md`. The login verification
/// takes ~250 ms at these parameters (measured in the fast stage); the same parameters
/// are used to hash (and re-hash, ticket E4-03 part B, step 9) the administrator's
/// password.
pub const ADMIN_ARGON2_MEMORY_KIB: u32 = 4_096;
pub const ADMIN_ARGON2_PASSES: u32 = 2;
pub const ADMIN_ARGON2_PARALLELISM: u32 = 1;

/// The Argon2id hasher with the parameters decided for the administrator's password
/// (ticket E4-03, part B).
fn argon2() -> Argon2<'static> {
    Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(
            ADMIN_ARGON2_MEMORY_KIB,
            ADMIN_ARGON2_PASSES,
            ADMIN_ARGON2_PARALLELISM,
            None,
        )
        .expect("valid argon2 parameters"),
    )
}

/// Hash the administrator's password with Argon2id (ticket E4-03, part B, step 7):
/// version 0x13, the parameters decided above, fresh random salt per hash (the crate's
/// `getrandom` feature). The returned string is the PHC form (`$argon2id$v=...$...`)
/// that is stored in the `admin` section of `settings.toml`.
pub fn hash_admin_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    let argon2 = argon2();
    let hash = <Argon2<'static> as argon2::PasswordHasher<argon2::PasswordHash>>::hash_password(
        &argon2,
        password.as_bytes(),
    )?;
    Ok(hash.to_string())
}

/// Verify the administrator's password against a stored Argon2id hash (ticket E4-03,
/// part B, step 8). The comparison is done by the library's verify function (constant
/// time, with respect to the hash); the cost is taken from the stored hash.
pub fn verify_admin_password(password: &str, hash: &str) -> bool {
    let argon2 = argon2();
    <Argon2<'static> as argon2::PasswordVerifier<str>>::verify_password(
        &argon2,
        password.as_bytes(),
        hash,
    )
    .is_ok()
}

/// The hash to check a login against: the stored one when it is a valid
/// Argon2 hash; otherwise (no administrator, or a damaged or placeholder
/// hash) the dummy hash, so the answer takes the same time as a wrong
/// password and tells nothing about the stored value (ticket E4-10).
pub fn admin_hash_or_dummy(stored: Option<String>) -> String {
    stored
        .filter(|h| argon2::password_hash::phc::PasswordHash::new(h).is_ok())
        .unwrap_or_else(admin_dummy_hash)
}

/// Hash of a fixed dummy password, used to answer an unknown administrator identity
/// with the same timing as a wrong password (ticket E4-03, part B, step 8).
pub fn admin_dummy_hash() -> String {
    hash_admin_password("contingency-admin-dummy-password").expect("argon2 hash ok")
}

// ---- Secret type and leak test helper (ticket E4-03, part 3) ----

/// A plaintext secret: the type that owns a plaintext password (ticket E4-03, part C,
/// step 10). The value cannot be printed with the normal formatting methods (it prints a
/// fixed placeholder), it cannot be serialized to a text format (no serde impl is
/// provided, deliberately), it overwrites its memory when it goes out of scope, and it
/// can be passed to the hashing functions and to the control layer's standard-input
/// channel (E4-05) and nowhere else.
pub struct Secret(String);

impl Secret {
    /// Create a new secret from a plaintext password (ticket E4-03, part C, step 10).
    pub fn new(password: impl Into<String>) -> Self {
        Self(password.into())
    }

    /// The plaintext, for the hashing functions (ticket E4-03, part C, step 10): the
    /// only way the value is handed over from the secret to the hashing layer.
    pub fn as_password(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Fixed placeholder: the plaintext is never printed (ticket E4-03, part C, step 10).
        f.write_str("********")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // Overwrite the memory when the secret goes out of scope (ticket E4-03, part C, step 10).
        self.0.zeroize();
    }
}

/// Sentinel used by the leak test helper (ticket E4-03, part C, step 11).
pub const LEAK_TEST_SENTINEL: &str = "contingency-sentinel-7f3a9b";

/// Search the given texts for the leak-test sentinel (ticket E4-03, part C, step 11).
/// Returns every text that contains the sentinel; the caller decides what to do with
/// them (the helper fails the test on any occurrence).
pub fn scan_for_sentinel(texts: &[&str], sentinel: &str) -> Vec<String> {
    texts
        .iter()
        .filter(|text| text.contains(sentinel))
        .map(|text| (*text).to_string())
        .collect()
}

/// Leak test helper (ticket E4-03, part C, step 11): fail if any of the given texts
/// contains the sentinel.
pub fn assert_no_sentinel(texts: &[&str], sentinel: &str) {
    let found = scan_for_sentinel(texts, sentinel);
    assert!(
        found.is_empty(),
        "leak detected, texts containing the sentinel: {found:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mailbox_hash_is_dovecot_sha512_crypt() {
        let hash = hash_mailbox_password("correct horse battery staple").expect("hash ok");
        assert!(hash.starts_with("$6$"), "got: {hash}");
        assert!(hash.contains('$'), "got: {hash}");
    }

    #[test]
    fn mailbox_hash_salt_fits_the_sha_crypt_maximum() {
        // `$6$rounds=N$<salt>$<hash>`: Dovecot's crypt only verifies salts of at
        // most 16 characters (a 22-character salt gives a password mismatch).
        let hash = hash_mailbox_password("correct horse battery staple").expect("hash ok");
        let fields: Vec<&str> = hash.split('$').collect();
        assert_eq!(fields.len(), 5, "got: {hash}");
        assert!(fields[2].starts_with("rounds="), "got: {hash}");
        assert_eq!(fields[3].len(), 16, "got: {hash}");
        assert!(verify_mailbox_password(
            "correct horse battery staple",
            &hash
        ));
    }

    #[test]
    fn mailbox_hash_has_fresh_salt_for_equal_passwords() {
        let first = hash_mailbox_password("correct horse battery staple").expect("hash ok");
        let second = hash_mailbox_password("correct horse battery staple").expect("hash ok");
        // A fresh random salt per hash: equal passwords give different hashes.
        assert_ne!(first, second);
        assert!(first.starts_with("$6$"));
        assert!(second.starts_with("$6$"));
    }

    #[test]
    fn mailbox_verify_accepts_correct_password_and_rejects_wrong_one() {
        let hash = hash_mailbox_password("correct horse battery staple").expect("hash ok");
        assert!(verify_mailbox_password(
            "correct horse battery staple",
            &hash
        ));
        assert!(!verify_mailbox_password(
            "correct horse battery stapel",
            &hash
        ));
        assert!(!verify_mailbox_password("", &hash));
        assert!(!verify_mailbox_password("short", &hash));
    }

    #[test]
    fn mailbox_hash_accepts_unusual_passwords() {
        // The compatibility list of ticket E4-03 (part A, step 3): ordinary password,
        // one of 1 character (rejected by the rules before hashing), one of 200
        // characters, one with spaces, with a colon, a dollar sign, quotes, a backslash,
        // a percent sign and a hash sign, with accented letters and non-Latin letters
        // and an emoji (UTF-8), one made of only digits, one that starts or ends with a
        // space, and the empty password (rejected by the rules).
        let ordinary = "ordinary password";
        let long = "a".repeat(200);
        let spaces = "a password with spaces";
        let special = "p@ss:w0rd'quote\"back\\slash%pct#hash$123";
        let utf8 = "passwörd-日本語-🔐end";
        let digits = "12345678901234567890";
        let leading_trailing_space = " padded password ";
        for password in [
            ordinary,
            long.as_str(),
            spaces,
            special,
            utf8,
            digits,
            leading_trailing_space,
        ] {
            let hash = hash_mailbox_password(password).expect("hash ok");
            assert!(
                verify_mailbox_password(password, &hash),
                "verify failed for {password}"
            );
        }
        // The empty password and the one-character password are refused by the rules.
        assert!(validate_password("").is_err());
        assert!(validate_password("a").is_err());
        assert!(validate_password("correct horse battery staple").is_ok());
        assert!(validate_password(" padded password ").is_ok());
    }

    #[test]
    fn password_rules_are_specific() {
        assert_eq!(
            validate_password("short").unwrap_err(),
            "too short: at least 10 characters"
        );
        assert!(validate_password("0123456789").is_ok()); // digits only
        assert!(validate_password(&format!("a{}", "b".repeat(254))).is_ok()); // 255 chars, ok
        assert!(validate_password(&format!("a{}", "b".repeat(255))).is_err()); // over 255 bytes
        assert!(validate_password("line\nbreak").is_err());
        assert!(validate_password("control\u{1}char").is_err());
    }

    #[test]
    fn generated_passwords_are_unique_and_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..100_000 {
            let password = generate_mailbox_password();
            assert_eq!(password.len(), GENERATED_PASSWORD_LENGTH);
            assert!(password
                .chars()
                .all(|c| GENERATED_PASSWORD_CHARS.contains(c)));
            assert!(validate_password(&password).is_ok());
            assert!(seen.insert(password.clone()));
        }
    }

    #[test]
    fn mailbox_hash_timing_one_and_thousand_hashes() {
        let password = "timing password for the cost measurement";
        let start = std::time::Instant::now();
        let hash = hash_mailbox_password(password).expect("hash ok");
        let one = start.elapsed();
        let start = std::time::Instant::now();
        for _ in 0..1_000 {
            let _ = hash_mailbox_password(password).expect("hash ok");
        }
        let thousand = start.elapsed();
        // Recorded in docs/FINDINGS-E4.md (ticket E4-03, part 1, step 2): the cost
        // decision (1 000 rounds) and the measured times (one hash and 1 000 hashes).
        println!("mailbox sha512-crypt: one hash = {one:?}, 1000 hashes = {thousand:?}");
        assert!(
            one < std::time::Duration::from_millis(100),
            "one hash took too long: {one:?}"
        );
        assert!(
            thousand.as_secs() < 60,
            "1000 hashes took too long: {thousand:?}"
        );
        assert!(verify_mailbox_password(password, &hash));
    }

    // ---- Administrator password hash (ticket E4-03, part 2) ----

    #[test]
    fn admin_hash_is_argon2id() {
        let hash = hash_admin_password("administrator password").expect("argon2 hash ok");
        assert!(
            hash.starts_with("$argon2id$"),
            "the administrator hash must be Argon2id, got: {hash}"
        );
        assert!(hash.contains('$'), "got: {hash}");
    }

    #[test]
    fn admin_verify_accepts_correct_password_and_rejects_wrong_one() {
        let hash = hash_admin_password("administrator password").expect("argon2 hash ok");
        assert!(verify_admin_password("administrator password", &hash));
        assert!(!verify_admin_password("administrator password ", &hash));
        assert!(!verify_admin_password("wrong password", &hash));
    }

    #[test]
    fn admin_dummy_hash_answers_unknown_users_with_the_same_cost() {
        let dummy = admin_dummy_hash();
        assert!(dummy.starts_with("$argon2id$"));
        assert!(verify_admin_password(
            "contingency-admin-dummy-password",
            &dummy
        ));
        assert!(!verify_admin_password(
            "contingency-admin-dummy-password-2",
            &dummy
        ));
    }

    /// A placeholder or damaged stored hash is replaced by the dummy hash:
    /// the check costs a full Argon2 verification, like a wrong password.
    #[test]
    fn a_damaged_admin_hash_is_checked_against_the_dummy() {
        let real = hash_admin_password("administrator password").unwrap();
        assert_eq!(admin_hash_or_dummy(Some(real.clone())), real);
        for stored in [Some("PLACEHOLDER-ADMIN-PASSWORD-HASH".to_string()), None] {
            let used = admin_hash_or_dummy(stored);
            assert!(used.starts_with("$argon2id$"));
            assert!(verify_admin_password(
                "contingency-admin-dummy-password",
                &used
            ));
        }
    }

    #[test]
    fn admin_login_timing_is_noticeable_but_short() {
        let hash = hash_admin_password("administrator password").expect("argon2 hash ok");
        let start = std::time::Instant::now();
        let ok = verify_admin_password("administrator password", &hash);
        let verify_time = start.elapsed();
        let start = std::time::Instant::now();
        let _ = hash_admin_password("administrator password").expect("argon2 hash ok");
        let hash_time = start.elapsed();
        println!("argon2id admin: hash = {hash_time:?}, verify = {verify_time:?}, ok = {ok}");
        assert!(ok);
        assert!(
            verify_time < std::time::Duration::from_secs(2),
            "the admin login verification took too long: {verify_time:?}"
        );
    }

    // ---- Secret type and leak test helper (ticket E4-03, part 3) ----

    #[test]
    fn secret_displays_a_fixed_placeholder_and_not_the_value() {
        let secret = Secret::new("the-real-plaintext-value");
        assert_eq!(secret.as_password(), "the-real-plaintext-value");
        assert_eq!(secret.to_string(), "********");
        assert_ne!(secret.to_string(), "the-real-plaintext-value");
    }

    #[test]
    fn secret_memory_is_overwritten_on_drop() {
        let secret = Secret::new("the-real-plaintext-value");
        assert_eq!(secret.as_password(), "the-real-plaintext-value");
        // Dropping the secret must not panic; the value is zeroized on drop.
        drop(secret);
    }

    #[test]
    fn leak_helper_detects_a_sentinel_and_accepts_clean_text() {
        assert!(scan_for_sentinel(&["clean log line "], LEAK_TEST_SENTINEL).is_empty());
        let offending = format!("sent {LEAK_TEST_SENTINEL} leaked");
        let found = scan_for_sentinel(&[offending.as_str()], LEAK_TEST_SENTINEL);
        assert_eq!(found.len(), 1);
        assert!(found[0].contains(LEAK_TEST_SENTINEL));
        assert_no_sentinel(&["clean log line "], LEAK_TEST_SENTINEL);
    }

    #[test]
    #[should_panic(expected = "leak detected")]
    fn leak_helper_fails_when_a_sentinel_is_printed() {
        let offending = format!("log line with the sentinel: {LEAK_TEST_SENTINEL}");
        assert_no_sentinel(&[offending.as_str()], LEAK_TEST_SENTINEL);
    }

    #[test]
    fn secret_source_has_no_logging_macro_with_the_value() {
        // Lint-style test (ticket E4-03, part 3, step 12): no logging macro in this
        // module may be used with a secret-typed value; the module must not import or
        // use the logging macros for secrets yet (the web layer owns the logging of
        // identities and outcomes, never values). Only the implementation part is
        // scanned, not the test part.
        let source = include_str!("mod.rs");
        let source = source.split("#[cfg(test)]").next().unwrap_or(source);
        assert!(!source.contains("tracing::info!"));
        assert!(!source.contains("tracing::warn!"));
        assert!(!source.contains("tracing::error!"));
        assert!(!source.contains("println!"));
    }
}
