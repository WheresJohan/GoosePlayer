//! Cross-process coordination for files shared by two app windows.
//!
//! Each profile can be opened by two GoosePlayer processes at once. In-process
//! mutexes only protect one process, so read/modify/write file operations take
//! a named OS mutex derived from the target path. The OS releases it if a
//! process exits unexpectedly.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

static PROCESS_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    /// Lock keys already held by this thread, so a combined operation can call
    /// a helper that locks the same file again without deadlocking.
    static HELD_LOCKS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

fn lock_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

struct HeldLock(String);
impl Drop for HeldLock {
    fn drop(&mut self) {
        HELD_LOCKS.with(|held| {
            held.borrow_mut().remove(&self.0);
        });
    }
}

/// Run a short read/modify/write critical section serialized both inside this
/// process and against another process using the same target file. Nested
/// calls for the same path on the same thread reuse the outer lock.
pub fn with_file_lock<T>(
    path: &Path,
    action: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let key = lock_key(path);
    if HELD_LOCKS.with(|held| held.borrow().contains(&key)) {
        return action();
    }
    let _process = PROCESS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _cross = CrossProcessLock::acquire(path)?;
    HELD_LOCKS.with(|held| {
        held.borrow_mut().insert(key.clone());
    });
    let _held = HeldLock(key);
    action()
}

#[cfg(windows)]
struct CrossProcessLock {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl CrossProcessLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        use std::hash::{Hash, Hasher};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            CreateMutexW, WaitForSingleObject, INFINITE,
        };
        let normalized = lock_key(path);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        normalized.hash(&mut hasher);
        let name = format!("Local\\GoosePlayerFile-{:016x}", hasher.finish());
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|error| format!("Could not create the file lock: {error}"))?;
        let waited = unsafe { WaitForSingleObject(handle, INFINITE) };
        if waited != WAIT_OBJECT_0 && waited != WAIT_ABANDONED {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Err("Could not wait for the file lock.".into());
        }
        Ok(Self { handle })
    }
}

#[cfg(windows)]
impl Drop for CrossProcessLock {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::ReleaseMutex;
        unsafe {
            let _ = ReleaseMutex(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(not(windows))]
struct CrossProcessLock {
    path: std::path::PathBuf,
}

#[cfg(not(windows))]
impl CrossProcessLock {
    fn acquire(path: &Path) -> Result<Self, String> {
        let lock_path = path.with_extension("gp-lock");
        for _ in 0..12000 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(_) => return Ok(Self { path: lock_path }),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) => return Err(format!("Could not create the file lock: {error}")),
            }
        }
        Err("The file lock timed out.".into())
    }
}

#[cfg(not(windows))]
impl Drop for CrossProcessLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
