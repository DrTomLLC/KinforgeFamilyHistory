pub mod backup;
mod migrations;
pub mod repository;

pub use repository::{Database, DatabaseStats, FtsPage, FtsResult};
pub mod originals;

pub mod recovery;

/// Use SQLite's bundled long-path VFS on Windows for all file-backed connections,
/// including recovery reads. Preserve the caller's access flags.
pub(crate) fn open_file_connection(
    path: &std::path::Path,
    flags: rusqlite::OpenFlags,
) -> rusqlite::Result<rusqlite::Connection> {
    #[cfg(windows)]
    {
        let absolute = std::path::absolute(path)
            .map_err(|_| rusqlite::Error::InvalidPath(path.to_path_buf()))?;
        let extended = if absolute.as_os_str().len() >= 240 {
            let parent = absolute
                .parent()
                .ok_or_else(|| rusqlite::Error::InvalidPath(absolute.clone()))?;
            let name = absolute
                .file_name()
                .ok_or_else(|| rusqlite::Error::InvalidPath(absolute.clone()))?;
            parent
                .canonicalize()
                .map_err(|_| rusqlite::Error::InvalidPath(absolute.clone()))?
                .join(name)
        } else {
            absolute
        };
        rusqlite::Connection::open_with_flags_and_vfs(extended, flags, "win32-longpath")
    }
    #[cfg(not(windows))]
    {
        rusqlite::Connection::open_with_flags(path, flags)
    }
}
