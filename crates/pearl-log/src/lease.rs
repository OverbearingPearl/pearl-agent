//! lease --- the one writer a log has.
//!
//! A log with one writer is what lets a launch hand the queue back on the next
//! start: two processes restoring the same list would run the same tasks twice
//! and charge for both.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::store::{Result, StoreError};

#[cfg(not(windows))]
unsafe extern "C" {
    /// Ask the kernel whether a process exists, without sending a signal.
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(not(windows))]
fn libc_kill(pid: i32, sig: i32) -> i32 {
    unsafe { kill(pid, sig) }
}

/// What a claim says about the process that took it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    /// The process is there: the claim is live and the directory is taken.
    Runs,
    /// The process is gone: a window killed by its terminal, whose claim the
    /// next window may clear.
    Gone,
    /// Nothing here can say. The claim stands, because a guess that it does
    /// not is the guess that costs a running window its log.
    Unknown,
}

/// The claim one process holds on a log.
///
/// A log with one writer is what lets a launch hand the queue back on the next
/// start: two processes restoring the same list would run the same tasks twice
/// and charge for both. The claim is a file beside the log, created exclusively
/// and removed when the last handle closes. A process that dies without
/// cleaning up leaves it behind, so the words name the file to remove.
#[derive(Debug)]
pub(crate) struct Lease {
    path: PathBuf,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Lease {
    pub(crate) fn take(lock: PathBuf, log: &Path) -> Result<Arc<Self>> {
        Self::take_once(lock, log, 0)
    }

    /// What the process named by a claim is doing.
    ///
    /// `kill -0` answers for a zombie too, and a window closed by its terminal
    /// manager is exactly the case this is for, so the process's state is read:
    /// a dead one is a `Z`, and one that no longer exists prints nothing.
    ///
    /// The three answers are not two. A probe that fails says nothing about
    /// the process -- a machine may have no `ps`, and a confinement may
    /// refuse to run one -- and reading that failure as "gone" cleared the
    /// claim of a window that was running, which is this file's one promise
    /// gone quietly. So an unreadable claim and an unanswerable probe are
    /// their own answer, and the claim stands.
    fn holder(pid: &str) -> Holder {
        if pid.is_empty() || !pid.bytes().all(|byte| byte.is_ascii_digit()) {
            return Holder::Unknown;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::{
                CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GetLastError,
            };
            use windows_sys::Win32::System::Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            };

            // `STILL_ACTIVE` is a macro in the Windows headers, not an export
            // `windows-sys` carries.
            const STILL_ACTIVE: u32 = 259;

            let Ok(pid) = pid.parse::<u32>() else {
                return Holder::Unknown;
            };
            // SAFETY: OpenProcess returns null or a handle this scope owns.
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if handle.is_null() {
                // SAFETY: reads the error OpenProcess just set on this thread.
                return match unsafe { GetLastError() } {
                    ERROR_INVALID_PARAMETER => Holder::Gone,
                    ERROR_ACCESS_DENIED => Holder::Runs,
                    _ => Holder::Unknown,
                };
            }
            let mut code = 0u32;
            // SAFETY: the handle is valid and `code` is a live local.
            let read = unsafe { GetExitCodeProcess(handle, &mut code) };
            // SAFETY: we own the handle and use it no further.
            unsafe { CloseHandle(handle) };
            if read == 0 {
                return Holder::Unknown;
            }
            if code == STILL_ACTIVE {
                Holder::Runs
            } else {
                Holder::Gone
            }
        }
        #[cfg(not(windows))]
        {
            let alive = libc_kill(pid.parse::<i32>().unwrap_or(-1), 0) == 0;
            if !alive {
                let err = std::io::Error::last_os_error();
                return if err.raw_os_error() == Some(3) {
                    Holder::Gone
                } else {
                    Holder::Unknown
                };
            }
            let seen = std::process::Command::new("ps")
                .args(["-o", "stat=", "-p", pid])
                .stderr(std::process::Stdio::null())
                .output();
            let out = match seen {
                Ok(out) => out,
                Err(_) => return Holder::Unknown,
            };
            let stat = String::from_utf8_lossy(&out.stdout);
            let stat = stat.trim();
            if stat.is_empty() {
                return if out.status.code() == Some(1) {
                    Holder::Gone
                } else {
                    Holder::Unknown
                };
            }
            if stat.starts_with('Z') {
                Holder::Gone
            } else {
                Holder::Runs
            }
        }
    }

    fn take_once(lock: PathBuf, log: &Path, tries: usize) -> Result<Arc<Self>> {
        match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                Ok(Arc::new(Self { path: lock }))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries == 0 => {
                let holder = std::fs::read_to_string(&lock).unwrap_or_default();
                if Self::holder(holder.trim()) == Holder::Gone {
                    let _ = std::fs::remove_file(&lock);
                    Self::take_once(lock, log, 1)
                } else {
                    Err(StoreError::Busy {
                        path: log.to_path_buf(),
                        lock,
                    })
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(StoreError::Busy {
                path: log.to_path_buf(),
                lock,
            }),
            Err(e) => Err(e.into()),
        }
    }
}
