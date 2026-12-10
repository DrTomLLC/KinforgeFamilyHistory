//! Local archival review manifests. No network or source-file writes.
use super::*;
use kinforge_storage::originals::{ManagedOriginal, MAX_ORIGINAL_BYTES};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
};
const MAX_FILES: usize = 10000;
const MAX_SCAN_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_BATCH_FILES: usize = 128;
const MAX_MANIFEST_BYTES: u64 = 32 * 1024 * 1024;
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub hash: String,
    pub selected: bool,
    pub result: String,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scan {
    pub version: u32,
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
    pub skipped: usize,
    pub limited: bool,
}
fn ordinary(meta: &std::fs::Metadata) -> bool {
    let ordinary = !meta.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ordinary && meta.file_attributes() & 0x400 == 0
    }
    #[cfg(not(windows))]
    {
        ordinary
    }
}
fn supported(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "pdf"
                | "jpg"
                | "jpeg"
                | "png"
                | "tif"
                | "tiff"
                | "txt"
                | "md"
                | "csv"
                | "docx"
                | "webp"
        )
    })
}
pub fn scan_folder(root: &Path, known: HashSet<String>) -> Result<Scan, String> {
    if !root.is_absolute() {
        return Err("Choose an absolute folder path".into());
    }
    let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
    if !meta.is_dir() || !ordinary(&meta) {
        return Err("Choose a regular folder, not a symbolic link".into());
    }
    let mut scan = Scan {
        version: 1,
        root: root.to_path_buf(),
        entries: Vec::new(),
        warnings: Vec::new(),
        skipped: 0,
        limited: false,
    };
    let mut stack = vec![root.to_path_buf()];
    let mut seen = known;
    let mut bytes = 0_u64;
    let mut visited = 0;
    while let Some(dir) = stack.pop() {
        let items = match std::fs::read_dir(&dir) {
            Ok(i) => i,
            Err(e) => {
                scan.warnings.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        for item in items {
            visited += 1;
            if visited > MAX_FILES {
                scan.limited = true;
                return Ok(scan);
            }
            let result = item.and_then(|e| {
                let p = e.path();
                let m = std::fs::symlink_metadata(&p)?;
                Ok((p, m))
            });
            let (p, m) = match result {
                Ok(v) => v,
                Err(e) => {
                    scan.warnings.push(e.to_string());
                    continue;
                }
            };
            if !ordinary(&m) {
                scan.skipped += 1;
                continue;
            }
            if m.is_dir() {
                stack.push(p);
                continue;
            }
            if !m.is_file() || !supported(&p) || m.len() > MAX_ORIGINAL_BYTES as u64 {
                scan.skipped += 1;
                continue;
            }
            if bytes.saturating_add(m.len()) > MAX_SCAN_BYTES {
                scan.limited = true;
                return Ok(scan);
            }
            bytes += m.len();
            match ManagedOriginal::read_file(MediaId::new(), &p) {
                Ok(o) => {
                    let duplicate = !seen.insert(o.sha256.clone());
                    scan.entries.push(Entry {
                        path: p,
                        size: o.bytes.len() as u64,
                        hash: o.sha256,
                        selected: false,
                        result: if duplicate {
                            "Duplicate bytes - skipped".into()
                        } else {
                            String::new()
                        },
                    });
                }
                Err(e) => scan.warnings.push(format!("{}: {e}", p.display())),
            }
        }
    }
    scan.entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(scan)
}
fn invalid(message: impl Into<String>) -> KinforgeError {
    KinforgeError::Validation(message.into())
}
impl Scan {
    pub fn validate(&self) -> KinforgeResult<()> {
        if self.version != 1
            || !self.root.is_absolute()
            || self.entries.len() > MAX_FILES
            || self.warnings.len() > MAX_FILES
        {
            return Err(invalid("Unsupported or oversized archive review manifest"));
        }
        let mut paths = HashSet::new();
        for e in &self.entries {
            let relative = e
                .path
                .strip_prefix(&self.root)
                .map_err(|_| invalid("File outside reviewed folder"))?;
            if relative.as_os_str().is_empty()
                || relative
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
                || !supported(&e.path)
                || e.size > MAX_ORIGINAL_BYTES as u64
                || e.hash.len() != 64
                || !e
                    .hash
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
                || !paths.insert(&e.path)
            {
                return Err(invalid("Invalid or repeated reviewed file"));
            }
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> KinforgeResult<()> {
        self.validate()?;
        let data = serde_json::to_vec_pretty(self).map_err(|e| invalid(e.to_string()))?;
        if data.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(invalid("Manifest exceeds 32 MiB"));
        }
        kinforge_storage::backup::publish_new_file(path, |file| {
            file.write_all(&data)?;
            Ok(())
        })
    }
    pub fn load(path: &Path) -> KinforgeResult<Self> {
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_MANIFEST_BYTES + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(invalid("Manifest exceeds 32 MiB"));
        }
        let value: Self = serde_json::from_slice(&data).map_err(|e| invalid(e.to_string()))?;
        value.validate()?;
        Ok(value)
    }
    pub fn selected_indices(&self) -> KinforgeResult<Vec<usize>> {
        self.validate()?;
        let selected: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.selected)
            .map(|(i, _)| i)
            .collect();
        let size: u64 = selected.iter().map(|i| self.entries[*i].size).sum();
        if selected.is_empty() || selected.len() > MAX_BATCH_FILES || size > MAX_BATCH_BYTES {
            return Err(invalid("Select 1-128 files totaling no more than 128 MiB"));
        }
        Ok(selected)
    }
    fn checked_path(&self, index: usize) -> KinforgeResult<PathBuf> {
        let e = self
            .entries
            .get(index)
            .ok_or_else(|| invalid("No such reviewed entry"))?;
        let relative = e
            .path
            .strip_prefix(&self.root)
            .map_err(|_| invalid("File outside reviewed folder"))?;
        let mut checked = self.root.clone();
        let root = std::fs::symlink_metadata(&checked)?;
        if !root.is_dir() || !ordinary(&root) {
            return Err(invalid("Reviewed folder is no longer a regular directory"));
        }
        for component in relative.components() {
            let std::path::Component::Normal(part) = component else {
                return Err(invalid("Invalid reviewed path"));
            };
            checked.push(part);
            let meta = std::fs::symlink_metadata(&checked)?;
            if !ordinary(&meta) {
                return Err(invalid("Reviewed path contains a link or reparse point"));
            }
        }
        let meta = std::fs::symlink_metadata(&checked)?;
        if !meta.is_file() || meta.len() != e.size || !supported(&checked) {
            return Err(invalid("Reviewed file size or type changed; scan again"));
        }
        Ok(checked)
    }

    /// Read a reviewed document for inspection without writing to the library.
    pub fn preview_entry(&self, index: usize) -> KinforgeResult<Vec<u8>> {
        let path = self.checked_path(index)?;
        let original = ManagedOriginal::read_file(MediaId::new(), &path)?;
        if original.sha256 != self.entries[index].hash {
            return Err(invalid("Reviewed bytes changed; scan again"));
        }
        Ok(original.bytes)
    }

    pub fn import_entry(
        &self,
        app: &Application,
        index: usize,
        link: Option<(MediaEntityType, String)>,
    ) -> KinforgeResult<Option<Media>> {
        let checked = self.checked_path(index)?;
        let e = &self.entries[index];
        let title = e
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid filename"))?;
        let mut media = Media::new(title, MediaType::Document);
        media.description = Some(format!("Imported from reviewed file: {}", e.path.display()));
        app.preserve_reviewed_media(media, &checked, &e.hash, link)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_roundtrip_is_bounded_and_refuses_overwrite_and_escaped_paths() {
        let root = std::env::temp_dir().join(format!("kf-review-{}", MediaId::new()));
        std::fs::create_dir(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(root.clone());
        std::fs::write(root.join("record.txt"), b"original").unwrap();
        let mut review = scan_folder(&root, HashSet::new()).unwrap();
        assert_eq!(review.entries.len(), 1);
        assert!(review.selected_indices().is_err());
        review.entries[0].selected = true;
        let file = root.join("review.json");
        review.save(&file).unwrap();
        let before = std::fs::read(&file).unwrap();
        assert!(review.save(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let mut loaded = Scan::load(&file).unwrap();
        assert_eq!(loaded.selected_indices().unwrap(), vec![0]);
        let app = Application::open_in_memory().unwrap();
        assert!(loaded.import_entry(&app, 0, None).unwrap().is_some());
        assert!(loaded.import_entry(&app, 0, None).unwrap().is_none());
        loaded.entries[0].path = root.join("..").join("outside.txt");
        assert!(loaded.validate().is_err());
        assert!(loaded.import_entry(&app, 0, None).is_err());
        assert_eq!(app.list_original_info().unwrap().len(), 1);
    }
}
