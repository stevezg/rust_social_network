//! Password storage: salted SHA-1, stored as `salt:hexdigest`.
//!
//! The assignment asks for "store the hash instead of the password". We do
//! that, plus one cheap improvement: a random per-user *salt* mixed in
//! before hashing, so two users with the same password get different
//! stored values and an attacker can't precompute a table of common
//! passwords.
//!
//! What a real system does differently: it uses a deliberately *slow*
//! hash (argon2, scrypt, bcrypt, PBKDF2) so that guessing billions of
//! passwords per second is impossible. SHA-1 is designed to be fast, which
//! is exactly the wrong property here. Fine for a class project; do not
//! ship it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::sha1::sha1_hex;

/// Hash `password` with a fresh salt. The result is safe to store.
pub fn hash(password: &str) -> String {
    let salt = fresh_salt();
    format!("{salt}:{}", digest(&salt, password))
}

/// Does `attempt` match the `stored` value produced by `hash`?
pub fn verify(stored: &str, attempt: &str) -> bool {
    let Some((salt, expected)) = stored.split_once(':') else {
        return false;
    };
    // Compare in constant time so the length of the matching prefix
    // doesn't leak through timing. Overkill for a CLI, but it's the habit
    // worth building.
    let actual = digest(salt, attempt);
    actual.len() == expected.len()
        && actual
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Is this string in the `salt:hex` shape `hash` produces? Used by the
/// loader to tell a hashed password from a legacy plaintext one.
pub fn looks_hashed(s: &str) -> bool {
    match s.split_once(':') {
        Some((salt, hex)) => {
            salt.len() == 16
                && hex.len() == 40
                && salt.chars().chain(hex.chars()).all(|c| c.is_ascii_hexdigit())
        }
        None => false,
    }
}

fn digest(salt: &str, password: &str) -> String {
    let mut input = Vec::with_capacity(salt.len() + 1 + password.len());
    input.extend_from_slice(salt.as_bytes());
    input.push(b':');
    input.extend_from_slice(password.as_bytes());
    sha1_hex(&input)
}

/// 16 hex chars. Salts only need to be unique, not unpredictable, so
/// time + a counter through SHA-1 is plenty (and dependency-free).
fn fresh_salt() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = format!("{nanos}:{n}:{}", std::process::id());
    sha1_hex(seed.as_bytes())[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let stored = hash("hunter2");
        assert!(looks_hashed(&stored));
        assert!(verify(&stored, "hunter2"));
        assert!(!verify(&stored, "hunter3"));
        assert!(!verify(&stored, ""));
    }

    #[test]
    fn same_password_different_salt() {
        assert_ne!(hash("pw"), hash("pw"));
    }

    #[test]
    fn plaintext_is_not_mistaken_for_a_hash() {
        assert!(!looks_hashed("hunter2"));
        assert!(!looks_hashed("a:b"));
        assert!(!verify("hunter2", "hunter2"));
    }
}
