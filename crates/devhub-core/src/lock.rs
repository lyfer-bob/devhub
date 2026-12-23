//! One DevHub per data folder: two at once would fight over SQLite writes, the Telegram bot
//! (getUpdates 409) and reminders. An OS file lock, so a crash never leaves a stale lock.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// Held for the life of the app; dropping it releases the lock.
#[derive(Debug)]
pub struct DataLock(#[allow(dead_code)] File);

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("DevHub is already running with this data folder")]
    AlreadyRunning,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub fn acquire(dir: &Path) -> Result<DataLock, LockError> {
    std::fs::create_dir_all(dir)?;
    let f = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("devhub.lock"))?;
    match f.try_lock() {
        Ok(()) => Ok(DataLock(f)),
        Err(TryLockError::WouldBlock) => Err(LockError::AlreadyRunning),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_holder_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let a = super::acquire(d.path()).unwrap();
        assert!(matches!(super::acquire(d.path()), Err(super::LockError::AlreadyRunning)));
        drop(a);
        // On Linux a process another test spawns at this moment shares the file handle until its
        // exec closes it, so the lock can outlive `drop` by a moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match super::acquire(d.path()) {
                Ok(_) => break,
                Err(super::LockError::AlreadyRunning) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(20))
                }
                Err(e) => panic!("{e}"),
            }
        }
    }
}
