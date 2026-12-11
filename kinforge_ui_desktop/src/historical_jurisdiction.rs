use eframe::egui;
use kinforge_core::models::{Place, PlaceId};
use std::{
    collections::HashSet,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Jurisdiction {
    place_id: String,
    place_name: String,
    from: i32,
    to: i32,
    kind: String,
    name: String,
    provenance: String,
}
fn parse(text: &str) -> Result<Vec<Jurisdiction>, String> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<_> = line.split('\t').collect();
        let err = || format!("Invalid jurisdiction record at line {}", index + 1);
        if f.len() != 7
            || f.iter().any(|v| v.trim().is_empty() || v.len() > 4096)
            || rows.len() >= 10000
        {
            return Err(err());
        }
        let from = f[2].parse::<i32>().map_err(|_| err())?;
        let to = f[3].parse::<i32>().map_err(|_| err())?;
        if !(-9999..=9999).contains(&from) || !(-9999..=9999).contains(&to) || from > to {
            return Err(err());
        }
        let row = Jurisdiction {
            place_id: PlaceId::from_str(f[0]).map_err(|_| err())?.as_str(),
            place_name: f[1].into(),
            from,
            to,
            kind: f[4].into(),
            name: f[5].into(),
            provenance: f[6].into(),
        };
        if !seen.insert(row.clone()) {
            return Err(format!(
                "Duplicate jurisdiction record at line {}",
                index + 1
            ));
        }
        rows.push(row);
    }
    rows.sort_by(|a, b| {
        (&a.place_id, &a.kind, a.from, a.to, &a.name, &a.provenance).cmp(&(
            &b.place_id,
            &b.kind,
            b.from,
            b.to,
            &b.name,
            &b.provenance,
        ))
    });
    Ok(rows)
}
fn matches<'a>(rows: &'a [Jurisdiction], place: &Place, year: i32) -> Vec<&'a Jurisdiction> {
    rows.iter()
        .filter(|r| {
            r.place_id == place.id.as_str()
                && r.place_name == place.name
                && (r.from..=r.to).contains(&year)
        })
        .collect()
}
#[derive(Default)]
pub(super) struct References {
    file: Option<PathBuf>,
    rows: Vec<Jurisdiction>,
    error: Option<String>,
}
impl References {
    pub(super) fn configure(&mut self, reference: &Path) {
        self.file = Some(reference.with_file_name("historical-jurisdictions.tsv"));
        self.reload();
    }
    fn reload(&mut self) {
        self.rows.clear();
        self.error = None;
        let Some(path) = &self.file else {
            return;
        };
        let result = (|| -> Result<_, String> {
            let file = match std::fs::File::open(path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e.to_string()),
            };
            if !file.metadata().map_err(|e| e.to_string())?.is_file() {
                return Err("Expected a regular jurisdiction reference file".into());
            }
            let mut text = String::new();
            file.take(2_097_153)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            if text.len() > 2_097_152 {
                return Err("Historical jurisdiction file exceeds 2 MiB".into());
            }
            parse(&text)
        })();
        match result {
            Ok(rows) => self.rows = rows,
            Err(e) => self.error = Some(e),
        }
    }
    pub(super) fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} sourced jurisdiction interval(s)",
                self.rows.len()
            ));
            if ui.small_button("Reload historical jurisdictions").clicked() {
                self.reload();
            }
        });
        if let Some(e) = &self.error {
            ui.colored_label(egui::Color32::LIGHT_RED, e);
        }
    }
    pub(super) fn show(&self, ui: &mut egui::Ui, place: &Place, year: i32) {
        egui::CollapsingHeader::new(format!("Historical jurisdictions at {year}")).default_open(true).show(ui,|ui|{
            ui.small("Sourced place-specific intervals at the selected map year; not a determination of jurisdiction on an uncertain event date. Recorded location and parent hierarchy are unchanged.");
            let rows=matches(&self.rows,place,year);
            if rows.is_empty(){ui.label("No matching sourced jurisdiction reference. Unknown, not inferred.");}
            for r in &rows{
                let alternatives=rows.iter().any(|other|other.kind==r.kind&&other.name!=r.name);
                ui.separator();ui.strong(format!("{}: {}",r.kind,r.name));
                ui.label(format!("{}–{}",r.from,r.to));
                ui.add(egui::Label::new(&r.provenance).wrap());
                if alternatives{ui.colored_label(egui::Color32::YELLOW,"Multiple jurisdiction names for this category and year; review sources.");}
            }
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_place_identity_date_and_competing_jurisdictions_are_preserved() {
        let p = Place::new("Example");
        let id = p.id.as_str();
        let text=format!("{id}\tExample\t1800\t1820\tCivil\tA\tSource A\n{id}\tExample\t1820\t1830\tCivil\tB\tSource B\n{id}\tExample\t1800\t1830\tParish\tC\tSource C");
        let rows = parse(&text).unwrap();
        assert_eq!(matches(&rows, &p, 1799).len(), 0);
        assert_eq!(matches(&rows, &p, 1819).len(), 2);
        assert_eq!(matches(&rows, &p, 1820).len(), 3);
        assert_eq!(matches(&rows, &p, 1830).len(), 2);
        assert_eq!(matches(&rows, &p, 1831).len(), 0);
        assert!(matches(&rows, &Place::new("Example"), 1820).is_empty());
        let mut renamed = p.clone();
        renamed.name = "Renamed".into();
        assert!(matches(&rows, &renamed, 1820).is_empty());
        assert!(p.parent_id.is_none());
        assert!(parse(&text.replace("1800\t1820", "1821\t1820")).is_err());
        assert!(parse(&text.replace("Source B", "")).is_err());
        assert!(parse(&format!("{text}\n{text}")).is_err());
    }
}

/// Explicit entry into the genealogy database. Historical alternatives are
/// append-only: correcting a reading adds a new sourced record rather than
/// erasing an earlier assertion.
#[derive(Default)]
pub(super) struct Editor {
    draft: Option<Draft>,
    message: Option<String>,
}
struct Draft {
    place: PlaceId,
    from: String,
    to: String,
    category: String,
    name: String,
    provenance: String,
}
impl Draft {
    fn record(&self) -> Result<kinforge_core::models::JurisdictionRecord, String> {
        use kinforge_core::{calendar::CivilDate, models::*};
        let record = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: self.place.clone(),
            from: CivilDate::parse_iso(&self.from).map_err(|e| format!("Start: {e}"))?,
            to: CivilDate::parse_iso(&self.to).map_err(|e| format!("End: {e}"))?,
            category: self.category.clone(),
            name: self.name.clone(),
            provenance: self.provenance.clone(),
        };
        record.validate().map_err(|e| e.to_string())?;
        Ok(record)
    }
}
impl Editor {
    pub(super) fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        app: &kinforge_app::Application,
        place: &Place,
        saved: &[kinforge_core::models::JurisdictionRecord],
        track: fn(egui::Response, &str) -> egui::Response,
    ) {
        egui::CollapsingHeader::new(format!("Saved jurisdiction evidence ({})",saved.len())).id_salt("saved-jurisdiction-evidence").default_open(true).show(ui,|ui|{
            ui.small("These dated assertions are saved with the library and its JSON archive. Entries are preserved; corrections are additional sourced alternatives, not silent overwrites.");
            for r in saved{
                ui.separator();ui.strong(format!("{}: {}",r.category,r.name));
                ui.label(format!("{} to {} (inclusive) | {}",r.from,r.to,r.id));
                ui.add(egui::Label::new(&r.provenance).wrap());
                if track(ui.add_enabled(self.draft.is_none(),egui::Button::new("Prepare alternative from this record").small()),&format!("jurisdiction:alternative:{}",r.id)).clicked(){
                    self.draft=Some(Draft{place:place.id.clone(),from:r.from.iso(),to:r.to.iso(),category:r.category.clone(),name:r.name.clone(),provenance:String::new()});self.message=None;
                }
            }
            if track(ui.add_enabled(self.draft.is_none(),egui::Button::new("Add sourced jurisdiction")),"jurisdiction:add").clicked(){
                self.draft=Some(Draft{place:place.id.clone(),from:String::new(),to:String::new(),category:String::new(),name:String::new(),provenance:String::new()});self.message=None;
            }
            if let Some(d)=&mut self.draft{
                if d.place!=place.id{
                    ui.label("Draft belongs to a different place. Return to it or discard explicitly.");
                    if track(ui.button("Discard draft"),"jurisdiction:discard").clicked(){self.draft=None;}
                }else{
                    ui.label("Inclusive start date (YYYY-MM-DD)");track(ui.text_edit_singleline(&mut d.from),"jurisdiction:from");
                    ui.label("Inclusive end date (YYYY-MM-DD)");track(ui.text_edit_singleline(&mut d.to),"jurisdiction:to");
                    ui.label("Jurisdiction category");track(ui.text_edit_singleline(&mut d.category),"jurisdiction:category");
                    ui.label("Historical name");track(ui.text_edit_singleline(&mut d.name),"jurisdiction:name");
                    ui.label("Source citation, locator and reasoning");track(ui.text_edit_multiline(&mut d.provenance),"jurisdiction:provenance");
                    ui.horizontal_wrapped(|ui|{
                        if track(ui.button("Save new jurisdiction evidence"),"jurisdiction:save").clicked(){
                            let result=d.record().and_then(|r|{
                                app.add_jurisdiction_evidence(&r).map_err(|e|e.to_string())
                            });
                            match result{Ok(())=>{self.message=Some("Saved. Earlier assertions retained.".into());},Err(e)=>self.message=Some(format!("Not saved: {e}"))}
                        }
                    });
                    if self.message.as_deref()==Some("Saved. Earlier assertions retained."){self.draft=None;}
                    else if track(ui.button("Discard draft"),"jurisdiction:discard").clicked(){self.draft=None;self.message=None;}
                }
            }
            if let Some(message)=&self.message{ui.add(egui::Label::new(message).wrap());}
        });
    }
}
pub(super) fn show_event_candidates(
    ui: &mut egui::Ui,
    event: &kinforge_core::models::Event,
    saved: &[kinforge_core::models::JurisdictionRecord],
) {
    use kinforge_core::models::DateMatch;
    let rows: Vec<_> = saved
        .iter()
        .filter_map(|r| {
            if event.place_id.as_ref() != Some(&r.place_id) {
                return None;
            }
            let m = r.date_match(event.date.as_ref());
            (m != DateMatch::Outside).then_some((r, m))
        })
        .collect();
    ui.push_id(event.id.as_str(),|ui|{
        ui.collapsing(format!("Event-date jurisdiction candidates ({})",rows.len()),|ui|{
            ui.small("Recorded date bounds are not proof of a jurisdiction. Conflicting records remain separate; approximate or unknown dates do not exclude candidates.");
            if rows.is_empty(){ui.label("No saved candidate overlaps the recorded date bounds; jurisdiction unknown.");}
            for (r,m) in rows{
                let label=match m{
                    DateMatch::CoversRecordedBounds=>"Covers recorded date bounds",
                    DateMatch::OverlapsRecordedBounds=>"Partial/open-ended overlap",
                    DateMatch::ApproximateAnchor=>"Approximate date; no exclusion",
                    DateMatch::UnresolvedDate=>"Date unresolved; no exclusion",
                    DateMatch::Outside=>unreachable!(),
                };
                ui.separator();ui.strong(format!("{}: {}",r.category,r.name));ui.label(label);
                ui.label(format!("{} to {}",r.from,r.to));ui.add(egui::Label::new(&r.provenance).wrap());
            }
        });
    });
}
