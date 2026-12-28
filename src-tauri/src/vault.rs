//! The keys and tokens Agion writes to its files, closed by the system: the
//! file alone, copied, saved or read by another program, gives nothing away.
//!
//! - macOS: one random key in the login keychain closes every value (AES-256-GCM);
//! - Windows: DPAPI, tied to the Windows session of the user;
//! - elsewhere, and in a debug build, the values stay as they are, in a file
//!   only the user can read. A debug build changes at each compilation, and the
//!   keychain would ask again each time.
//!
//! Nothing here can lose a key: what cannot be closed is written as before, and
//! what cannot be opened stays closed in the file until the system gives access.

use base64::Engine;
use std::sync::atomic::{AtomicBool, Ordering};

const MARK: &str = "agion-enc:v1:";

/// What a request says instead of going out with a closed key.
pub const LOCKED: &str = "la clé est protégée par le trousseau de l'ordinateur, qui n'a pas laissé Agion l'ouvrir. \
Redémarre Agion et accepte sa demande, ou saisis la clé à nouveau dans les réglages.";

/// The app opens the vault. The tests and the other programs that use this
/// library never touch the keychain of the user.
static IN_USE: AtomicBool = AtomicBool::new(false);

pub fn open() {
    IN_USE.store(true, Ordering::Relaxed);
}

pub fn is_closed(value: &str) -> bool {
    value.starts_with(MARK)
}

/// The value as it goes in a file.
pub fn close(value: &str) -> String {
    if value.is_empty() || is_closed(value) || cfg!(debug_assertions) || !IN_USE.load(Ordering::Relaxed) {
        return value.to_string();
    }
    system::close(value.as_bytes()).map_or_else(|| value.to_string(), |closed| write(&closed))
}

/// The value as the app uses it, still closed when the system refuses.
pub fn reveal(value: &str) -> String {
    if !IN_USE.load(Ordering::Relaxed) {
        return value.to_string();
    }
    let opened = read(value).and_then(|closed| system::reveal(&closed)).and_then(|plain| String::from_utf8(plain).ok());
    opened.unwrap_or_else(|| value.to_string())
}

fn write(closed: &[u8]) -> String {
    format!("{MARK}{}", base64::engine::general_purpose::STANDARD.encode(closed))
}

fn read(value: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(value.strip_prefix(MARK)?).ok()
}

#[cfg(target_os = "macos")]
mod system {
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
    use ring::rand::{SecureRandom, SystemRandom};
    use security_framework::passwords::{generic_password, set_generic_password, PasswordOptions};
    use std::sync::OnceLock;

    const ACCOUNT: &str = "Agion";
    const NOT_FOUND: i32 = -25300;

