//! Desktop media workspace. Originals are never launched automatically.
use super::*;
use std::path::Path;
use std::sync::Arc;

type Target = (MediaEntityType, String);
#[derive(Default)]
pub(super) struct Library {
    search: String,
    #[cfg(feature = "native-qa")]
    qa_full_width: bool,
    comparison: Option<DocumentComparison>,
    detail: Option<Result<ScanDetail, String>>,
    bulk: bulk_media::Bulk,
    selected: Option<MediaId>,
    filter: Option<Target>,
    editor: Option<Editor>,
    attachment: Option<Attachment>,
    deletion: Option<Deletion>,
    detach: Option<MediaLink>,
    preserve: Option<(Media, String)>,
    extract: Option<(MediaId, String)>,
    preview: Option<(MediaId, Option<Result<Preview, String>>)>,
    pdf_job: Option<PdfJob>,
    requested_claim: Option<EvidenceClaim>,
    requested_new_claim: Option<EvidenceClaim>,
    new_assertion: Option<NewAssertion>,
    #[cfg(test)]
    rendered_rows: usize,
    #[cfg(test)]
    matching_rows: usize,
}
fn rotated_uv(turns: u8) -> [egui::Pos2; 4] {
    let original = [
        egui::pos2(0., 0.),
        egui::pos2(1., 0.),
        egui::pos2(1., 1.),
        egui::pos2(0., 1.),
    ];
    std::array::from_fn(|i| original[(i + 4 - (turns as usize % 4)) % 4])
}

pub(super) fn draw_rotated_image(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    zoom: f32,
    turns: u8,
) {
    let size = texture.size_vec2() * zoom;
    let size = if turns % 2 == 1 {
        egui::vec2(size.y, size.x)
    } else {
        size
    };
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let positions = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    let uv = rotated_uv(turns);
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for i in 0..4 {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: positions[i],
            uv: uv[i],
            color: egui::Color32::WHITE,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    ui.painter().add(egui::Shape::mesh(mesh));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageFit {
    Manual,
    Width,
    Page,
}
fn fitted_zoom(
    size: egui::Vec2,
    rotation: u8,
    viewport: egui::Vec2,
    mode: PageFit,
    manual: f32,
) -> f32 {
    let size = if rotation % 2 == 1 {
        egui::vec2(size.y, size.x)
    } else {
        size
    };
    let width = viewport.x.max(1.) / size.x.max(1.);
    let height = viewport.y.max(1.) / size.y.max(1.);
    match mode {
        PageFit::Manual => manual,
        PageFit::Width => width,
        PageFit::Page => width.min(height),
    }
    .clamp(0.01, 8.)
}
struct Preview {
    fit: PageFit,
    show_research: bool,
    text: String,
    image: Option<egui::TextureHandle>,
    research: Vec<ResearchSection>,
    zoom: f32,
    rotation: u8,
    pdf: Option<PdfState>,
}
type PdfJob = (
    MediaId,
    u32,
    std::thread::JoinHandle<Result<pdf_preview::Page, String>>,
);
struct PdfState {
    bytes: Arc<Vec<u8>>,
    index: u32,
    count: Option<u32>,
    requested: Option<u32>,
    error: Option<String>,
}
pub(super) fn decode_png(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    decode_image(bytes, image::ImageFormat::Png)
}
pub(super) fn decode_managed_image(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        decode_image(bytes, image::ImageFormat::Jpeg)
    } else {
        Err("Unsupported image format; extract verified original".into())
    }
}
const MAX_SCAN_SIDE: u32 = 8192;
const MAX_SCAN_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_SCAN_PREVIEW_SIDE: u32 = 4096;
fn scan_dimensions_allowed(w: u32, h: u32) -> bool {
    w > 0
        && h > 0
        && w <= MAX_SCAN_SIDE
        && h <= MAX_SCAN_SIDE
        && u64::from(w) * u64::from(h) <= MAX_SCAN_PIXELS
}
fn decode_scan(bytes: &[u8], format: image::ImageFormat) -> Result<image::DynamicImage, String> {
    // Check dimensions before allocation, including formats whose decoders
    // treat allocation limits as non-strict. Large archival scans remain bounded.
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    if !scan_dimensions_allowed(w, h) {
        return Err(format!(
            "Scan {w} x {h} exceeds bounded preview size; extract the verified original."
        ));
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SCAN_SIDE);
    limits.max_image_height = Some(MAX_SCAN_SIDE);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}
fn decode_image(bytes: &[u8], format: image::ImageFormat) -> Result<egui::ColorImage, String> {
    let decoded = decode_scan(bytes, format)?;
    let decoded =
        if decoded.width() > MAX_SCAN_PREVIEW_SIDE || decoded.height() > MAX_SCAN_PREVIEW_SIDE {
            decoded.thumbnail(MAX_SCAN_PREVIEW_SIDE, MAX_SCAN_PREVIEW_SIDE)
        } else {
            decoded
        }
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        size,
        decoded.as_raw(),
    ))
}

const DETAIL_SIDE: u32 = 1024;
fn detail_origin(center: u32, length: u32) -> u32 {
    center
        .saturating_sub(DETAIL_SIDE / 2)
        .min(length.saturating_sub(DETAIL_SIDE))
}
fn detail_region(image: &image::DynamicImage, x: u32, y: u32) -> image::RgbaImage {
    let x = x.min(image.width().saturating_sub(DETAIL_SIDE));
    let y = y.min(image.height().saturating_sub(DETAIL_SIDE));
    image
        .crop_imm(
            x,
            y,
            DETAIL_SIDE.min(image.width()),
            DETAIL_SIDE.min(image.height()),
        )
        .to_rgba8()
}
struct ScanDetail {
    filename: String,
    image: image::DynamicImage,
    overview: egui::TextureHandle,
    tile: egui::TextureHandle,
    origin: [u32; 2],
    loaded: [u32; 2],
    zoom: f32,
    rotation: u8,
}
fn rgba_texture(ctx: &egui::Context, name: &str, img: &image::RgbaImage) -> egui::TextureHandle {
    ctx.load_texture(
        name,
        egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        ),
        egui::TextureOptions::LINEAR,
    )
}
impl ScanDetail {
    fn load(app: &Application, id: &MediaId, ctx: &egui::Context) -> Result<Self, String> {
        let original = app.database().get_original(id).map_err(|e| e.to_string())?;
        let bytes = &original.bytes;
        let format = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            image::ImageFormat::Png
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            image::ImageFormat::Jpeg
        } else {
            return Err("Original-pixel detail supports preserved PNG/JPEG scans.".into());
        };
        let image = decode_scan(bytes, format)?;
        let origin = [
            detail_origin(image.width() / 2, image.width()),
            detail_origin(image.height() / 2, image.height()),
        ];
        let overview = rgba_texture(
            ctx,
            "scan-detail-overview",
            &image.thumbnail(360, 360).to_rgba8(),
        );
        let tile = rgba_texture(
            ctx,
            "scan-detail-native",
            &detail_region(&image, origin[0], origin[1]),
        );
        Ok(Self {
            filename: original.filename,
            image,
            overview,
            tile,
            origin,
            loaded: origin,
            zoom: 1.,
            rotation: 0,
        })
    }
    fn show(&mut self, ui: &mut egui::Ui) {
        let (w, h) = (self.image.width(), self.image.height());
        ui.strong(&self.filename);
        ui.small(format!(
            "Original scan: {w} x {h} pixels. Read-only native-pixel region; overview is reduced."
        ));
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::Slider::new(&mut self.zoom, 0.25..=4.)
                    .logarithmic(true)
                    .text("Display zoom"),
            );
            if ui.button("100%").clicked() {
                self.zoom = 1.;
            }
            if ui.button("Rotate region").clicked() {
                self.rotation = (self.rotation + 1) % 4;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Region X");
            ui.add(
                egui::DragValue::new(&mut self.origin[0])
                    .range(0..=w.saturating_sub(DETAIL_SIDE))
                    .speed(16),
            );
            ui.label("Y");
            ui.add(
                egui::DragValue::new(&mut self.origin[1])
                    .range(0..=h.saturating_sub(DETAIL_SIDE))
                    .speed(16),
            );
            if ui.button("Center").clicked() {
                self.origin = [detail_origin(w / 2, w), detail_origin(h / 2, h)];
            }
        });
        let height = (ui.ctx().content_rect().height() - 210.).clamp(120., 750.);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(180.);
                ui.small("Select or drag on the page");
                let size = self.overview.size_vec2();
                let size = size * (176. / size.x.max(size.y));
                let r = ui.add(
                    egui::Image::new((self.overview.id(), size))
                        .sense(egui::Sense::click_and_drag()),
                );
                if let Some(p) = r
                    .interact_pointer_pos()
                    .filter(|_| r.clicked() || r.dragged())
                {
                    let d = p - r.rect.min;
                    let uv = egui::vec2(d.x / r.rect.width(), d.y / r.rect.height());
                    self.origin = [
                        detail_origin((uv.x.clamp(0., 1.) * w as f32) as u32, w),
                        detail_origin((uv.y.clamp(0., 1.) * h as f32) as u32, h),
                    ];
                }
                let pos = |x: u32, y: u32| {
                    r.rect.min
                        + egui::vec2(
                            x as f32 / w as f32 * r.rect.width(),
                            y as f32 / h as f32 * r.rect.height(),
                        )
                };
                let region = egui::Rect::from_min_max(
                    pos(self.origin[0], self.origin[1]),
                    pos(
                        self.origin[0] + DETAIL_SIDE.min(w),
                        self.origin[1] + DETAIL_SIDE.min(h),
                    ),
                );
                ui.painter().rect_stroke(
                    region,
                    0.,
                    egui::Stroke::new(2_f32, egui::Color32::GOLD),
                    egui::StrokeKind::Inside,
                );
                ui.small(format!(
                    "Region: {} x {} pixels",
                    DETAIL_SIDE.min(w),
                    DETAIL_SIDE.min(h)
                ));
            });
            ui.separator();
            ui.vertical(|ui| {
                if self.loaded != self.origin {
                    let region = detail_region(&self.image, self.origin[0], self.origin[1]);
                    self.tile = rgba_texture(ui.ctx(), "scan-detail-native", &region);
                    self.loaded = self.origin;
                }
                ui.small(format!(
                    "{:.0}% of original pixels; scroll to inspect region",
                    self.zoom * 100.
                ));
                egui::ScrollArea::both()
                    .id_salt("native-scan-region")
                    .max_height(height)
                    .show(ui, |ui| {
                        draw_rotated_image(ui, &self.tile, self.zoom, self.rotation);
                    });
            });
        });
    }
}

