use super::*;
use kinforge_storage::originals::{ManagedOriginal, MAX_ORIGINAL_BYTES};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    thread::JoinHandle,
};

const MAX_FILES: usize = 10000;
const MAX_SCAN_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_BATCH_BYTES: u64 = 128 * 1024 * 1024;
const MAX_BATCH_FILES: usize = 128;

struct Entry {
    path: PathBuf,
    size: u64,
    hash: String,
    selected: bool,
    result: String,
}
struct Scan {
    entries: Vec<Entry>,
    warnings: Vec<String>,
    skipped: usize,
    limited: bool,
}
#[derive(Default)]
pub(super) struct Bulk {
    folder: String,
    open: bool,
    target: Option<(MediaEntityType, String)>,
    worker: Option<JoinHandle<Result<Scan, String>>>,
    scan: Option<Scan>,
    error: String,
    queue: Vec<usize>,
    processed: usize,
    imported: usize,
    duplicates: usize,
    failed: usize,
}
fn ordinary(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    true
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
fn scan_folder(root: &Path, known: HashSet<String>) -> Result<Scan, String> {
    let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
    if !meta.is_dir() || !ordinary(&meta) {
        return Err("Choose a regular folder, not a symbolic link".into());
    }
    let mut scan = Scan {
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
impl Bulk {
    pub(super) fn open(&mut self, target: Option<(MediaEntityType, String)>) {
        if !self.open && self.queue.is_empty() && self.worker.is_none() {
            self.target = target;
            self.scan = None;
            self.error.clear();
        }
        self.open = true;
    }
    pub(super) fn show(&mut self, ctx: &egui::Context, app: &Application, status: &mut String) {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let w = self.worker.take().unwrap();
            match w
                .join()
                .unwrap_or_else(|_| Err("Folder scan worker failed".into()))
            {
                Ok(s) => self.scan = Some(s),
                Err(e) => self.error = e,
            }
        }
        if let Some(i) = self.queue.pop() {
            if let Some(scan) = &mut self.scan {
                let entry = &mut scan.entries[i];
                let title = entry
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let mut media = Media::new(title, MediaType::Document);
                media.description = Some(format!(
                    "Imported from reviewed file: {}",
                    entry.path.display()
                ));
                match app.preserve_reviewed_media(
                    media,
                    &entry.path,
                    &entry.hash,
                    self.target.clone(),
                ) {
                    Ok(Some(_)) => {
                        entry.result = "Imported".into();
                        self.imported += 1;
                    }
                    Ok(None) => {
                        entry.result = "Duplicate bytes - skipped".into();
                        self.duplicates += 1;
                    }
                    Err(e) => {
                        entry.result = format!("Failed: {e}");
                        self.failed += 1;
                    }
                }
                entry.selected = false;
                self.processed += 1;
            }
            if self.queue.is_empty() {
                *status = format!(
                    "Folder import: {} preserved, {} duplicate, {} failed.",
                    self.imported, self.duplicates, self.failed
                );
            }
        }
        if self.worker.is_some() || !self.queue.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Reviewed folder import").open(&mut open).default_width(850.0).default_height(620.0).resizable(true).show(ctx,|ui|{
            ui.label("Scan without changing the database. Review files before preserving them. Existing byte-identical originals are not imported again.");
            ui.label(if let Some(target)=&self.target{format!("Explicit association: {}",super::media_library::label(app,target))}else{"No source association; originals will be unlinked until reviewed.".into()});
            let busy=self.worker.is_some()||!self.queue.is_empty();
            ui.add_enabled_ui(!busy,|ui|{
                ui.horizontal(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.folder).hint_text("Full folder path").desired_width(500.0));
                    if ui.button("Scan folder").clicked(){
                        self.scan=None;self.error.clear();
                        let path=PathBuf::from(self.folder.trim());
                        if !path.is_absolute(){self.error="Choose an absolute folder path.".into();}
                        else{match app.list_original_info(){
                            Ok(info)=>{let known=info.into_iter().map(|o|o.sha256).collect();self.worker=Some(std::thread::spawn(move||scan_folder(&path,known)));}
                            Err(e)=>self.error=e.to_string(),
                        }}
                    }
                });
            });
            if self.worker.is_some(){ui.spinner();ui.label("Reading and hashing original files...");}
            if !self.error.is_empty(){ui.colored_label(egui::Color32::RED,&self.error);}
            if self.processed>0||!self.queue.is_empty(){
                ui.label(format!("Processed {} | Remaining {} | Imported {} | Duplicates {} | Failed {}",self.processed,self.queue.len(),self.imported,self.duplicates,self.failed));
                if !self.queue.is_empty()&&ui.button("Stop after current file").clicked(){self.queue.clear();*status="Import stopped; completed files retained.".into();}
            }
            if let Some(scan)=&mut self.scan{
                ui.label(format!("{} reviewed files | {} unsupported, oversized or linked entries skipped | {} read errors",scan.entries.len(),scan.skipped,scan.warnings.len()));
                if scan.limited{ui.label("Scan limit reached (10,000 entries or 2 GiB). Choose a smaller folder to review the rest.");}
                ui.collapsing("Scan errors",|ui|{for warning in &scan.warnings{ui.label(warning);}});
                ui.add_enabled_ui(!busy,|ui|{
                    ui.horizontal(|ui|{
                        if ui.button("Select next bounded batch").clicked(){
                            let mut count=0;let mut size=0;
                            for e in &mut scan.entries{
                                e.selected=false;
                                if e.result.is_empty()&&count<MAX_BATCH_FILES&&size+e.size<=MAX_BATCH_BYTES{e.selected=true;count+=1;size+=e.size;}
                            }
                        }
                        if ui.button("Clear selection").clicked(){for e in &mut scan.entries{e.selected=false;}}
                    });
                    let count=scan.entries.iter().filter(|e|e.selected).count();
                    let size:u64=scan.entries.iter().filter(|e|e.selected).map(|e|e.size).sum();
                    ui.label(format!("Selected {count} files, {:.1} MiB. Limit 128 files / 128 MiB per batch.",size as f64/1048576.0));
                    if ui.add_enabled(count>0&&count<=MAX_BATCH_FILES&&size<=MAX_BATCH_BYTES,egui::Button::new("Preserve selected originals")).clicked(){
                        self.processed=0;self.imported=0;self.duplicates=0;self.failed=0;
                        self.queue=scan.entries.iter().enumerate().filter(|(_,e)|e.selected&&e.result.is_empty()).map(|(i,_)|i).rev().collect();
                    }
                });
                egui::ScrollArea::vertical().max_height(360.0).show_rows(ui,34.0,scan.entries.len(),|ui,range|{
                    for i in range{let e=&mut scan.entries[i];ui.horizontal(|ui|{
                        ui.add_enabled(!busy&&e.result.is_empty(),egui::Checkbox::without_text(&mut e.selected));
                        ui.label(e.path.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(e.path.display().to_string());
                        ui.label(format!("{:.1} KiB",e.size as f64/1024.0));
                        ui.label(&e.result).on_hover_text(&e.hash);
                    });}
                });
            }
        });
        self.open = open || !self.queue.is_empty();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_folder_import_detects_duplicates_changed_bytes_and_failed_links() {
        let dir = std::env::temp_dir().join(format!("kf-bulk-{}", MediaId::new()));
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(dir.clone());
        std::fs::write(dir.join("a.txt"), b"original A").unwrap();
        std::fs::write(dir.join("nested/copy.txt"), b"original A").unwrap();
        std::fs::write(dir.join("b.txt"), b"original B").unwrap();
        std::fs::write(dir.join("ignored.exe"), b"not a document").unwrap();
        let scan = scan_folder(&dir, HashSet::new()).unwrap();
        assert_eq!(scan.entries.len(), 3);
        assert_eq!(scan.skipped, 1);
        assert_eq!(
            scan.entries.iter().filter(|e| e.result.is_empty()).count(),
            2
        );
        let app = Application::open_in_memory().unwrap();
        let source = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let a = scan
            .entries
            .iter()
            .find(|e| e.path.ends_with("a.txt"))
            .unwrap();
        let link = Some((MediaEntityType::Source, source.id.as_str()));
        let created = app
            .preserve_reviewed_media(Media::new("A", MediaType::Document), &a.path, &a.hash, link)
            .unwrap()
            .unwrap();
        assert_eq!(app.list_media_for_source(&source.id).unwrap().len(), 1);
        assert!(app
            .preserve_reviewed_media(
                Media::new("Duplicate", MediaType::Document),
                &a.path,
                &a.hash,
                None
            )
            .unwrap()
            .is_none());
        let b = scan
            .entries
            .iter()
            .find(|e| e.path.ends_with("b.txt"))
            .unwrap();
        let bad = Some((MediaEntityType::Source, SourceId::new().as_str()));
        assert!(app
            .preserve_reviewed_media(
                Media::new("Bad link", MediaType::Document),
                &b.path,
                &b.hash,
                bad
            )
            .is_err());
        std::fs::write(&b.path, b"changed B").unwrap();
        assert!(app
            .preserve_reviewed_media(
                Media::new("Changed", MediaType::Document),
                &b.path,
                &b.hash,
                None
            )
            .is_err());
        assert_eq!(app.list_media().unwrap().len(), 1);
        assert_eq!(app.list_original_info().unwrap().len(), 1);
        assert_eq!(
            app.database().get_original(&created.id).unwrap().bytes,
            b"original A"
        );
        let known = app
            .list_original_info()
            .unwrap()
            .into_iter()
            .map(|o| o.sha256)
            .collect();
        let rescan = scan_folder(&dir, known).unwrap();
        assert_eq!(
            rescan
                .entries
                .iter()
                .filter(|e| e.result.is_empty())
                .count(),
            1
        );
    }
}
