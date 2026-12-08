use super::*;
use kinforge_app::archive_review::{scan_folder, Scan, MAX_BATCH_BYTES, MAX_BATCH_FILES};
use std::{path::PathBuf, thread::JoinHandle};

enum ReviewPreview {
    Image(egui::TextureHandle),
    Text(String),
    Pdf(PdfReview),
}
use std::sync::atomic::{AtomicBool, Ordering};
static ARCHIVE_PDF_BUSY: AtomicBool = AtomicBool::new(false);

/// Permit remains owned by the rendering worker even when its window closes.
/// A detached native rendering operation cannot create an unbounded worker queue.
struct PdfPermit;
impl PdfPermit {
    fn acquire() -> Option<Self> {
        ARCHIVE_PDF_BUSY
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}
impl Drop for PdfPermit {
    fn drop(&mut self) {
        ARCHIVE_PDF_BUSY.store(false, Ordering::Release);
    }
}

struct PdfReview {
    bytes: std::sync::Arc<Vec<u8>>,
    page: u32,
    count: Option<u32>,
    image: Option<egui::TextureHandle>,
    worker: Option<JoinHandle<Result<pdf_preview::Page, String>>>,
    pending: u32,
    error: Option<String>,
}
impl PdfReview {
    fn new(bytes: Vec<u8>) -> Self {
        let mut view = Self {
            bytes: std::sync::Arc::new(bytes),
            page: 0,
            count: None,
            image: None,
            worker: None,
            pending: 0,
            error: None,
        };
        view.request(0);
        view
    }
    fn request(&mut self, index: u32) {
        if self.worker.is_some() {
            return;
        }
        self.pending = index;
        self.error = None;
        let Some(permit) = PdfPermit::acquire() else {
            self.error =
                Some("Another archive page is still rendering. Retry when it finishes.".into());
            return;
        };
        let bytes = self.bytes.clone();
        match std::thread::Builder::new()
            .name("archive-pdf-preview".into())
            .spawn(move || {
                let _permit = permit;
                pdf_preview::render(&bytes, index)
            }) {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let worker = self.worker.take().unwrap();
            match worker
                .join()
                .unwrap_or_else(|_| Err("PDF preview worker failed".into()))
            {
                Ok(rendered) => {
                    self.page = self.pending;
                    self.count = Some(rendered.count);
                    self.image = Some(ctx.load_texture(
                        "archive-pdf-page",
                        rendered.image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.worker.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}

fn matching_entries(scan: &Scan, query: &str, available_only: bool) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    scan.entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            (!available_only || entry.result.is_empty())
                && (query.is_empty()
                    || entry
                        .path
                        .strip_prefix(&scan.root)
                        .unwrap_or(&entry.path)
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&query))
        })
        .map(|(index, _)| index)
        .collect()
}
fn local_catalogs(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut result: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .take(512)
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_file() && !kind.is_symlink())
                && entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".kf-review.json")
        })
        .map(|entry| entry.path())
        .collect();
    result.sort();
    result
}
#[derive(Default)]
pub(super) struct Bulk {
    folder: String,
    pub(super) review_directory: Option<PathBuf>,
    catalogs: Vec<PathBuf>,
    query: String,
    available_only: bool,
    preview: Option<(PathBuf, Result<ReviewPreview, String>)>,
    zoom: f32,
    rotation: u8,
    manifest: String,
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
impl Bulk {
    pub(super) fn blocks_workspace_shortcuts(&self) -> bool {
        self.open || self.worker.is_some() || !self.queue.is_empty()
    }
    pub(super) fn open(&mut self, target: Option<(MediaEntityType, String)>) {
        if !self.open && self.queue.is_empty() && self.worker.is_none() {
            self.target = target;
            self.scan = None;
            self.error.clear();
            self.preview = None;
            self.query.clear();
            self.catalogs = self
                .review_directory
                .as_deref()
                .map(local_catalogs)
                .unwrap_or_default();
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
                let result = scan.import_entry(app, i, self.target.clone());
                let entry = &mut scan.entries[i];
                match result {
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
        let mut request_preview = None;
        egui::Window::new("Reviewed folder import").open(&mut open).default_width(850.0).default_height(620.0).resizable(true).show(ctx,|ui|{
            ui.label("Scan without changing the database. Review files before preserving them. Existing byte-identical originals are not imported again.");
            ui.label(if let Some(target)=&self.target{format!("Explicit association: {}",super::media_library::label(app,target))}else{"No source association; originals will be unlinked until reviewed.".into()});
            let busy=self.worker.is_some()||!self.queue.is_empty();
            ui.add_enabled_ui(!busy,|ui|{
                if !self.catalogs.is_empty(){
                    ui.horizontal_wrapped(|ui|{
                        ui.strong("Saved archival catalogs");
                        for path in &self.catalogs{
                            if ui.button(path.file_stem().unwrap_or_default().to_string_lossy()).clicked(){
                                match Scan::load(path){
                                    Ok(review)=>{self.folder=review.root.display().to_string();self.manifest=path.display().to_string();self.scan=Some(review);self.error.clear();self.preview=None;}
                                    Err(e)=>self.error=e.to_string(),
                                }
                            }
                        }
                    });
                }
            });
            ui.add_enabled_ui(!busy,|ui|{
                ui.horizontal(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.folder).hint_text("Full folder path").desired_width(500.0));
                    if ui.button("Scan folder").clicked(){
                        self.scan=None;self.preview=None;self.error.clear();
                        let path=PathBuf::from(self.folder.trim());
                        if !path.is_absolute(){self.error="Choose an absolute folder path.".into();}
                        else{match app.list_original_info(){
                            Ok(info)=>{let known=info.into_iter().map(|o|o.sha256).collect();self.worker=Some(std::thread::spawn(move||scan_folder(&path,known)));}
                            Err(e)=>self.error=e.to_string(),
                        }}
                    }
                });
            });
            ui.add_enabled_ui(!busy,|ui|{
                ui.horizontal_wrapped(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.manifest).hint_text("Local review manifest .json path").desired_width(500.0));
                    if ui.button("Load review").clicked(){
                        let path=PathBuf::from(self.manifest.trim());
                        match Scan::load(&path){
                            Ok(review)=>{self.folder=review.root.display().to_string();self.scan=Some(review);self.preview=None;self.error.clear();}
                            Err(e)=>self.error=e.to_string(),
                        }
                    }
                    if ui.add_enabled(self.scan.is_some(),egui::Button::new("Save review as new file")).clicked(){
                        let path=PathBuf::from(self.manifest.trim());
                        if !path.is_absolute(){self.error="Choose a new absolute manifest path.".into();}
                        else if let Some(scan)=&self.scan{
                            match scan.save(&path){
                                Ok(())=>{self.error.clear();*status="Private review manifest saved; originals unchanged.".into();}
                                Err(e)=>self.error=e.to_string(),
                            }
                        }
                    }
                });
                ui.label("Review manifests contain private paths and checksums. Source association is the explicit current scope, not inferred from the saved file.");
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
                ui.horizontal_wrapped(|ui|{
                    ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search filenames and archival folders").desired_width(320.0));
                    ui.checkbox(&mut self.available_only,"Import candidates only");
                });
                let matching=matching_entries(scan,&self.query,self.available_only);
                ui.label(format!("{} matching documents",matching.len()));
                ui.add_enabled_ui(!busy,|ui|{
                    ui.horizontal(|ui|{
                        if ui.button("Select next bounded batch").clicked(){
                            let mut count=0;let mut size=0;
                                                        for e in &mut scan.entries{e.selected=false;}
                            for &i in &matching{
                                let e=&mut scan.entries[i];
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
                egui::ScrollArea::vertical().max_height(320.0).show_rows(ui,34.0,matching.len(),|ui,range|{
                    for row in range{
                        let i=matching[row];let e=&mut scan.entries[i];
                        ui.horizontal(|ui|{
                            ui.add_enabled(!busy&&e.result.is_empty(),egui::Checkbox::without_text(&mut e.selected));
                            if ui.small_button("Inspect").clicked(){request_preview=Some(i);}
                            ui.label(format!("{:.1} KiB",e.size as f64/1024.0));
                            if !e.result.is_empty(){ui.label(&e.result).on_hover_text(&e.hash);}
                            ui.add(egui::Label::new(e.path.strip_prefix(&scan.root).unwrap_or(&e.path).to_string_lossy()).truncate()).on_hover_text(e.path.display().to_string());
                        });
                    }
                });
            }
        });
        if let Some(index) = request_preview {
            if let Some(scan) = &self.scan {
                let path = scan.entries[index].path.clone();
                let result=scan.preview_entry(index).map_err(|e|e.to_string()).and_then(|bytes|{
                    if bytes.starts_with(b"\x89PNG\r\n\x1a\n")||bytes.starts_with(b"\xff\xd8\xff"){
                        let decoded=super::media_library::decode_managed_image(&bytes)?;
                        Ok(ReviewPreview::Image(ctx.load_texture("archive-review-original",decoded,egui::TextureOptions::LINEAR)))
                    }else if bytes.starts_with(b"%PDF-"){
                        Ok(ReviewPreview::Pdf(PdfReview::new(bytes)))
                    }else if let Some(text)=super::media_library::text_preview(&bytes){
                        Ok(ReviewPreview::Text(text))
                    }else{
                        Ok(ReviewPreview::Text(format!("Verified original ({} bytes). This format requires preservation and the managed document viewer or external extraction for rendering.",bytes.len())))
                    }
                });
                self.preview = Some((path, result));
                self.zoom = 0.8;
                self.rotation = 0;
            }
        }
        if let Some((path, result)) = &mut self.preview {
            let mut visible = true;
            if let Ok(ReviewPreview::Pdf(pdf)) = result {
                pdf.poll(ctx);
            }
            egui::Window::new("Archival original - read only")
                .open(&mut visible)
                .default_width(900.0)
                .default_height(650.0)
                .resizable(true)
                .show(ctx, |ui| {
                    ui.label(path.display().to_string());
                    ui.horizontal_wrapped(|ui| {
                        ui.add(egui::Slider::new(&mut self.zoom, 0.25..=3.0).text("Zoom"));
                        if ui.button("Rotate left").clicked() {
                            self.rotation = (self.rotation + 3) % 4;
                        }
                        if ui.button("Rotate right").clicked() {
                            self.rotation = (self.rotation + 1) % 4;
                        }
                        if ui.button("Reset view").clicked() {
                            self.rotation = 0;
                            self.zoom = 0.8;
                        }
                    });
                    if let Ok(ReviewPreview::Pdf(pdf)) = result {
                        ui.horizontal_wrapped(|ui| {
                            let idle = pdf.worker.is_none();
                            if ui
                                .add_enabled(
                                    idle && pdf.page > 0,
                                    egui::Button::new("Previous page"),
                                )
                                .clicked()
                            {
                                pdf.request(pdf.page - 1);
                            }
                            ui.label(format!(
                                "Page {} / {}",
                                pdf.page + 1,
                                pdf.count
                                    .map(|n| n.to_string())
                                    .unwrap_or_else(|| "?".into())
                            ));
                            if ui
                                .add_enabled(
                                    idle && pdf.count.is_some_and(|n| pdf.page + 1 < n),
                                    egui::Button::new("Next page"),
                                )
                                .clicked()
                            {
                                pdf.request(pdf.page + 1);
                            }
                            if !idle {
                                ui.spinner();
                                ui.label("Rendering original...");
                            }
                            if let Some(error) = &pdf.error {
                                ui.colored_label(egui::Color32::RED, error);
                                if ui.button("Retry page").clicked() {
                                    pdf.request(pdf.pending);
                                }
                            }
                        });
                    }
                    egui::ScrollArea::both()
                        .id_salt("archive-original-scroll")
                        .max_height((ctx.content_rect().height() - 220.0).max(160.0))
                        .show(ui, |ui| match result {
                            Ok(ReviewPreview::Image(texture)) => {
                                super::media_library::draw_rotated_image(
                                    ui,
                                    texture,
                                    self.zoom,
                                    self.rotation,
                                )
                            }
                            Ok(ReviewPreview::Pdf(pdf)) => {
                                if let Some(texture) = &pdf.image {
                                    super::media_library::draw_rotated_image(
                                        ui,
                                        texture,
                                        self.zoom,
                                        self.rotation,
                                    );
                                }
                            }
                            Ok(ReviewPreview::Text(text)) => {
                                ui.label(text.as_str());
                            }
                            Err(error) => {
                                ui.colored_label(egui::Color32::RED, error);
                            }
                        });
                });
            if !visible {
                self.preview = None;
            }
        }
        self.open = open || !self.queue.is_empty();
        if !self.open {
            self.preview = None;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(test)]
    use std::collections::HashSet;
    #[test]
    fn archive_pdf_permit_stays_exclusive_until_worker_releases_it() {
        let permit = PdfPermit::acquire().unwrap();
        assert!(PdfPermit::acquire().is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _permit = permit;
            rx.recv().unwrap();
        });
        assert!(PdfPermit::acquire().is_none());
        tx.send(()).unwrap();
        worker.join().unwrap();
        assert!(PdfPermit::acquire().is_some());
        #[cfg(target_os = "windows")]
        {
            let bytes = pdf_preview::tests::pdf();
            let mut pdf = PdfReview::new(bytes.clone());
            let ctx = egui::Context::default();
            let wait = |view: &mut PdfReview| {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                while view.worker.is_some() && std::time::Instant::now() < deadline {
                    view.poll(&ctx);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                assert!(view.worker.is_none(), "Render did not finish");
                assert!(view.error.is_none(), "{:?}", view.error);
            };
            wait(&mut pdf);
            assert_eq!(pdf.count, Some(2));
            assert_eq!(pdf.page, 0);
            assert!(pdf.image.is_some());
            pdf.request(1);
            wait(&mut pdf);
            assert_eq!(pdf.page, 1);
            assert_eq!(*pdf.bytes, bytes);
        }
    }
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
        assert_eq!(matching_entries(&scan, "nested", false).len(), 1);
        assert_eq!(matching_entries(&scan, " B.TXT ", false).len(), 1);
        assert_eq!(matching_entries(&scan, "", true).len(), 2);
        let b_index = scan
            .entries
            .iter()
            .position(|e| e.path.ends_with("b.txt"))
            .unwrap();
        assert_eq!(scan.preview_entry(b_index).unwrap(), b"original B");
        assert!(app.list_original_info().unwrap().is_empty());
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
        assert!(scan.preview_entry(b_index).is_err());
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