struct NewAssertion {
    media: MediaId,
    source: SourceId,
    person: Option<PersonId>,
    query: String,
}
enum ResearchSection {
    Source(Source),
    Text(String),
    Claim(EvidenceClaim),
}

/// Construct an unsaved assertion only from an explicitly linked source and
/// an explicitly selected existing person. No source wording, conclusion,
/// locator or identity is inferred from the image or its filename.
fn draft_for_linked_source(
    app: &Application,
    media: &MediaId,
    source: &SourceId,
    person: &PersonId,
) -> kinforge_core::KinforgeResult<EvidenceClaim> {
    app.get_media(media)?;
    app.get_person(person)?;
    if !linked_research(app, media)?
        .iter()
        .any(|section| matches!(section,ResearchSection::Source(record) if &record.id==source))
    {
        return Err(kinforge_core::KinforgeError::Validation(
            "This document is no longer linked to that source. Refresh its research context."
                .into(),
        ));
    }
    Ok(EvidenceClaim::new(person.clone(), source.clone()))
}
pub(super) fn text_preview(bytes: &[u8]) -> Option<String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let n = bytes.len().min(65536);
    let text = match std::str::from_utf8(&bytes[..n]) {
        Ok(text) => text,
        Err(e) if n < bytes.len() && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }
    Some(format!(
        "\n{text}{}",
        if n < bytes.len() {
            "\n[Preview truncated; extract full original.]"
        } else {
            ""
        }
    ))
}

fn linked_research(
    app: &Application,
    id: &MediaId,
) -> kinforge_core::KinforgeResult<Vec<ResearchSection>> {
    use std::collections::HashSet;
    let db = app.database();
    db.atomic(|| {
        let mut sources = HashSet::new();
        for link in app.list_media_links_for_media(id)? {
            match link.entity_type {
                MediaEntityType::Source => {
                    if let Ok(s) = SourceId::from_str(&link.entity_id) {
                        sources.insert(s);
                    }
                }
                MediaEntityType::Event => {
                    if let Ok(event) = EventId::from_str(&link.entity_id) {
                        for c in app.list_citations_for_event(&event)? {
                            sources.insert(c.source_id);
                        }
                    }
                }
                MediaEntityType::Person => {}
            }
        }
        let claims = app.list_claims()?;
        let mut sections = Vec::new();
        let mut sources: Vec<_> = sources.into_iter().collect();
        sources.sort_by_cached_key(SourceId::as_str);
        for id in sources {
            let s = app.get_source(&id)?;
            sections.push(ResearchSection::Source(s));
            for c in app.list_citations_for_source(&id)? {
                sections.push(ResearchSection::Text(format!(
                    "Citation: {}\nConfidence: {}\n{}",
                    c.page.as_deref().unwrap_or("No locator"),
                    c.confidence,
                    c.notes.as_deref().unwrap_or("")
                )));
            }
            for c in claims.iter().filter(|c| c.source_id == id) {
                sections.push(ResearchSection::Claim(c.clone()));
            }
        }
        Ok(sections)
    })
}

struct Editor {
    original: Option<Media>,
    draft: Media,
    copy_original: bool,
    file: String,
    target: Option<Target>,
}
struct Attachment {
    media: MediaId,
    kind: MediaEntityType,
    id: String,
    search: String,
}
struct Deletion {
    media: Media,
    links: Vec<MediaLink>,
    original: bool,
    confirmed: bool,
}

