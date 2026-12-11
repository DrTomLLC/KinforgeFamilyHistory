//! Opt-in, local-only library history. Never opens or creates a library.
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(super) const MAX_RECENT: usize = 16;
const MAX_BYTES: u64 = 8 * 1024 * 1024;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn normalize(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut result = Vec::new();
    for path in paths {
        if path.is_absolute() && !result.contains(&path) {
            result.push(path);
        }
        if result.len() == MAX_RECENT {
            break;
        }
    }
    result
}

/// Missing or explicitly disabled history is not permission to persist.
pub(super) fn load(path: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid(
            "Recent-library preference exceeds its format limit",
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes)?;
    if value["version"].as_u64() != Some(1) {
        return Err(invalid("Unsupported recent-library preference format"));
    }
    let enabled = value["enabled"]
        .as_bool()
        .ok_or_else(|| invalid("Missing history setting"))?;
    let paths: Vec<PathBuf> = serde_json::from_value(value["paths"].clone())?;
    if paths.len() > MAX_RECENT
        || paths.iter().any(|p| !p.is_absolute())
        || (!enabled && !paths.is_empty())
    {
        return Err(invalid("Invalid recent-library preference paths"));
    }
    Ok(enabled.then(|| normalize(paths)))
}

/// Only preference files are replaced, never a library. A failed write
/// leaves the previous preference intact. Disabling persists no path data.
pub(super) fn save(path: &Path, enabled: bool, paths: &[PathBuf]) -> io::Result<()> {
    let paths = if enabled {
        normalize(paths.iter().cloned())
    } else {
        Vec::new()
    };
    let bytes = serde_json::to_vec_pretty(
        &serde_json::json!({"version":1,"enabled":enabled,"paths":paths}),
    )?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid(
            "Recent-library preference exceeds its format limit",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing preference directory"))?;
    std::fs::create_dir_all(parent)?;
    let pending = parent.join(format!(
        ".recent-libraries-{}.pending",
        kinforge_core::models::PersonId::new()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&pending)?;
    let result = (|| {
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&pending, path)?;
        #[cfg(unix)]
        std::fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(pending);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_roundtrip_deduplicates_and_disabling_removes_paths() {
        let dir = std::env::temp_dir().join(format!(
            "kf-recent-{}",
            kinforge_core::models::PersonId::new()
        ));
        std::fs::create_dir(&dir).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        let file = dir.join("recent.json");
        assert_eq!(load(&file).unwrap(), None);
        let paths = (0..20)
            .map(|i| dir.join(format!("Private {i}.db")))
            .collect::<Vec<_>>();
        let mut repeated = vec![
            paths[0].clone(),
            paths[0].clone(),
            PathBuf::from("relative.db"),
        ];
        repeated.extend(paths.iter().cloned());
        save(&file, true, &repeated).unwrap();
        assert_eq!(load(&file).unwrap().unwrap(), paths[..MAX_RECENT]);
        assert!(!paths[0].exists(), "history must not create a library");
        save(&file, false, &paths).unwrap();
        assert_eq!(load(&file).unwrap(), None);
        let raw = std::fs::read_to_string(&file).unwrap();
        assert!(!raw.contains("Private"));
        std::fs::write(&file, b"invalid preference").unwrap();
        assert!(load(&file).is_err());
    }
}
