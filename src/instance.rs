//! Single-instance guard: only one UZ Lite may run against a given data directory.
//!
//! The lock is a Windows named mutex whose name is derived from the directory that
//! holds `state.json`, so different `LOCALAPPDATA` roots (automation tests) never
//! interfere with each other while two launches against the same data directory do.
//! On other platforms this is a no-op that always succeeds.

use std::path::Path;

/// Normalize a directory so path case and separator style map to the same key.
fn normalize_dir_key(dir: &Path) -> String {
    let raw = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut key = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\\' && key.ends_with('\\') {
            continue;
        }
        key.push(ch);
    }
    let trimmed = key.trim_end_matches('\\');
    if trimmed.is_empty() {
        "\\".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Derive the mutex name for a data directory (`Local\UZLite-<fnv1a64 hex>`).
pub fn mutex_name_for_dir(dir: &Path) -> String {
    let key = normalize_dir_key(dir);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("Local\\UZLite-{hash:016x}")
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, MB_ICONINFORMATION, MB_OK, MessageBoxW, SW_RESTORE, SetForegroundWindow,
        ShowWindow,
    };

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Test/automation switch: never show or focus anything.
    fn quiet_test_mode() -> bool {
        std::env::var("UZLITE_TEST_QUIET").is_ok_and(|v| v == "1")
    }

    pub struct InstanceLock {
        handle: HANDLE,
    }

    impl Drop for InstanceLock {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe { CloseHandle(self.handle) };
            }
        }
    }

    pub fn acquire(dir: &Path) -> Option<InstanceLock> {
        let name = wide(&mutex_name_for_dir(dir));
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // The mutex could not be created; let the app start instead of locking the user out.
            return Some(InstanceLock { handle });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(InstanceLock { handle })
    }

    /// Bring the already-running window to the front, or tell the user it is running.
    pub fn focus_existing() {
        if quiet_test_mode() {
            return;
        }
        for title in ["UZ Lite - 高效影视聚合", "UZ Lite"] {
            let wide_title = wide(title);
            let hwnd = unsafe { FindWindowW(std::ptr::null(), wide_title.as_ptr()) };
            if !hwnd.is_null() {
                unsafe {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
                return;
            }
        }
        let text = wide("UZ Lite 已在运行");
        let caption = wide("UZ Lite");
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub struct InstanceLock;

    pub fn acquire(_dir: &Path) -> Option<InstanceLock> {
        Some(InstanceLock)
    }

    pub fn focus_existing() {}
}

pub use platform::{InstanceLock, acquire, focus_existing};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn mutex_name_is_stable_and_normalizes_case_and_separators() {
        let a = mutex_name_for_dir(&PathBuf::from(r"C:\Users\Demo\AppData\Local\UZLite"));
        let b = mutex_name_for_dir(&PathBuf::from(r"C:\Users\Demo\AppData\Local\UZLite"));
        let c = mutex_name_for_dir(&PathBuf::from("c:/users/demo/appdata/local/uzlite/"));
        let d = mutex_name_for_dir(&PathBuf::from(r"c:\\USERS\DEMO\APPDATA\LOCAL\UZLITE"));
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a, d);
        assert!(a.starts_with("Local\\UZLite-"), "{a}");
        assert_eq!(a.len(), "Local\\UZLite-".len() + 16);
    }

    #[test]
    fn mutex_name_differs_for_different_data_dirs() {
        let a = mutex_name_for_dir(&Path::new(r"C:\Temp\one\UZLite"));
        let b = mutex_name_for_dir(&Path::new(r"C:\Temp\two\UZLite"));
        let c = mutex_name_for_dir(&Path::new(r"C:\Temp\one\UZLite2"));
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(b, c);
    }
}
