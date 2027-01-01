//! The keys and tokens Agion writes to its files, closed: the
//! settings file alone, copied or read by another program, gives nothing away.
//!
//! - macOS and Linux: one random key closes every value (AES-256-GCM). It is in a
//!   file only the user can read, not in the keychain: without an Apple
//!   signature, macOS asked for the password of the Mac after each update, and a
//!   server has none;
//! - Windows: DPAPI, tied to the Windows session of the user;
//! - elsewhere, and in a debug build, the values stay as they are, in a file
//!   only the user can read.
//!
//! Nothing here can lose a key: what cannot be closed is written as before, and
//! what cannot be opened stays closed in the file until the system gives access.

use base64::Engine;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MARK: &str = "agion-enc:v1:";

/// What a request says instead of going out with a closed key.
pub const LOCKED: &str = "la clé enregistrée ne peut pas être ouverte. Redémarre Agion et accepte la demande de l'ordinateur \
s'il en fait une, ou saisis la clé à nouveau dans les réglages.";

/// The data folder of the app, once it opened the vault. The tests and the
/// other programs that use this library never touch the key of the user.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

pub fn open(data_dir: &Path) {
    let _ = FOLDER.set(data_dir.to_path_buf());
}

pub fn is_closed(value: &str) -> bool {
    value.starts_with(MARK)
}

/// The value as it goes in a file.
pub fn close(value: &str) -> String {
    if value.is_empty() || is_closed(value) || cfg!(debug_assertions) || FOLDER.get().is_none() {
        return value.to_string();
    }
    system::close(value.as_bytes()).map_or_else(|| value.to_string(), |closed| write(&closed))
}

/// The value as the app uses it, still closed when the system refuses.
pub fn reveal(value: &str) -> String {
    if FOLDER.get().is_none() {
        return value.to_string();
    }
    let opened = read(value)
        .and_then(|closed| system::reveal(&closed))
        .and_then(|plain| String::from_utf8(plain).ok());
    opened.unwrap_or_else(|| value.to_string())
}

fn write(closed: &[u8]) -> String {
    format!(
        "{MARK}{}",
        base64::engine::general_purpose::STANDARD.encode(closed)
    )
}

fn read(value: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD
        .decode(value.strip_prefix(MARK)?)
        .ok()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod system {
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
    use ring::rand::{SecureRandom, SystemRandom};
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::path::Path;
    use std::sync::OnceLock;

    /// Looked for once per run: a refusal is not asked again at every save.
    fn key() -> Option<&'static LessSafeKey> {
        static KEY: OnceLock<Option<LessSafeKey>> = OnceLock::new();
        KEY.get_or_init(|| kept(super::FOLDER.get()?, from_keychain))
            .as_ref()
    }

    /// Where the key was up to 0.4.1. None: there is none. macOS asks the user
    /// for their password here, so only without a key file.
    #[cfg(target_os = "macos")]
    fn from_keychain() -> Result<Option<Vec<u8>>, String> {
        use security_framework::passwords::{generic_password, PasswordOptions};
        const NOT_FOUND: i32 = -25300;
        match generic_password(PasswordOptions::new_generic_password(
            "Agion Safe Storage",
            "Agion",
        )) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    #[cfg(target_os = "linux")]
    fn from_keychain() -> Result<Option<Vec<u8>>, String> {
        Ok(None)
    }

    /// The key of the file; the first time, the `former` one or a new one goes
    /// in it. A new key never replaces one that exists and could not be read.
    pub(super) fn kept(
        folder: &Path,
        former: impl FnOnce() -> Result<Option<Vec<u8>>, String>,
    ) -> Option<LessSafeKey> {
        let file = folder.join("vault.key");
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let former = former()
                    .inspect_err(|error| crate::note!("le trousseau ne s'ouvre pas : {error}"))
                    .ok()?;
                let known = former.is_some();
                let bytes = match former {
                    Some(bytes) => bytes,
                    None => {
                        let mut bytes = vec![0; 32];
                        SystemRandom::new().fill(&mut bytes).ok()?;
                        bytes
                    }
                };
                if let Err(error) = write(&file, &bytes) {
                    crate::note!("la clé d'Agion ne s'enregistre pas : {error}");
                    // The keychain still has the former one; a new one would be lost.
                    if !known {
                        return None;
                    }
                }
                bytes
            }
            Err(error) => {
                crate::note!("la clé d'Agion ne se lit pas : {error}");
                return None;
            }
        };
        UnboundKey::new(&AES_256_GCM, &bytes)
            .ok()
            .map(LessSafeKey::new)
    }

    /// Whole or not at all, and never readable by another user.
    fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = file.with_extension("key.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        std::fs::rename(&tmp, file)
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
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(start), Aad::empty(), &mut text)
            .ok()?;
        Some([start.as_slice(), &text].concat())
    }

    pub(super) fn reveal_with(key: &LessSafeKey, closed: &[u8]) -> Option<Vec<u8>> {
        let (start, text) = closed.split_at_checked(NONCE_LEN)?;
        let mut text = text.to_vec();
        let plain = key
            .open_in_place(
                Nonce::try_assume_unique_for_key(start).ok()?,
                Aad::empty(),
                &mut text,
            )
            .ok()?;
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
            CryptProtectData(
                input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                output,
            )
        })
    }

    pub fn reveal(closed: &[u8]) -> Option<Vec<u8>> {
        converted(closed, |input, output| unsafe {
            CryptUnprotectData(
                input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                output,
            )
        })
    }

    /// Windows allocates the answer: it is copied, then freed.
    fn converted(
        from: &[u8],
        call: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> i32,
    ) -> Option<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: from.len().try_into().ok()?,
            pbData: from.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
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

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_key_leaves_the_keychain_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("vault.key");
        // Refused: no other key is made, the values closed before would be lost.
        assert!(system::kept(dir.path(), || Err("refusé".into())).is_none());
        assert!(!file.exists());

        let former = system::kept(dir.path(), || Ok(Some(vec![7; 32]))).unwrap();
        let closed = system::close_with(&former, b"sk-secret").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), [7; 32]);
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(crate::tools::private::holds_keys(&file));

        let again = system::kept(dir.path(), || panic!("the keychain is asked again")).unwrap();
        assert_eq!(system::reveal_with(&again, &closed).unwrap(), b"sk-secret");
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_new_install_makes_its_own_key() {
        let dir = tempfile::tempdir().unwrap();
        let closed = system::close_with(
            &system::kept(dir.path(), || Ok(None)).unwrap(),
            b"sk-secret",
        )
        .unwrap();
        let again = system::kept(dir.path(), || Err("pas demandé".into())).unwrap();
        assert_eq!(system::reveal_with(&again, &closed).unwrap(), b"sk-secret");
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
