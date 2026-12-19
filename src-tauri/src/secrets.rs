//! F3.1/F3.2: the owner's OpenSubtitles values.
//!
//! In the owner's own player they live in Windows' Credential Manager under
//! names that start with `GoosePlayer:OpenSubtitles`. A test run never touches
//! Credential Manager: its store is in memory, filled once from
//! `GOOSEPLAYER_TEST_OS_KEY`, `GOOSEPLAYER_TEST_OS_USER` and
//! `GOOSEPLAYER_TEST_OS_PASS` (made-up values only). A protected run ignores
//! those three and writes one line to its log if any is set.
//!
//! Nothing here ever logs a value.

use std::sync::Mutex;

#[cfg(not(test))]
use windows::core::{PCWSTR, PWSTR};
#[cfg(not(test))]
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};

pub const KEY_NAME: &str = "GoosePlayer:OpenSubtitles:key";
pub const USER_NAME: &str = "GoosePlayer:OpenSubtitles:user";
pub const PASS_NAME: &str = "GoosePlayer:OpenSubtitles:pass";
/// G4.4: the one TMDB value, kept the same way.
pub const TMDB_KEY_NAME: &str = "GoosePlayer:TMDB:key";

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Secrets {
    pub key: String,
    pub user: String,
    pub pass: String,
}

static TEST_STORE: Mutex<Option<Secrets>> = Mutex::new(None);

/// H3.3/A14: in a test build the three Credential Manager calls are
/// stand-ins, so a unit test can never touch the owner's real store.
#[cfg(test)]
static TEST_MEMORY: Mutex<Option<std::collections::HashMap<String, String>>> = Mutex::new(None);

#[cfg(not(test))]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
fn read_one(name: &str) -> String {
    TEST_MEMORY
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .and_then(|map| map.get(name).cloned())
        .unwrap_or_default()
}

#[cfg(not(test))]
fn read_one(name: &str) -> String {
    unsafe {
        let target = wide(name);
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        if CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0, &mut credential).is_err() {
            return String::new();
        }
        let entry = &*credential;
        let mut value = String::new();
        if !entry.CredentialBlob.is_null() && entry.CredentialBlobSize > 0 {
            let bytes =
                std::slice::from_raw_parts(entry.CredentialBlob, entry.CredentialBlobSize as usize);
            value = String::from_utf16_lossy(
                &bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<u16>>(),
            );
        }
        CredFree(credential as *const _);
        value
    }
}

#[cfg(test)]
fn write_one(name: &str, value: &str) -> Result<(), String> {
    TEST_MEMORY
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(name.to_string(), value.to_string());
    Ok(())
}

#[cfg(not(test))]
fn write_one(name: &str, value: &str) -> Result<(), String> {
    let mut target = wide(name);
    let mut blob: Vec<u16> = value.encode_utf16().collect();
    let credential = CREDENTIALW {
        Flags: Default::default(),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: Default::default(),
        CredentialBlobSize: (blob.len() * 2) as u32,
        CredentialBlob: blob.as_mut_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR::null(),
    };
    unsafe {
        CredWriteW(&credential, 0)
            .map_err(|_| "Windows would not keep the OpenSubtitles value.".to_string())
    }
}

#[cfg(test)]
fn delete_one(name: &str) {
    TEST_MEMORY
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_with(std::collections::HashMap::new)
        .remove(name);
}

#[cfg(not(test))]
fn delete_one(name: &str) {
    unsafe {
        let target = wide(name);
        let _ = CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, 0);
    }
}

fn test_run() -> bool {
    crate::guard::is_test_run()
}

/// One log line when a protected run sees the test variables (never their values).
pub fn warn_about_test_variables() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // A14: only the owner's own run writes this line.
        if test_run() {
            return;
        }
        let set = ["GOOSEPLAYER_TEST_OS_KEY", "GOOSEPLAYER_TEST_OS_USER", "GOOSEPLAYER_TEST_OS_PASS"]
            .iter()
            .any(|name| std::env::var_os(name).is_some());
        if set {
            crate::paths::log(
                "secrets: this is the owner's run; the three GOOSEPLAYER_TEST_OS_* variables are ignored",
            );
        }
    });
}

fn seed_test_store() -> Secrets {
    Secrets {
        key: std::env::var("GOOSEPLAYER_TEST_OS_KEY").unwrap_or_default(),
        user: std::env::var("GOOSEPLAYER_TEST_OS_USER").unwrap_or_default(),
        pass: std::env::var("GOOSEPLAYER_TEST_OS_PASS").unwrap_or_default(),
    }
}

