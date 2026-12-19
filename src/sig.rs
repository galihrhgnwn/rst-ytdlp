//! Graceful shutdown helpers.
//!
//! Downloads are written to temporary files that are only renamed or merged
//! into their final names when the whole operation succeeds. If the process
//! is interrupted with Ctrl-C, those temporary files would otherwise stay
//! behind. This module keeps a process-wide list of the temporary files
//! currently in flight and removes them when the user interrupts the run.

use std::path::PathBuf;
use std::sync::Mutex;

/// Temporary files currently being downloaded.
static TEMP_FILES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Track a temporary file so it is removed on interruption.
pub fn track_temp_file(path: PathBuf) {
    if let Ok(mut files) = TEMP_FILES.lock() {
        files.push(path);
    }
}

/// Remove every tracked temporary file.
///
/// Files that were already merged and removed are ignored; deleting a
/// nonexistent path is harmless.
pub fn cleanup_temp_files() {
    if let Ok(files) = TEMP_FILES.lock() {
        for path in files.iter() {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_files_are_removed_by_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.part");
        let b = dir.path().join("b.part");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();

        track_temp_file(a.clone());
        track_temp_file(b.clone());

        cleanup_temp_files();

        assert!(!a.exists());
        assert!(!b.exists());
    }

    #[test]
    fn cleanup_ignores_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone.part");
        track_temp_file(missing.clone());
        cleanup_temp_files();
        assert!(!missing.exists());
    }
}
