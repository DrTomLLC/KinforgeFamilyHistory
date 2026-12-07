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