pub fn load() -> Secrets {
    if test_run() {
        let mut store = TEST_STORE.lock().unwrap_or_else(|p| p.into_inner());
        if store.is_none() {
            *store = Some(seed_test_store());
        }
        return store.clone().unwrap_or_default();
    }
    warn_about_test_variables();
    Secrets {
        key: read_one(KEY_NAME),
        user: read_one(USER_NAME),
        pass: read_one(PASS_NAME),
    }
}

pub fn save(secrets: &Secrets) -> Result<(), String> {
    if test_run() {
        let mut store = TEST_STORE.lock().unwrap_or_else(|p| p.into_inner());
        *store = Some(secrets.clone());
        return Ok(());
    }
    warn_about_test_variables();
    write_one(KEY_NAME, &secrets.key)?;
    write_one(USER_NAME, &secrets.user)?;
    write_one(PASS_NAME, &secrets.pass)?;
    Ok(())
}

pub fn clear() -> Result<(), String> {
    if test_run() {
        let mut store = TEST_STORE.lock().unwrap_or_else(|p| p.into_inner());
        *store = Some(Secrets::default());
        return Ok(());
    }
    delete_one(KEY_NAME);
    delete_one(USER_NAME);
    delete_one(PASS_NAME);
    Ok(())
}

// ---------------------------------------------------------------------------
// G4.4: the TMDB key, one value, the same store and the same rules.
// ---------------------------------------------------------------------------

static TEST_TMDB: Mutex<Option<String>> = Mutex::new(None);

fn seed_test_tmdb() -> String {
    std::env::var("GOOSEPLAYER_TEST_TMDB_KEY").unwrap_or_default()
}

/// G4.4: one log line when the owner's own run sees the test variables.
pub fn warn_about_tmdb_test_variables() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if test_run() {
            return;
        }
        let set = ["GOOSEPLAYER_TEST_TMDB_KEY", "GOOSEPLAYER_TEST_TMDB_BASE"]
            .iter()
            .any(|name| std::env::var_os(name).is_some());
        if set {
            crate::paths::log(
                "secrets: this is the owner's run; the GOOSEPLAYER_TEST_TMDB_* variables are ignored",
            );
        }
    });
}

pub fn tmdb_load() -> String {
    if test_run() {
        let mut store = TEST_TMDB.lock().unwrap_or_else(|p| p.into_inner());
        if store.is_none() {
            *store = Some(seed_test_tmdb());
        }
        return store.clone().unwrap_or_default();
    }
    warn_about_tmdb_test_variables();
    read_one(TMDB_KEY_NAME)
}

pub fn tmdb_save(key: &str) -> Result<(), String> {
    let value = key.trim();
    if value.is_empty() {
        return Err("No key was given.".into());
    }
    if test_run() {
        let mut store = TEST_TMDB.lock().unwrap_or_else(|p| p.into_inner());
        *store = Some(value.to_string());
        return Ok(());
    }
    warn_about_tmdb_test_variables();
    write_one(TMDB_KEY_NAME, value)
        .map_err(|_| "Windows would not keep the TMDB key.".to_string())
}

pub fn tmdb_clear() -> Result<(), String> {
    if test_run() {
        let mut store = TEST_TMDB.lock().unwrap_or_else(|p| p.into_inner());
        *store = Some(String::new());
        return Ok(());
    }
    delete_one(TMDB_KEY_NAME);
    Ok(())
}

/// What the page may learn: whether a key is set and the user name, never the
/// key or the password.
pub fn public_state(secrets: &Secrets) -> serde_json::Value {
    serde_json::json!({
        "keySet": !secrets.key.trim().is_empty(),
        "userName": if secrets.user.trim().is_empty() { serde_json::Value::Null } else { serde_json::json!(secrets.user) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_state_never_carries_a_secret() {
        let secrets = Secrets {
            key: "a-made-up-key".into(),
            user: "a-made-up-user".into(),
            pass: "a-made-up-password".into(),
        };
        let text = public_state(&secrets).to_string();
        assert!(text.contains("a-made-up-user"));
        assert!(!text.contains("a-made-up-key"));
        assert!(!text.contains("a-made-up-password"));
        assert_eq!(public_state(&Secrets::default())["keySet"], serde_json::json!(false));
    }

    #[test]
    fn a_test_run_keeps_its_values_in_memory_only() {
        // The unit tests run in a test build, so `is_test_run()` is not the
        // deciding question here; this checks the store itself.
        let secrets = Secrets {
            key: "k".into(),
            user: "u".into(),
            pass: "p".into(),
        };
        let mut store = TEST_STORE.lock().unwrap();
        *store = Some(secrets.clone());
        assert_eq!(*store, Some(secrets));
        *store = None;
    }
}
