use std::fs;
use std::path::{Path, PathBuf};

/// A file-based exclusive lock for repository operations.
///
/// Uses an atomic `mkdir` to acquire the lock. The lock is released when the
/// `Lock` value is dropped (the lock directory is removed).
pub struct Lock {
    _dir: PathBuf,
}

impl Lock {
    /// Attempt to acquire an exclusive lock for the repository at `root`.
    /// Returns `Err(WouldBlock)` if another process holds the lock.
    pub fn acquire(root: &Path) -> std::io::Result<Lock> {
        let lock_dir = root.join(".rev").join(".lock");
        match fs::create_dir(&lock_dir) {
            Ok(()) => Ok(Lock { _dir: lock_dir }),
            Err(e) => Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                format!("could not acquire repository lock: {}", e),
            )),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self._dir);
    }
}