pub(super) fn label(app: &Application, target: &Target) -> String {
    let (kind, id) = target;
    let name = match kind {
        MediaEntityType::Person => PersonId::from_str(id)
            .ok()
            .and_then(|id| app.get_person(&id).ok())
            .map(|p| p.display_name()),
        MediaEntityType::Source => SourceId::from_str(id)
            .ok()
            .and_then(|id| app.get_source(&id).ok())
            .map(|s| s.title),
        MediaEntityType::Event => EventId::from_str(id)
            .ok()
            .and_then(|id| app.get_event(&id).ok())
            .map(|e| {
                let person = app
                    .get_person(&e.person_id)
                    .map(|p| p.display_name())
                    .unwrap_or_else(|_| e.person_id.to_string());
                format!(
                    "{person} — {} {}",
                    e.event_type,
                    e.date.map(|d| d.to_string()).unwrap_or_default()
                )
            }),
    };
    format!(
        "{kind}: {} [{}]",
        name.unwrap_or_else(|| "Missing or unreadable record".into()),
        id
    )
}
fn candidates(
    app: &Application,
    kind: &MediaEntityType,
) -> kinforge_core::KinforgeResult<Vec<Target>> {
    Ok(match kind {
        MediaEntityType::Person => app
            .list_people()?
            .into_iter()
            .map(|p| (kind.clone(), p.id.as_str()))
            .collect(),
        MediaEntityType::Source => app
            .list_sources()?
            .into_iter()
            .map(|s| (kind.clone(), s.id.as_str()))
            .collect(),
        MediaEntityType::Event => {
            let mut targets = Vec::new();
            for p in app.list_people()? {
                for e in app.list_events_for_person(&p.id)? {
                    targets.push((kind.clone(), e.id.as_str()));
                }
            }
            targets
        }
    })
}
fn error(ui: &mut egui::Ui, msg: impl ToString) {
    ui.colored_label(egui::Color32::RED, msg.to_string());
}
fn path_field(ui: &mut egui::Ui, title: &str, path: &mut String) {
    ui.label(title);
    ui.text_edit_singleline(path);
    ui.label("Paste a full file path, or drop one file onto this window.");
    let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
    if dropped.len() == 1 {
        if let Some(p) = &dropped[0].path {
            // Dropped files are never opened until the user explicitly saves.
            *path = p.display().to_string();
        }
    }
}
/// Independent, explicitly selected, verified-original previews.
struct DocumentComparison {
    layout: ComparisonLayout,
    left: ComparisonPane,
    right: ComparisonPane,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ComparisonLayout {
    Split,
    Left,
    Right,
}
struct ComparisonPane {
    detail_requested: bool,
    fit: PageFit,
    source: SourceId,
    selected: Option<MediaId>,
    preview: Option<Result<ComparisonPreview, String>>,
    zoom: f32,
    rotation: u8,
}
struct ComparisonPreview {
    header: String,
    image: Option<egui::TextureHandle>,
    text: String,
    pdf: Option<Arc<Vec<u8>>>,
    page: u32,
    count: Option<u32>,
    job: Option<std::thread::JoinHandle<Result<pdf_preview::Page, String>>>,
    error: Option<String>,
}
fn comparison_size_allowed(size: u64) -> bool {
    size <= 32 * 1024 * 1024
}
impl ComparisonPane {
    fn new(source: SourceId) -> Self {
        Self {
            detail_requested: false,
            fit: PageFit::Page,
            source,
            selected: None,
            preview: None,
            zoom: 1.,
            rotation: 0,
        }
    }
    fn load(
        app: &Application,
        ctx: &egui::Context,
        id: &MediaId,
        source: &SourceId,
    ) -> Result<ComparisonPreview, String> {
        if !app
            .list_media_for_source(source)
            .map_err(|e| e.to_string())?
            .iter()
            .any(|m| &m.id == id)
        {
            return Err("Original is not linked to this source.".into());
        }
        let info = app
            .list_original_info()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|i| &i.media_id == id)
            .ok_or("No preserved original for this attachment")?;
        if !comparison_size_allowed(info.size_bytes) {
            return Err(
                "Original exceeds bounded comparison preview; use verified extraction.".into(),
            );
        }
        let original = app.database().get_original(id).map_err(|e| e.to_string())?;
        if !comparison_size_allowed(original.bytes.len() as u64) || original.sha256 != info.sha256 {
            return Err("Original changed during selection; select it again.".into());
        }
        let mut p = ComparisonPreview {
            header: format!(
                "{} | {} bytes\nSHA-256: {}",
                original.filename,
                original.bytes.len(),
                original.sha256
            ),
            image: None,
            text: String::new(),
            pdf: None,
            page: 0,
            count: None,
            job: None,
            error: None,
        };
        if original.bytes.starts_with(b"%PDF-") {
            p.pdf = Some(Arc::new(original.bytes));
            p.request_page(0);
        } else if original.bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || original.bytes.starts_with(b"\xff\xd8\xff")
        {
            p.image = Some(ctx.load_texture(
                format!("comparison-{id}"),
                decode_managed_image(&original.bytes)?,
                egui::TextureOptions::LINEAR,
            ));
        } else {
            p.text = text_preview(&original.bytes).unwrap_or_else(|| {
                "Verified original; this format requires extraction or an external viewer.".into()
            });
        }
        Ok(p)
    }
    fn show(&mut self, ui: &mut egui::Ui, app: &Application, side: &str) {
        ui.push_id(side, |ui| {
            ui.heading(side);
            let title = app.list_sources().ok().and_then(|v| v.into_iter().find(|s| s.id == self.source)).map(|s| s.title).unwrap_or_else(|| "Source unavailable".into());
            ui.add(egui::Label::new(title).wrap());
            let media = match app.list_media_for_source(&self.source) { Ok(v) => v, Err(e) => {ui.label(e.to_string());return;} };
            let originals = match app.list_original_info() { Ok(v) => v, Err(e) => {ui.label(e.to_string());return;} };
            let candidates: Vec<_> = media.iter().filter(|m| originals.iter().any(|o| o.media_id == m.id)).collect();
            if self.selected.as_ref().is_some_and(|id| !candidates.iter().any(|m| &m.id == id)) {
                self.selected = None; self.preview = None;
            }
            let mut selected = self.selected.clone();
            egui::ComboBox::from_id_salt("original").width(ui.available_width().min(420.))
                .selected_text(candidates.iter().find(|m| Some(&m.id) == selected.as_ref()).map(|m| m.title.as_str()).unwrap_or("Select a preserved original"))
                .show_ui(ui, |ui| {
                    for m in &candidates { ui.selectable_value(&mut selected, Some(m.id.clone()), &m.title); }
                });
            if candidates.is_empty() {ui.label("No preserved originals linked to this source. External references are not opened automatically.");return;}
            if selected != self.selected {
                self.selected = selected;
                self.preview = None; self.zoom = 1.; self.rotation = 0; self.fit=PageFit::Page;
            }
            if let Some(id) = self.selected.as_ref() {
                if self.preview.is_none() || ui.button("Reload verified original").clicked() {
                    self.preview = Some(Self::load(app, ui.ctx(), id, &self.source));
                }
            }
            match &mut self.preview {
                None => {ui.label("Choose an original independently in each pane.");}
                Some(Err(e)) => {ui.colored_label(egui::Color32::LIGHT_RED, e.as_str());}
                Some(Ok(p)) => {
                    ui.collapsing("Verified original metadata",|ui|{ui.add(egui::Label::new(&p.header).wrap());});
                    p.poll(ui.ctx());
                    if p.pdf.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            let ready = p.job.is_none();
                            if ui.add_enabled(ready && p.page>0,egui::Button::new("Previous")).clicked(){p.request_page(p.page-1);}
                            ui.label(format!("Page {} / {}",p.page+1,p.count.map(|n|n.to_string()).unwrap_or_else(|| "?".into())));
                            if ui.add_enabled(ready && p.count.is_some_and(|n|p.page+1<n),egui::Button::new("Next")).clicked(){p.request_page(p.page+1);}
                            if ui.add_enabled(ready && p.error.is_some(),egui::Button::new("Retry page")).clicked(){p.request_page(p.page);}
                        });
                    }
                    if p.job.is_some() {ui.spinner();}
                    if let Some(e) = &p.error {ui.colored_label(egui::Color32::LIGHT_RED,e);}
                    if let Some(t) = &p.image {
                        if p.pdf.is_none()&&ui.button("Original-pixel detail").clicked(){self.detail_requested=true;}
                        let fit_width = (ui.available_width()-18.).max(1.);
                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.fit,PageFit::Page,"Fit page");
                            ui.selectable_value(&mut self.fit,PageFit::Width,"Fit width");
                            if ui.add(egui::Slider::new(&mut self.zoom,0.05..=8.).logarithmic(true).text("Zoom")).changed(){self.fit=PageFit::Manual;}
                            if ui.button("Rotate").clicked(){self.rotation=(self.rotation+1)%4;}
                        });
                        let height=(ui.ctx().content_rect().height()-230.).clamp(120.,800.);
                        let zoom=fitted_zoom(t.size_vec2(),self.rotation,egui::vec2(fit_width,height-12.),self.fit,self.zoom);
                        ui.small(format!("Display scale: {:.0}%",zoom*100.));
                        egui::Frame::new().fill(egui::Color32::from_rgb(12,20,28)).inner_margin(6.).corner_radius(6.).show(ui,|ui|{
                            ui.set_min_width(fit_width);
                            egui::ScrollArea::both().id_salt("image").max_height(height).show(ui,|ui|{
                                let w=if self.rotation%2==1{t.size_vec2().y}else{t.size_vec2().x}*zoom;
                                ui.horizontal(|ui|{ui.add_space(((fit_width-w)*0.5).max(0.));draw_rotated_image(ui,t,zoom,self.rotation);});
                            });
                        });
                    } else if !p.text.is_empty() {
                        egui::ScrollArea::vertical().id_salt("text").max_height(420.).show(ui, |ui| {ui.add(egui::Label::new(&p.text).wrap());});
                    }
                }
            }
        });
    }
}
static COMPARISON_PDF_WORKERS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
struct ComparisonPdfPermit;
impl Drop for ComparisonPdfPermit {
    fn drop(&mut self) {
        COMPARISON_PDF_WORKERS.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}
impl ComparisonPreview {
    fn request_page(&mut self, page: u32) {
        if self.job.is_some() {
            return;
        }
        if let Some(bytes) = self.pdf.clone() {
            use std::sync::atomic::Ordering;
            if COMPARISON_PDF_WORKERS
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < 2).then_some(n + 1)
                })
                .is_err()
            {
                self.error =
                    Some("Comparison PDF workers busy. Retry when a preview finishes.".into());
                return;
            }
            let permit = ComparisonPdfPermit;
            self.page = page;
            self.image = None;
            self.error = None;
            self.job = Some(std::thread::spawn(move || {
                let _permit = permit;
                pdf_preview::render(&bytes, page)
            }));
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            let result = self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("PDF preview worker failed".into()));
            match result {
                Ok(p) => {
                    self.count = Some(p.count);
                    self.image = Some(ctx.load_texture(
                        "comparison-pdf",
                        p.image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}
impl Library {
    pub(super) fn blocks_workspace_shortcuts(&self) -> bool {
        self.editor.is_some()
            || self.attachment.is_some()
            || self.deletion.is_some()
            || self.detach.is_some()
            || self.preserve.is_some()
            || self.extract.is_some()
            || self.new_assertion.is_some()
            || self.bulk.blocks_workspace_shortcuts()
    }
    pub(super) fn compare_originals(&mut self, left: SourceId, right: SourceId) {
        self.comparison = Some(DocumentComparison {
            layout: ComparisonLayout::Split,
            left: ComparisonPane::new(left),
            right: ComparisonPane::new(right),
        });
    }
    pub(super) fn take_requested_claim(&mut self) -> Option<EvidenceClaim> {
        self.requested_claim.take()
    }
    pub(super) fn take_requested_new_claim(&mut self) -> Option<EvidenceClaim> {
        self.requested_new_claim.take()
    }
    pub(super) fn refresh_research(&mut self, app: &Application) {
        if let Some((id, Some(Ok(preview)))) = &mut self.preview {
            preview.research = linked_research(app, id).unwrap_or_else(|e| {
                vec![ResearchSection::Text(format!(
                    "Cannot read linked research: {e}"
                ))]
            });
        }
    }
    pub(super) fn review_directory(&mut self, directory: PathBuf) {
        self.bulk.review_directory = Some(directory);
    }
    pub(super) fn scope(&mut self, kind: MediaEntityType, id: String) {
        self.filter = Some((kind, id));
        self.selected = None;
        self.search.clear();
    }
    fn new_editor(&mut self, copy_original: bool) {
        self.editor = Some(Editor {
            original: None,
            draft: Media::new("", MediaType::Document),
            copy_original,
            file: String::new(),
            target: self.filter.clone(),
        });
    }
    #[cfg(feature = "native-qa")]
    pub(super) fn qa_preview(&mut self, app: &Application, full_width: bool) {
        self.preview = None;
        if let Ok(records) = app.list_original_info() {
            if let Some(info) = records.iter().find(|o| {
                let n = o.filename.to_lowercase();
                n.ends_with(".jpg") || n.ends_with(".jpeg") || n.ends_with(".png")
            }) {
                self.selected = Some(info.media_id.clone());
                self.preview = Some((info.media_id.clone(), None));
                self.qa_full_width = full_width;
            }
        }
    }
    #[cfg(feature = "native-qa")]
    pub(super) fn qa_compare(&mut self, app: &Application, full: bool) {
        let Ok(infos) = app.list_original_info() else {
            return;
        };
        let Ok(sources) = app.list_sources() else {
            return;
        };
        let mut pair = Vec::new();
        for source in sources {
            if let Ok(media) = app.list_media_for_source(&source.id) {
                if let Some(m) = media.iter().find(|m| {
                    infos.iter().any(|o| {
                        o.media_id == m.id
                            && [".jpg", ".jpeg", ".png"]
                                .iter()
                                .any(|ext| o.filename.to_lowercase().ends_with(ext))
                    }) && !pair.iter().any(|(_, id)| id == &m.id)
                }) {
                    pair.push((source.id, m.id.clone()));
                    if pair.len() == 2 {
                        break;
                    }
                }
            }
        }
        if pair.len() == 2 {
            self.compare_originals(pair[0].0.clone(), pair[1].0.clone());
            if let Some(c) = self.comparison.as_mut() {
                c.left.selected = Some(pair[0].1.clone());
                c.right.selected = Some(pair[1].1.clone());
                c.layout = if full {
                    ComparisonLayout::Left
                } else {
                    ComparisonLayout::Split
                };
            }
        }
    }
    #[cfg(feature = "native-qa")]
    pub(super) fn qa_detail(&mut self, app: &Application, ctx: &egui::Context) {
        if let Ok(records) = app.list_original_info() {
            if let Some(info) = records
                .iter()
                .find(|o| o.filename.starts_with("1900_NJ_Essex"))
            {
                self.detail = Some(ScanDetail::load(app, &info.media_id, ctx));
            }
        }
    }
    #[cfg(feature = "native-qa")]
    pub(super) fn qa_detail_ready(&self) -> bool {
        matches!(&self.detail,Some(Ok(view)) if view.image.width()>4096&&view.tile.size()==[1024,1024])
    }
    #[cfg(feature = "native-qa")]
    pub(super) fn qa_close_preview(&mut self) {
        self.detail = None;
        self.comparison = None;
        self.preview = None;
        self.qa_full_width = false;
    }
    pub(super) fn show(
        &mut self,
        root: &mut egui::Ui,
        app: Option<&Application>,
        status: &mut String,
    ) {
        let Some(app) = app else {
            return;
        };
        let records = match &self.filter {
            Some((MediaEntityType::Person, id)) => PersonId::from_str(id)
                .map_err(|e| kinforge_core::KinforgeError::Validation(e.to_string()))
                .and_then(|id| app.list_media_for_person(&id)),
            Some((MediaEntityType::Event, id)) => EventId::from_str(id)
                .map_err(|e| kinforge_core::KinforgeError::Validation(e.to_string()))
                .and_then(|id| app.list_media_for_event(&id)),
            Some((MediaEntityType::Source, id)) => SourceId::from_str(id)
                .map_err(|e| kinforge_core::KinforgeError::Validation(e.to_string()))
                .and_then(|id| app.list_media_for_source(&id)),
            None => app.list_media(),
        };
        let records = match records {
            Ok(v) => v,
            Err(e) => {
                *status = e.to_string();
                return;
            }
        };
        let originals = match app.list_original_info() {
            Ok(v) => v,
            Err(e) => {
                *status = e.to_string();
                return;
            }
        };
        // Metadata only. Index once per frame rather than scanning all originals for each row.
        let originals: std::collections::HashMap<_, _> = originals
            .into_iter()
            .map(|o| (o.media_id.clone(), o))
            .collect();
        egui::Panel::left("media_list")
            .resizable(true)
            .default_size(310.0)
            .show_inside(root, |ui| {
                ui.heading("Media library");
                if let Some(target) = &self.filter {
                    ui.label(label(app, target));
                    if ui.button("Show all media").clicked() {
                        self.filter = None;
                        self.selected = None;
                    }
                }
                ui.label("Search title, description, date or filename");
                let search_changed = ui.text_edit_singleline(&mut self.search).changed();
                if ui.button("Reviewed folder import").clicked() {
                    self.bulk.open(self.filter.clone());
                }
                if ui.button("Preserve original").clicked() && self.editor.is_none() {
                    self.new_editor(true);
                }
                if ui.button("Add reference").clicked() && self.editor.is_none() {
                    self.new_editor(false);
                }
                ui.separator();
                let query = self.search.to_lowercase();
                let matching: Vec<_> = records
                    .iter()
                    .filter(|m| {
                        if query.is_empty() {
                            return true;
                        }
                        let original = originals.get(&m.id);
                        let hay = format!(
                            "{} {} {} {} {} {}",
                            m.title,
                            m.description.as_deref().unwrap_or(""),
                            m.date.as_deref().unwrap_or(""),
                            m.path.as_deref().unwrap_or(""),
                            m.url.as_deref().unwrap_or(""),
                            original.map(|o| o.filename.as_str()).unwrap_or("")
                        )
                        .to_lowercase();
                        hay.contains(&query)
                    })
                    .collect();
                ui.label(format!("{} of {} records", matching.len(), records.len()));
                let mut scroll = egui::ScrollArea::vertical();
                if search_changed {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                let row_height = ui.spacing().interact_size.y.max(
                    ui.text_style_height(&egui::TextStyle::Button)
                        + 2.0 * ui.spacing().button_padding.y,
                );
                #[cfg(test)]
                {
                    self.matching_rows = matching.len();
                    self.rendered_rows = 0;
                }
                scroll.show_rows(ui, row_height, matching.len(), |ui, range| {
                    #[cfg(test)]
                    {
                        self.rendered_rows = range.len();
                    }
                    for index in range {
                        let m = matching[index];
                        let title = format!(
                            "{} · {}",
                            m.title,
                            if originals.contains_key(&m.id) {
                                "Original"
                            } else {
                                "Reference"
                            }
                        );
                        ui.push_id(m.id.to_string(), |ui| {
                            let response = ui
                                .add_sized(
                                    [ui.available_width(), row_height],
                                    egui::Button::new(title.clone())
                                        .selected(self.selected.as_ref() == Some(&m.id))
                                        .truncate(),
                                )
                                .on_hover_text(title);
                            #[cfg(test)]
                            ACTION_RECTS.with(|r| {
                                r.borrow_mut()
                                    .insert(format!("media-row-{}", m.id), response.rect);
                            });
                            if response.clicked() {
                                self.selected = Some(m.id.clone());
                            }
                        });
                    }
                });
            });
        egui::CentralPanel::default().show_inside(root,|ui|{
            egui::ScrollArea::vertical().show(ui,|ui|{
                let Some(id)=self.selected.clone() else{ui.heading("Documents and photographs");ui.label("Preserve an original or add a reference, then attach it to any person, event or source.");return;};
                let m=match app.get_media(&id){Ok(m)=>m,Err(e)=>{error(ui,e);return;}};
                let links=match app.list_media_links_for_media(&id){Ok(v)=>v,Err(e)=>{error(ui,e);return;}};
                let original=originals.get(&id);
                ui.heading(&m.title);
                ui.label(format!("{} · {}",m.media_type,m.date.as_deref().unwrap_or("Date not recorded")));
                if let Some(desc)=&m.description{ui.label(desc);}
                if let Some(path)=&m.path{ui.label(format!("External path: {path}"));}
                if let Some(url)=&m.url{ui.label(format!("External URL: {url}"));}
                ui.horizontal(|ui|{
                    if ui.button("Edit metadata").clicked()&&self.editor.is_none(){self.editor=Some(Editor{original:Some(m.clone()),draft:m.clone(),copy_original:false,file:String::new(),target:None});}
                    if ui.button("Delete media").clicked()&&self.deletion.is_none(){self.deletion=Some(Deletion{media:m.clone(),links:links.clone(),original:original.is_some(),confirmed:false});}
                });
                ui.separator();ui.heading("Original file");
                if let Some(info)=original{
                    ui.label(format!("{} · {} bytes",info.filename,info.size_bytes));ui.label(format!("SHA-256: {}",info.sha256));
                    ui.horizontal(|ui|{
                        if ui.button("Verify original").clicked(){*status=match app.verify_original(&id){Ok(())=>"Original checksum verified.".into(),Err(e)=>e.to_string()};}
                        if ui.button("Extract verified original").clicked()&&self.extract.is_none(){self.extract=Some((id.clone(),String::new()));}
                        if ui.button("Inspect original").clicked(){self.preview=Some((id.clone(),None));}
                    });
                }else{
                    ui.label("Reference only — original bytes are not stored in Kinforge.");
                    if ui.button("Preserve file for this record").clicked()&&self.preserve.is_none(){self.preserve=Some((m.clone(),String::new()));}
                }
                ui.separator();ui.heading("Attachments");
                if ui.button("Attach to record").clicked()&&self.attachment.is_none(){
                    self.attachment=Some(Attachment{media:id.clone(),kind:MediaEntityType::Person,id:String::new(),search:String::new()});
                }
                if let Some(target)=&self.filter{
                    if !links.iter().any(|l|l.entity_type==target.0&&l.entity_id==target.1)&&ui.button("Attach to current record").clicked(){
                        *status=match app.attach_media(&id,target.0.clone(),&target.1){Ok(_)=>"Attachment saved.".into(),Err(e)=>e.to_string()};
                    }
                }
                for link in links{
                    ui.push_id(link.id.to_string(),|ui|{ui.horizontal_wrapped(|ui|{
                        ui.label(label(app,&(link.entity_type.clone(),link.entity_id.clone())));
                        if ui.button("Detach").clicked()&&self.detach.is_none(){self.detach=Some(link.clone());}
                    });});
                }
            });
        });
    }

    pub(super) fn windows(
        &mut self,
        ctx: &egui::Context,
        app: Option<&Application>,
        status: &mut String,
    ) {
        let Some(app) = app else {
            return;
        };
        self.bulk.show(ctx, app, status);
        if let Some(mut comparison) = self.comparison.take() {
            let mut open = true;
            egui::Window::new("Compare preserved originals").open(&mut open).default_size([(ctx.content_rect().width()-44.).clamp(300.,1350.),(ctx.content_rect().height()-60.).clamp(240.,850.)]).show(ctx, |ui| {
                ui.small("Read-only, source-linked originals. Verify the exact page and locator independently; matching files are not independent evidence.");
                ui.horizontal_wrapped(|ui|{
                    ui.selectable_value(&mut comparison.layout,ComparisonLayout::Split,"Side by side");
                    ui.selectable_value(&mut comparison.layout,ComparisonLayout::Left,"Left full width");
                    ui.selectable_value(&mut comparison.layout,ComparisonLayout::Right,"Right full width");
                });
                egui::ScrollArea::vertical().id_salt("comparison-window").show(ui, |ui| {
                    match comparison.layout{
                        ComparisonLayout::Split=>ui.columns(2, |cols| { comparison.left.show(&mut cols[0], app, "Left source"); comparison.right.show(&mut cols[1], app, "Right source"); }),
                        ComparisonLayout::Left=>comparison.left.show(ui,app,"Left source"),
                        ComparisonLayout::Right=>comparison.right.show(ui,app,"Right source"),
                    }
                });
            });
            for pane in [&mut comparison.left, &mut comparison.right] {
                if std::mem::take(&mut pane.detail_requested) {
                    if let Some(id) = pane.selected.as_ref() {
                        self.detail = Some(ScanDetail::load(app, id, ctx));
                    }
                }
            }
            if open {
                self.comparison = Some(comparison);
            }
        }
        let finished = if self
            .pdf_job
            .as_ref()
            .is_some_and(|(_, _, job)| job.is_finished())
        {
            self.pdf_job.take().map(|(id, index, job)| {
                (
                    id,
                    index,
                    job.join()
                        .unwrap_or_else(|_| Err("PDF preview worker failed".into())),
                )
            })
        } else {
            None
        };
        if let Some((id, mut result)) = self.preview.take() {
            let mut open = true;
            let contents=result.get_or_insert_with(||{
                let original=app.database().get_original(&id).map_err(|e|e.to_string())?;
                let header=format!("{}\n{} bytes\nSHA-256: {}\n",original.filename,original.bytes.len(),original.sha256);
                let research=linked_research(app,&id).unwrap_or_else(|e|vec![ResearchSection::Text(format!("Cannot read linked research: {e}"))]);
                let mut preview=Preview{text:header,image:None,research,zoom:1.0,rotation:0,pdf:None,fit:PageFit::Page,show_research:true};
                #[cfg(feature="native-qa")]
                if self.qa_full_width{preview.show_research=false;preview.fit=PageFit::Width;}
                if original.bytes.starts_with(b"%PDF-"){
                    preview.pdf=Some(PdfState{bytes:Arc::new(original.bytes),index:0,count:None,requested:Some(0),error:None});
                }else if original.bytes.starts_with(b"\x89PNG\r\n\x1a\n")||original.bytes.starts_with(b"\xff\xd8\xff"){
                    match decode_managed_image(&original.bytes){
                        Ok(image)=>preview.image=Some(ctx.load_texture("managed_original",image,egui::TextureOptions::LINEAR)),
                        Err(e)=>preview.text.push_str(&format!("\nPreview unavailable: {e}. Verified original is intact; extract to inspect.")),
                    }
                }else{
                    let text = text_preview(&original.bytes).unwrap_or_else(|| "\nBinary original verified. Extract to a new file to inspect with your preferred viewer.".into());
                    preview.text.push_str(&text);
                }
                Ok(preview)
            });
            if let Ok(preview) = contents {
                if let Some(pdf) = preview.pdf.as_mut() {
                    if let Some((finished_id, index, outcome)) = finished {
                        if finished_id == id {
                            match outcome {
                                Ok(page) => {
                                    pdf.index = index;
                                    pdf.count = Some(page.count);
                                    pdf.error = None;
                                    preview.image = Some(ctx.load_texture(
                                        "managed_pdf_page",
                                        page.image,
                                        egui::TextureOptions::LINEAR,
                                    ));
                                }
                                Err(e) => pdf.error = Some(e),
                            }
                        }
                    }
                    if self.pdf_job.is_none() {
                        if let Some(index) = pdf.requested.take() {
                            let bytes = pdf.bytes.clone();
                            match std::thread::Builder::new()
                                .name("kinforge-pdf-preview".into())
                                .spawn(move || pdf_preview::render(&bytes, index))
                            {
                                Ok(job) => self.pdf_job = Some((id.clone(), index, job)),
                                Err(e) => pdf.error = Some(e.to_string()),
                            }
                        }
                    }
                }
            }
            egui::Window::new("Document research").open(&mut open).resizable(true).default_width((ctx.content_rect().width()-44.).clamp(300.,1250.)).default_height((ctx.content_rect().height()-60.).clamp(240.,850.)).show(ctx,|ui|match contents{
                Ok(preview)=>{
                    ui.horizontal_wrapped(|ui|{
                        if tracked_control(ui.selectable_label(preview.show_research,"Linked research"),"document:research").clicked(){preview.show_research = !preview.show_research;}
                        ui.selectable_value(&mut preview.fit,PageFit::Page,"Fit page");
                        ui.selectable_value(&mut preview.fit,PageFit::Width,"Fit width");
                        if ui.add(egui::Slider::new(&mut preview.zoom,0.05..=8.).logarithmic(true).text("Zoom")).changed(){preview.fit=PageFit::Manual;}
                        if ui.button("Rotate left").clicked(){preview.rotation=(preview.rotation+3)%4;}
                        if ui.button("Rotate right").clicked(){preview.rotation=(preview.rotation+1)%4;}
                        if ui.button("Reset view").clicked(){preview.rotation=0;preview.zoom=1.0;preview.fit=PageFit::Page;}
                        if preview.pdf.is_none()&&preview.image.is_some()&&ui.button("Original-pixel detail").clicked(){self.detail=Some(ScanDetail::load(app,&id,ctx));}
                        if let Some(pdf)=preview.pdf.as_mut(){
                            let busy=self.pdf_job.is_some()||pdf.requested.is_some();
                            if ui.add_enabled(!busy&&pdf.index>0,egui::Button::new("Previous page")).clicked(){pdf.requested=Some(pdf.index-1);}
                            ui.label(format!("Page {} / {}",pdf.index+1,pdf.count.map(|n|n.to_string()).unwrap_or_else(||"?".into())));
                            if ui.add_enabled(!busy&&pdf.count.is_some_and(|n|pdf.index+1<n),egui::Button::new("Next page")).clicked(){pdf.requested=Some(pdf.index+1);}
                            if busy{ui.spinner();ui.label("Rendering verified document...");}
                            if let Some(error)=&pdf.error{ui.colored_label(egui::Color32::RED,error);}
                        }
                    });
                    ui.separator();
                    let height=(ctx.content_rect().height()-180.).clamp(160.,800.);
                    let show_research=preview.show_research;
                    let document=|ui:&mut egui::Ui|{
                        if preview.image.is_some(){ui.collapsing("Verified original details",|ui|{ui.label(&preview.text);});}
                        let height=(height-52.).max(120.);
                        let width=(ui.available_width()-18.).max(1.);
                        if let Some(texture)=&preview.image{
                            let zoom=fitted_zoom(texture.size_vec2(),preview.rotation,egui::vec2(width,height-16.),preview.fit,preview.zoom);
                            ui.small(format!("Display scale: {:.0}% of decoded image",zoom*100.));
                        }
                        egui::Frame::new().fill(egui::Color32::from_rgb(12,20,28)).inner_margin(8.).corner_radius(6.).show(ui,|ui|{
                            ui.set_min_width(width);
                            egui::ScrollArea::both().id_salt("document_preview").max_height(height).show(ui,|ui|{
                                if let Some(texture)=&preview.image{
                                    let zoom=fitted_zoom(texture.size_vec2(),preview.rotation,egui::vec2(width,height-16.),preview.fit,preview.zoom);
                                    let displayed_width=if preview.rotation%2==1{texture.size_vec2().y}else{texture.size_vec2().x}*zoom;
                                    ui.horizontal(|ui|{
                                        ui.add_space(((width-displayed_width)*0.5).max(0.));
                                        draw_rotated_image(ui,texture,zoom,preview.rotation);
                                    });
                                }else{ui.label(&preview.text);}
                            });
                        });
                    };
                    let mut research=|ui:&mut egui::Ui|{
                        egui::ScrollArea::vertical().id_salt("document_research").max_height(height).show(ui,|ui|{
                            ui.heading("Linked source context");
                            ui.label("Assertions below belong to linked sources; they are not automatically findings about this particular image.");
                            if preview.research.is_empty(){ui.label("No linked source citations or assertions.");}
                            if ui.small_button("Refresh linked research").clicked(){
                                preview.research=linked_research(app,&id).unwrap_or_else(|e|vec![ResearchSection::Text(format!("Cannot read linked research: {e}"))]);
                            }
                            for section in &preview.research{
                                ui.group(|ui|match section {
                                    ResearchSection::Text(text)=>{ui.label(text);}
                                    ResearchSection::Source(source)=>{
                                        ui.strong(&source.title);
                                        if let Some(notes)=&source.notes{ui.collapsing("Source notes",|ui|{ui.label(notes);});}
                                        if tracked_control(ui.small_button("Create assertion from this source"),&format!("document-new-claim:{}",source.id)).clicked() && self.new_assertion.is_none(){
                                            self.new_assertion=Some(NewAssertion{media:id.clone(),source:source.id.clone(),person:None,query:String::new()});
                                        }
                                    }
                                    ResearchSection::Claim(c)=>{
                                        ui.strong(format!("{}: {}",c.field,c.proposed_value));
                                        ui.label(format!("Assessment: {}",c.status));
                                        ui.label(format!("Person: {}",app.get_person(&c.person_id).map(|p|p.display_name()).unwrap_or_else(|_|"Unavailable person".into())));
                                        ui.label(format!("Locator: {}",c.locator.as_deref().unwrap_or("Not recorded")));
                                        ui.label(format!("Original wording: {}",c.transcription.as_deref().unwrap_or("Not transcribed")));
                                        ui.label(format!("Translation: {}",c.translation.as_deref().unwrap_or("Not translated")));
                                        if let Some(notes)=&c.translation_notes {ui.label(format!("Translation provenance: {notes}"));}
                                        ui.label(format!("Reasoning: {}",c.rationale.as_deref().unwrap_or("")));
                                        if tracked_control(ui.small_button("Review / edit assertion"),&format!("document-claim:{}",c.id)).clicked(){
                                            self.requested_claim=Some(c.clone());
                                        }
                                    }
                                });
                            }
                        });
                    };
                    if show_research{ui.columns(2,|columns|{document(&mut columns[0]);research(&mut columns[1]);});}else{document(ui);}
                }
                Err(e)=>error(ui,e.as_str()),
            });
            if open {
                self.preview = Some((id, result));
            }
        }
        if let Some(mut detail) = self.detail.take() {
            let mut open = true;
            egui::Window::new("Original-pixel scan detail")
                .open(&mut open)
                .default_size([
                    (ctx.content_rect().width() - 30.).clamp(300., 1350.),
                    (ctx.content_rect().height() - 50.).clamp(220., 850.),
                ])
                .show(ctx, |ui| match &mut detail {
                    Ok(view) => view.show(ui),
                    Err(e) => error(ui, e),
                });
            if open {
                self.detail = Some(detail);
            }
        }
        if let Some(mut request) = self.new_assertion.take() {
            let (mut open, mut create, mut cancel) = (true, false, false);
            egui::Window::new("New source-linked assertion").open(&mut open).collapsible(false).default_width(460.).show(ctx,|ui|{
                match (app.get_media(&request.media),app.get_source(&request.source)){
                    (Ok(media),Ok(source))=>{
                        ui.strong(&source.title);
                        ui.label(format!("Inspecting: {}",media.title));
                    }
                    _=>{ui.colored_label(egui::Color32::RED,"The document or source is no longer available.");}
                }
                ui.label("Choose the individual explicitly. The assertion editor will ask for the exact locator, original wording and assessment.");
                ui.add(egui::TextEdit::singleline(&mut request.query).hint_text("Find an individual by name"));
                match app.list_people(){
                    Ok(people)=>{
                        let query=request.query.trim().to_lowercase();
                        let matches:Vec<_>=people.iter().filter(|p|p.display_name().to_lowercase().contains(&query)).collect();
                        ui.label(format!("{} matching individuals",matches.len()));
                        egui::ScrollArea::vertical().max_height(240.).show_rows(ui,26.,matches.len(),|ui,range|{
                            for index in range{
                                let person=matches[index];
                                let selected=request.person.as_ref()==Some(&person.id);
                                if tracked_control(ui.selectable_label(selected,person.display_name()),&format!("document-assertion-person:{}",person.id)).clicked(){request.person=Some(person.id.clone());}
                            }
                        });
                        if let Some(id)=request.person.as_ref(){
                            ui.label(format!("Selected: {}",people.iter().find(|p|&p.id==id).map(Person::display_name).unwrap_or_else(||"Unavailable individual".into())));
                        }
                    }
                    Err(e)=>{ui.colored_label(egui::Color32::RED,e.to_string());}
                }
                ui.horizontal(|ui|{
                    create=tracked_control(ui.add_enabled(request.person.is_some(),egui::Button::new("Continue to assertion editor")),"document-assertion-continue").clicked();
                    cancel=ui.button("Cancel").clicked();
                });
            });
            if create {
                if let Some(person) = request.person.as_ref() {
                    match draft_for_linked_source(app, &request.media, &request.source, person) {
                        Ok(draft) => self.requested_new_claim = Some(draft),
                        Err(e) => {
                            *status = e.to_string();
                            self.new_assertion = Some(request);
                        }
                    }
                }
            } else if open && !cancel {
                self.new_assertion = Some(request);
            }
        }
        if self.pdf_job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(mut e) = self.editor.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Media details")
                .open(&mut open)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(460.0)
                        .show(ui, |ui| {
                            ui.label("Title");
                            ui.text_edit_singleline(&mut e.draft.title);
                            egui::ComboBox::from_id_salt("media_type")
                                .selected_text(e.draft.media_type.to_string())
                                .show_ui(ui, |ui| {
                                    for kind in [
                                        MediaType::Document,
                                        MediaType::Photo,
                                        MediaType::Audio,
                                        MediaType::Video,
                                        MediaType::Other,
                                    ] {
                                        ui.selectable_value(
                                            &mut e.draft.media_type,
                                            kind.clone(),
                                            kind.to_string(),
                                        );
                                    }
                                });
                            edit_optional(
                                ui,
                                "Historical date (as recorded)",
                                &mut e.draft.date,
                                false,
                            );
                            edit_optional(
                                ui,
                                "Description / transcription",
                                &mut e.draft.description,
                                true,
                            );
                            edit_optional(
                                ui,
                                "External path (reference only)",
                                &mut e.draft.path,
                                false,
                            );
                            edit_optional(
                                ui,
                                "External URL (reference only)",
                                &mut e.draft.url,
                                false,
                            );
                            if e.original.is_none() {
                                ui.checkbox(&mut e.copy_original, "Preserve original bytes");
                                if e.copy_original {
                                    path_field(
                                        ui,
                                        "Existing original file (maximum 128 MiB)",
                                        &mut e.file,
                                    );
                                }
                                if let Some(t) = &e.target {
                                    ui.label(format!("Attach to {}", label(app, t)));
                                }
                            }
                        });
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save media").clicked();
                        cancel = tracked_action(ui, "Cancel media").clicked();
                    });
                });
            if save {
                let result = match &e.original {
                    Some(before) => app.update_media_checked(before, e.draft.clone()),
                    None if e.copy_original => app.preserve_media(
                        e.draft.clone(),
                        Path::new(e.file.trim()),
                        e.target.clone(),
                    ),
                    None => app.create_media(e.draft.clone(), e.target.clone()),
                };
                match result {
                    Ok(m) => {
                        self.selected = Some(m.id);
                        *status = "Media saved.".into();
                    }
                    Err(err) => {
                        *status = err.to_string();
                        self.editor = Some(e);
                    }
                }
            } else if open && !cancel {
                self.editor = Some(e);
            }
        }
        if let Some(mut a) = self.attachment.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Attach media")
                .open(&mut open)
                .show(ctx, |ui| {
                    let before = a.kind.clone();
                    egui::ComboBox::from_id_salt("attachment_kind")
                        .selected_text(a.kind.to_string())
                        .show_ui(ui, |ui| {
                            for kind in [
                                MediaEntityType::Person,
                                MediaEntityType::Event,
                                MediaEntityType::Source,
                            ] {
                                ui.selectable_value(&mut a.kind, kind.clone(), kind.to_string());
                            }
                        });
                    if before != a.kind {
                        a.id.clear();
                    }
                    ui.label("Find record");
                    ui.text_edit_singleline(&mut a.search);
                    match candidates(app, &a.kind) {
                        Ok(targets) => {
                            egui::ScrollArea::vertical()
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for t in targets {
                                        let name = label(app, &t);
                                        if name.to_lowercase().contains(&a.search.to_lowercase()) {
                                            ui.selectable_value(&mut a.id, t.1, name);
                                        }
                                    }
                                });
                        }
                        Err(e) => error(ui, e),
                    }
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Save attachment").clicked();
                        cancel = tracked_action(ui, "Cancel attachment").clicked();
                    });
                });
            if save {
                if a.id.is_empty() {
                    *status = "Select a record first.".into();
                    self.attachment = Some(a);
                } else {
                    match app.attach_media(&a.media, a.kind.clone(), &a.id) {
                        Ok(_) => *status = "Attachment saved.".into(),
                        Err(e) => {
                            *status = e.to_string();
                            self.attachment = Some(a);
                        }
                    }
                }
            } else if open && !cancel {
                self.attachment = Some(a);
            }
        }
        if let Some(mut d) = self.deletion.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Confirm media deletion").open(&mut open).show(ctx,|ui|{
                ui.label(format!("Delete '{}' and {} attachment(s)?",d.media.title,d.links.len()));
                if d.original{ui.label("The stored original will be removed from the live tree. A protected recovery point is required.");}
                ui.label("External files are never deleted.");
                ui.checkbox(&mut d.confirmed,"I have reviewed this deletion");
                ui.horizontal(|ui|{save=tracked_action(ui,"Confirm delete media").clicked()&&d.confirmed;cancel=tracked_action(ui,"Cancel deletion").clicked();});
            });
            if save {
                match app.delete_media_checked(&d.media, &d.links, d.original) {
                    Ok(()) => {
                        self.selected = None;
                        *status = "Media deleted; external files untouched.".into();
                    }
                    Err(e) => {
                        *status = e.to_string();
                        self.deletion = Some(d);
                    }
                }
            } else if open && !cancel {
                self.deletion = Some(d);
            }
        }
        if let Some(link) = self.detach.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Confirm attachment removal")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(label(
                        app,
                        &(link.entity_type.clone(), link.entity_id.clone()),
                    ));
                    ui.label(
                        "Only the link is removed. The media and original remain in the library.",
                    );
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Confirm detach").clicked();
                        cancel = tracked_action(ui, "Cancel detach").clicked();
                    });
                });
            if save {
                match app.detach_media_checked(&link) {
                    Ok(()) => *status = "Attachment removed.".into(),
                    Err(e) => {
                        *status = e.to_string();
                        self.detach = Some(link);
                    }
                }
            } else if open && !cancel {
                self.detach = Some(link);
            }
        }
        if let Some((m, mut path)) = self.preserve.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Preserve existing media original")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(&m.title);
                    path_field(ui, "Existing original file (maximum 128 MiB)", &mut path);
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Preserve file").clicked();
                        cancel = tracked_action(ui, "Cancel preserve").clicked();
                    });
                });
            if save {
                match app.preserve_existing_media(&m, Path::new(path.trim())) {
                    Ok(()) => *status = "Original preserved and verified.".into(),
                    Err(e) => {
                        *status = e.to_string();
                        self.preserve = Some((m, path));
                    }
                }
            } else if open && !cancel {
                self.preserve = Some((m, path));
            }
        }
        if let Some((id, mut path)) = self.extract.take() {
            let (mut open, mut save, mut cancel) = (true, false, false);
            egui::Window::new("Extract media original")
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("New output file (never overwrites)");
                    ui.text_edit_singleline(&mut path);
                    ui.horizontal(|ui| {
                        save = tracked_action(ui, "Extract file").clicked();
                        cancel = tracked_action(ui, "Cancel extraction").clicked();
                    });
                });
            if save {
                match app.extract_original(&id, Path::new(path.trim())) {
                    Ok(()) => *status = "Verified original extracted.".into(),
                    Err(e) => {
                        *status = e.to_string();
                        self.extract = Some((id, path));
                    }
                }
            } else if open && !cancel {
                self.extract = Some((id, path));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_preview_preserves_unicode_and_rejects_binary() {
        let mut bytes = vec![b'a'; 65535];
        bytes.extend_from_slice("éclair".as_bytes());
        let preview = super::text_preview(&bytes).unwrap();
        assert!(preview.contains("[Preview truncated"));
        assert!(!preview.contains('\u{fffd}'));
        assert_eq!(
            super::text_preview(b"\xef\xbb\xbfName").as_deref(),
            Some("\nName")
        );
        assert!(super::text_preview(b"abc\xff").is_none());
        assert!(super::text_preview(b"abc\0").is_none());
    }
    #[test]
    fn comparison_preserves_two_source_originals_and_rejects_unlinked_ids() {
        let app = Application::open_in_memory().unwrap();
        let left = app
            .add_source("Left register", None, None, None, None, None)
            .unwrap();
        let right = app
            .add_source("Right register", None, None, None, None, None)
            .unwrap();
        let dir = Temp(std::env::temp_dir().join(format!("kf-compare-{}", MediaId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let one = dir.0.join("one.txt");
        let two = dir.0.join("two.txt");
        std::fs::write(&one, b"Original one").unwrap();
        std::fs::write(&two, b"Original two").unwrap();
        let a = app
            .import_original(
                "A",
                MediaType::Document,
                &one,
                Some((MediaEntityType::Source, left.id.as_str())),
            )
            .unwrap();
        let b = app
            .import_original(
                "B",
                MediaType::Document,
                &two,
                Some((MediaEntityType::Source, right.id.as_str())),
            )
            .unwrap();
        let ctx = egui::Context::default();
        let x = ComparisonPane::load(&app, &ctx, &a.id, &left.id).unwrap();
        let y = ComparisonPane::load(&app, &ctx, &b.id, &right.id).unwrap();
        assert!(x.text.contains("Original one"));
        assert!(y.text.contains("Original two"));
        assert!(ComparisonPane::load(&app, &ctx, &a.id, &right.id).is_err());
        assert!(ComparisonPane::load(&app, &ctx, &MediaId::new(), &left.id).is_err());
        assert!(x
            .header
            .contains(&app.database().get_original(&a.id).unwrap().sha256));
        assert_eq!(
            app.database().get_original(&a.id).unwrap().bytes,
            b"Original one"
        );
        assert_eq!(
            app.database().get_original(&b.id).unwrap().bytes,
            b"Original two"
        );
        assert!(comparison_size_allowed(32 * 1024 * 1024));
        assert!(!comparison_size_allowed(32 * 1024 * 1024 + 1));
        let mut lib = Library::default();
        lib.compare_originals(left.id.clone(), right.id.clone());
        let c = lib.comparison.unwrap();
        assert_eq!(c.left.source, left.id);
        assert_eq!(c.right.source, right.id);
        assert!(c.left.selected.is_none() && c.right.selected.is_none());
    }
    #[test]
    fn rotation_changes_only_view_texture_coordinates() {
        let base = super::rotated_uv(0);
        assert_eq!(super::rotated_uv(4), base);
        let clockwise = super::rotated_uv(1);
        assert_eq!(clockwise, [base[3], base[0], base[1], base[2]]);
        assert_eq!(super::rotated_uv(3), [base[1], base[2], base[3], base[0]]);
    }
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn frame(
        ctx: &egui::Context,
        lib: &mut Library,
        app: &Application,
        status: &mut String,
        events: Vec<egui::Event>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ctx| lib.windows(ctx.ctx(), Some(app), status));
    }
    fn click(
        ctx: &egui::Context,
        lib: &mut Library,
        app: &Application,
        status: &mut String,
        label: &str,
    ) {
        for _ in 0..4 {
            frame(ctx, lib, app, status, vec![]);
        }
        let pos = ACTION_RECTS.with(|r| r.borrow().get(label).expect("visible button").center());
        frame(ctx, lib, app, status, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                ctx,
                lib,
                app,
                status,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    }
    #[test]
    fn large_library_renders_only_visible_rows_and_finds_original_filename() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let dir = Temp(std::env::temp_dir().join(format!("kf-library-ui-{}", MediaId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let common = dir.0.join("scan.txt");
        let unique = dir.0.join("Unique-archival-filename.txt");
        std::fs::write(&common, b"Synthetic scan").unwrap();
        std::fs::write(&unique, b"Original").unwrap();
        db.atomic(|| {
            for n in 0..4800 {
                db.insert_media(&Media::new(format!("Document {n:05}"), MediaType::Document))?;
            }
            Ok(())
        })
        .unwrap();
        for n in 4800..5000 {
            app.import_original(
                &format!("Document {n:05}"),
                MediaType::Document,
                &common,
                None,
            )
            .unwrap();
        }
        let needle = app
            .import_original(
                &"Distant original with a long title ".repeat(20),
                MediaType::Document,
                &unique,
                None,
            )
            .unwrap();
        let ctx = egui::Context::default();
        let mut lib = Library::default();
        let mut status = String::new();
        let render = |ctx: &egui::Context,
                      lib: &mut Library,
                      status: &mut String,
                      events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ctx| lib.show(ctx, Some(&app), status));
        };
        render(&ctx, &mut lib, &mut status, vec![]);
        render(&ctx, &mut lib, &mut status, vec![]);
        assert_eq!(lib.matching_rows, 5001);
        assert!(
            lib.rendered_rows > 0 && lib.rendered_rows < 100,
            "Rendered {}",
            lib.rendered_rows
        );
        lib.search = "UNIQUE-ARCHIVAL-FILENAME".into();
        render(&ctx, &mut lib, &mut status, vec![]);
        render(&ctx, &mut lib, &mut status, vec![]);
        assert_eq!(lib.matching_rows, 1);
        assert_eq!(lib.rendered_rows, 1);
        let pos = ACTION_RECTS.with(|r| {
            r.borrow()
                .get(&format!("media-row-{}", needle.id))
                .unwrap()
                .center()
        });
        render(
            &ctx,
            &mut lib,
            &mut status,
            vec![egui::Event::PointerMoved(pos)],
        );
        for pressed in [true, false] {
            render(
                &ctx,
                &mut lib,
                &mut status,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(lib.selected, Some(needle.id.clone()));
        assert!(status.is_empty(), "{status}");
    }

    #[test]
    fn document_fit_respects_rotation_and_manual_magnification() {
        let size = egui::vec2(1200., 2400.);
        let viewport = egui::vec2(600., 400.);
        assert!((fitted_zoom(size, 0, viewport, PageFit::Page, 1.) - 1. / 6.).abs() < 1e-6);
        assert_eq!(fitted_zoom(size, 1, viewport, PageFit::Page, 1.), 0.25);
        assert_eq!(fitted_zoom(size, 0, viewport, PageFit::Width, 1.), 0.5);
        assert_eq!(fitted_zoom(size, 0, viewport, PageFit::Manual, 6.), 6.);
    }
    #[test]
    fn document_preview_opens_exact_linked_claim_and_refreshes_without_changing_original() {
        let dir = Temp(std::env::temp_dir().join(format!("kf-document-review-{}", MediaId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let file = dir.0.join("record.txt");
        std::fs::write(&file, b"Original record").unwrap();
        let app = Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Test"), None, Sex::Unknown, None)
            .unwrap();
        let source = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let other = app
            .add_source("Other register", None, None, None, None, None)
            .unwrap();
        let mut claim = EvidenceClaim::new(person.id.clone(), source.id.clone());
        claim.field = "Birth".into();
        claim.proposed_value = "1837".into();
        let claim = app.create_claim(claim).unwrap();
        let other_id = other.id.clone();
        let mut unrelated = EvidenceClaim::new(person.id.clone(), other.id);
        unrelated.field = "Birth".into();
        unrelated.proposed_value = "1838".into();
        let unrelated = app.create_claim(unrelated).unwrap();
        let ctx = egui::Context::default();
        let mut lib = Library::default();
        let mut status = String::new();
        lib.scope(MediaEntityType::Source, source.id.as_str());
        lib.new_editor(true);
        let editor = lib.editor.as_mut().unwrap();
        editor.draft.title = "Register image".into();
        editor.file = file.display().to_string();
        click(&ctx, &mut lib, &app, &mut status, "Save media");
        assert!(lib.editor.is_none(), "{status}");
        let id = lib.selected.clone().unwrap();
        let original = app.database().get_original(&id).unwrap();
        let draft = draft_for_linked_source(&app, &id, &source.id, &person.id).unwrap();
        assert_eq!(draft.person_id, person.id);
        assert_eq!(draft.source_id, source.id);
        assert_eq!(draft.status, ClaimStatus::Unresolved);
        assert!(draft.field.is_empty());
        assert!(draft.transcription.is_none());
        assert!(draft.locator.is_none());
        assert!(draft_for_linked_source(&app, &id, &other_id, &person.id).is_err());
        assert!(draft_for_linked_source(&app, &id, &source.id, &PersonId::new()).is_err());
        assert_eq!(app.list_claims().unwrap().len(), 2);
        lib.preview = Some((id.clone(), None));
        click(&ctx, &mut lib, &app, &mut status, "document:research");
        assert!(
            !lib.preview
                .as_ref()
                .unwrap()
                .1
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .show_research
        );
        click(&ctx, &mut lib, &app, &mut status, "document:research");
        assert!(
            lib.preview
                .as_ref()
                .unwrap()
                .1
                .as_ref()
                .unwrap()
                .as_ref()
                .unwrap()
                .show_research
        );
        click(
            &ctx,
            &mut lib,
            &app,
            &mut status,
            &format!("document-claim:{}", claim.id),
        );
        assert_eq!(lib.take_requested_claim(), Some(claim.clone()));
        assert!(lib.take_requested_claim().is_none());
        ACTION_RECTS.with(|r| {
            assert!(!r
                .borrow()
                .contains_key(&format!("document-claim:{}", unrelated.id)))
        });
        let mut changed = claim.clone();
        changed.transcription = Some("Revised transcription".into());
        changed.translation = Some("Separate translation".into());
        changed.translation_notes = Some("English; reading uncertain".into());
        app.update_claim_checked(&claim, changed.clone()).unwrap();
        lib.refresh_research(&app);
        let (_, Some(Ok(preview))) = lib.preview.as_ref().unwrap() else {
            panic!("Preview was closed")
        };
        assert!(preview
            .research
            .iter()
            .any(|s| matches!(s,ResearchSection::Claim(c) if c==&changed)));
        let links = app.list_media_links_for_media(&id).unwrap();
        assert_eq!(links.len(), 1);
        app.detach_media(&links[0].id).unwrap();
        assert!(draft_for_linked_source(&app, &id, &source.id, &person.id).is_err());
        assert_eq!(app.list_claims().unwrap().len(), 2);
        assert_eq!(
            app.database().get_original(&id).unwrap().bytes,
            original.bytes
        );
        assert_eq!(
            app.database().get_original(&id).unwrap().sha256,
            original.sha256
        );
    }

    #[test]
    fn media_editor_preserve_edit_attach_extract_detach_delete_via_pointer_input() {
        let dir = Temp(std::env::temp_dir().join(format!("kf-media-ui-{}", MediaId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let input = dir.0.join("scan.txt");
        std::fs::write(&input, b"Exact transcription").unwrap();
        let app = Application::open_in_memory().unwrap();
        let person = app
            .add_person(Some("Synthetic"), None, Sex::Unknown, None)
            .unwrap();
        let source = app
            .add_source("Register", None, None, None, None, None)
            .unwrap();
        let event = app
            .add_event(person.id.clone(), EventType::Birth, None, None, None)
            .unwrap();
        let ctx = egui::Context::default();
        let mut lib = Library::default();
        let mut status = String::new();
        lib.scope(MediaEntityType::Source, source.id.as_str());
        lib.new_editor(true);
        let e = lib.editor.as_mut().unwrap();
        e.draft.title = "Original scan".into();
        e.file = dir.0.join("missing").display().to_string();
        click(&ctx, &mut lib, &app, &mut status, "Save media");
        assert!(lib.editor.is_some());
        assert!(app.list_media().unwrap().is_empty());
        lib.editor.as_mut().unwrap().file = input.display().to_string();
        click(&ctx, &mut lib, &app, &mut status, "Save media");
        assert!(lib.editor.is_none(), "{status}");
        let id = lib.selected.clone().unwrap();
        let original = app.get_media(&id).unwrap();
        assert_eq!(
            app.list_media_for_source(&source.id).unwrap(),
            vec![original.clone()]
        );
        let mut draft = original.clone();
        draft.description = Some("Exact historical reading".into());
        lib.editor = Some(Editor {
            original: Some(original),
            draft: draft.clone(),
            copy_original: false,
            file: String::new(),
            target: None,
        });
        click(&ctx, &mut lib, &app, &mut status, "Save media");
        assert_eq!(app.get_media(&id).unwrap(), draft);
        for (kind, target) in [
            (MediaEntityType::Person, person.id.as_str()),
            (MediaEntityType::Event, event.id.as_str()),
        ] {
            lib.attachment = Some(Attachment {
                media: id.clone(),
                kind,
                id: target,
                search: String::new(),
            });
            click(&ctx, &mut lib, &app, &mut status, "Save attachment");
            assert!(lib.attachment.is_none(), "{status}");
        }
        assert_eq!(app.list_media_links_for_media(&id).unwrap().len(), 3);
        let output = dir.0.join("out.txt");
        std::fs::write(&output, b"Do not replace").unwrap();
        lib.extract = Some((id.clone(), output.display().to_string()));
        click(&ctx, &mut lib, &app, &mut status, "Extract file");
        assert!(lib.extract.is_some());
        assert_eq!(std::fs::read(&output).unwrap(), b"Do not replace");
        std::fs::remove_file(&output).unwrap();
        click(&ctx, &mut lib, &app, &mut status, "Extract file");
        assert!(lib.extract.is_none(), "{status}");
        assert_eq!(std::fs::read(&output).unwrap(), b"Exact transcription");
        let link = app.list_media_links_for_media(&id).unwrap().remove(0);
        lib.detach = Some(link);
        click(&ctx, &mut lib, &app, &mut status, "Confirm detach");
        assert_eq!(app.list_media_links_for_media(&id).unwrap().len(), 2);
        app.verify_original(&id).unwrap();
        lib.deletion = Some(Deletion {
            media: draft.clone(),
            links: app.list_media_links_for_media(&id).unwrap(),
            original: true,
            confirmed: false,
        });
        click(&ctx, &mut lib, &app, &mut status, "Confirm delete media");
        assert!(app.get_media(&id).is_ok());
        lib.deletion.as_mut().unwrap().confirmed = true;
        click(&ctx, &mut lib, &app, &mut status, "Confirm delete media");
        assert!(app.get_media(&id).is_err());
        assert_eq!(std::fs::read(&input).unwrap(), b"Exact transcription");
    }
    #[test]
    fn media_reference_cancel_and_preserve_existing_via_pointer_input() {
        let dir = Temp(std::env::temp_dir().join(format!("kf-media-ui-{}", MediaId::new())));
        std::fs::create_dir(&dir.0).unwrap();
        let input = dir.0.join("scan.txt");
        std::fs::write(&input, b"Immutable").unwrap();
        let app = Application::open_in_memory().unwrap();
        let ctx = egui::Context::default();
        let mut lib = Library::default();
        let mut status = String::new();
        lib.new_editor(false);
        lib.editor.as_mut().unwrap().draft.title = "Cancelled".into();
        click(&ctx, &mut lib, &app, &mut status, "Cancel media");
        assert!(app.list_media().unwrap().is_empty());
        lib.new_editor(false);
        lib.editor.as_mut().unwrap().draft.title = "Reference".into();
        lib.editor.as_mut().unwrap().draft.url = Some("https://example.org/record".into());
        click(&ctx, &mut lib, &app, &mut status, "Save media");
        let id = lib.selected.clone().unwrap();
        let m = app.get_media(&id).unwrap();
        assert!(app.list_original_info().unwrap().is_empty());
        lib.preserve = Some((m.clone(), input.display().to_string()));
        click(&ctx, &mut lib, &app, &mut status, "Preserve file");
        assert!(lib.preserve.is_none(), "{status}");
        app.verify_original(&id).unwrap();
        lib.preserve = Some((m, input.display().to_string()));
        click(&ctx, &mut lib, &app, &mut status, "Preserve file");
        assert!(lib.preserve.is_some());
        assert_eq!(app.list_original_info().unwrap().len(), 1);
    }

    #[test]
    fn bounded_png_preview_decodes_valid_image_and_rejects_invalid_data() {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[255, 0, 0, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let preview = decode_png(&png).unwrap();
        assert_eq!(preview.size, [1, 1]);
        assert_eq!(preview.pixels[0], egui::Color32::RED);
        assert!(decode_png(b"not an image").is_err());
        // A real encoded oversized image exercises dimension validation.
        let mut wide = Vec::new();
        image::codecs::png::PngEncoder::new(&mut wide)
            .write_image(&vec![0; 8193 * 4], 8193, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        assert!(decode_png(&wide).is_err());
        assert!(scan_dimensions_allowed(7496, 7785));
        assert!(!scan_dimensions_allowed(8193, 1));
        assert!(!scan_dimensions_allowed(8192, 8193));
    }
    #[test]
    fn native_scan_region_retains_pixels_and_clamps_at_edges() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(1500, 1300, |x, y| {
            image::Rgba([(x % 251) as u8, (y % 251) as u8, 91, 255])
        }));
        assert_eq!(detail_origin(1499, 1500), 476);
        assert_eq!(detail_origin(0, 1500), 0);
        let region = detail_region(&img, 9000, 9000);
        assert_eq!(region.dimensions(), (1024, 1024));
        assert_eq!(region.get_pixel(0, 0).0, [225, 25, 91, 255]);
        assert_eq!(
            detail_region(&image::DynamicImage::new_rgba8(15, 17), 10, 10).dimensions(),
            (15, 17)
        );
    }
    #[test]
    fn large_archival_jpeg_is_decoded_with_higher_resolution_bounded_preview() {
        let pixels = vec![128u8; 5100 * 1200];
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode(&pixels, 5100, 1200, image::ExtendedColorType::L8)
            .unwrap();
        let preview = decode_managed_image(&jpeg).unwrap();
        assert_eq!(preview.size[0], 4096);
        assert!(preview.size[1] > 900);
    }
}