    /// Asked once per run: a refusal is not asked again at every save.
    fn key() -> Option<&'static LessSafeKey> {
        static KEY: OnceLock<Option<LessSafeKey>> = OnceLock::new();
        KEY.get_or_init(|| kept("Agion Safe Storage")).as_ref()
    }

    pub(super) fn kept(service: &str) -> Option<LessSafeKey> {
        let bytes = match generic_password(PasswordOptions::new_generic_password(service, ACCOUNT)) {
            Ok(bytes) => bytes,
            Err(error) if error.code() == NOT_FOUND => {
                let mut bytes = vec![0; 32];
                SystemRandom::new().fill(&mut bytes).ok()?;
                set_generic_password(service, ACCOUNT, &bytes)
                    .inspect_err(|error| eprintln!("agion: le trousseau refuse la clé d'Agion : {error}"))
                    .ok()?;
                bytes
            }
            Err(error) => {
                eprintln!("agion: le trousseau ne s'ouvre pas : {error}");
                return None;
            }
        };
        UnboundKey::new(&AES_256_GCM, &bytes).ok().map(LessSafeKey::new)
    }

    pub fn close(plain: &[u8]) -> Option<Vec<u8>> {
        close_with(key()?, plain)
    }

    pub fn reveal(closed: &[u8]) -> Option<Vec<u8>> {
        reveal_with(key()?, closed)
    }

    /// The random start, then the closed text and its proof.
    pub(super) fn close_with(key: &LessSafeKey, plain: &[u8]) -> Option<Vec<u8>> {
        let mut start = [0; NONCE_LEN];
        SystemRandom::new().fill(&mut start).ok()?;
        let mut text = plain.to_vec();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(start), Aad::empty(), &mut text).ok()?;
        Some([start.as_slice(), &text].concat())
    }

    pub(super) fn reveal_with(key: &LessSafeKey, closed: &[u8]) -> Option<Vec<u8>> {
        let (start, text) = closed.split_at_checked(NONCE_LEN)?;
        let mut text = text.to_vec();
        let plain = key.open_in_place(Nonce::try_assume_unique_for_key(start).ok()?, Aad::empty(), &mut text).ok()?;
        Some(plain.to_vec())
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub fn close(plain: &[u8]) -> Option<Vec<u8>> {
        converted(plain, |input, output| unsafe {
            CryptProtectData(input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, output)
        })
    }

    pub fn reveal(closed: &[u8]) -> Option<Vec<u8>> {
        converted(closed, |input, output| unsafe {
            CryptUnprotectData(input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, output)
        })
    }

    /// Windows allocates the answer: it is copied, then freed.
    fn converted(from: &[u8], call: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> i32) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: from.len().try_into().ok()?, pbData: from.as_ptr().cast_mut() };
        let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        if call(&input, &mut output) == 0 || output.pbData.is_null() {
            return None;
        }
        // Safety: on success the block holds cbData bytes, ours until LocalFree.
        unsafe {
            let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(output.pbData.cast());
            Some(bytes)
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    pub fn close(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub fn reveal(_: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vault_leaves_values_alone_until_the_app_opens_it() {
        assert_eq!(close("sk-1"), "sk-1");
        assert_eq!(reveal("agion-enc:v1:AAAA"), "agion-enc:v1:AAAA");
        assert!(is_closed("agion-enc:v1:AAAA") && !is_closed("sk-1"));
        assert_eq!(read(&write(b"abc")).unwrap(), b"abc");
        assert!(read("sk-1").is_none() && read("agion-enc:v1:?").is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_value_opens_with_its_key_only() {
        use ring::aead::{LessSafeKey, UnboundKey, AES_256_GCM};
        let key = |byte| LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &[byte; 32]).unwrap());
        let closed = system::close_with(&key(1), b"sk-secret").unwrap();
        assert!(!closed.windows(9).any(|part| part == b"sk-secret"));
        assert_ne!(closed, system::close_with(&key(1), b"sk-secret").unwrap());
        assert_eq!(system::reveal_with(&key(1), &closed).unwrap(), b"sk-secret");
        assert!(system::reveal_with(&key(2), &closed).is_none());
        let mut changed = closed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(system::reveal_with(&key(1), &changed).is_none());
        assert!(system::reveal_with(&key(1), &closed[..5]).is_none());
    }

    /// Writes in the login keychain, then removes it: run by hand.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn the_keychain_gives_the_same_key_back() {
        let service = "Agion test (à supprimer)";
        let closed = system::close_with(&system::kept(service).unwrap(), b"sk-secret").unwrap();
        let again = system::kept(service).and_then(|key| system::reveal_with(&key, &closed));
        security_framework::passwords::delete_generic_password(service, "Agion").unwrap();
        assert_eq!(again.unwrap(), b"sk-secret");
    }

    #[cfg(windows)]
    #[test]
    fn windows_gives_a_value_back() {
        let closed = system::close(b"sk-secret").unwrap();
        assert!(!closed.windows(9).any(|part| part == b"sk-secret"));
        assert_eq!(system::reveal(&closed).unwrap(), b"sk-secret");
        assert!(system::reveal(b"autre chose").is_none());
    }
}
