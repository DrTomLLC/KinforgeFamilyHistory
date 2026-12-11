//! Cached place directory. Search normalization never modifies recorded names.
use kinforge_app::Application;
use kinforge_core::{
    models::{JurisdictionRecord, LocalityAssertion, LocalityValue, Place, PlaceId},
    KinforgeError, KinforgeResult,
};
use std::collections::{HashMap, HashSet};

pub(super) struct Entry {
    pub(super) place: Place,
    pub(super) label: String,
    search_label: String,
    search_name: String,
    jurisdictions: Vec<(JurisdictionRecord, String)>,
    aliases: Vec<(LocalityAssertion, String)>,
}

#[derive(Default)]
pub(super) struct Directory {
    token: Option<(u64, i64)>,
    pub(super) entries: Vec<Entry>,
    query: Option<(String, bool)>,
    pub(super) filtered: Vec<usize>,
}

// Case and punctuation/spacing tolerant only. Do not strip accents, translate,
// expand abbreviations, or infer equivalence between historical identities.
fn search_key(value: &str) -> String {
    let mut result = String::new();
    let mut separator = false;
    for c in value.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            if separator && !result.is_empty() {
                result.push(' ');
            }
            separator = false;
            result.push(c);
        } else {
            separator = true;
        }
    }
    result
}

/// Explicit evidence search is distinct from recorded-name similarity.
fn jurisdiction_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let prefix = "jurisdiction:";
    raw.get(..prefix.len())
        .filter(|p| p.eq_ignore_ascii_case(prefix))
        .map(|_| search_key(&raw[prefix.len()..]))
}

fn alias_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let prefix = "alias:";
    raw.get(..prefix.len())
        .filter(|p| p.eq_ignore_ascii_case(prefix))
        .map(|_| search_key(&raw[prefix.len()..]))
}

impl Entry {
    pub(super) fn alias_matches(&self, raw: &str) -> Vec<&LocalityAssertion> {
        let Some(key) = alias_key(raw).filter(|key| !key.is_empty()) else {
            return Vec::new();
        };
        self.aliases
            .iter()
            .filter(|(_, name)| name.contains(&key))
            .map(|(record, _)| record)
            .collect()
    }
    pub(super) fn jurisdiction_matches(&self, raw: &str) -> Vec<&JurisdictionRecord> {
        let Some(key) = jurisdiction_key(raw).filter(|key| !key.is_empty()) else {
            return Vec::new();
        };
        self.jurisdictions
            .iter()
            .filter(|(_, normalized)| normalized.contains(&key))
            .map(|(record, _)| record)
            .collect()
    }
}

impl Directory {
    pub(super) fn refresh(&mut self, app: &Application) -> KinforgeResult<()> {
        let db = app.database();
        let token = db.change_token()?;
        if self.token == Some(token) {
            return Ok(());
        }
        let (places, records, assertions) = db.atomic(|| {
            Ok((
                db.list_places()?,
                db.list_jurisdictions()?,
                db.list_locality_assertions()?,
            ))
        })?;
        let mut aliases: HashMap<_, Vec<_>> = HashMap::new();
        for record in assertions {
            if let LocalityValue::Name { text, .. } = &record.value {
                let key = search_key(text);
                aliases
                    .entry(record.place_id.clone())
                    .or_default()
                    .push((record, key));
            }
        }
        let mut jurisdiction_map: HashMap<_, Vec<_>> = HashMap::new();
        for record in records {
            let key = search_key(&record.name);
            jurisdiction_map
                .entry(record.place_id.clone())
                .or_default()
                .push((record, key));
        }
        if db.change_token()? != token {
            return Err(KinforgeError::Validation(
                "Library changed while loading places; retry".into(),
            ));
        }
        let by_id: HashMap<_, _> = places.iter().map(|p| (&p.id, p)).collect();
        let mut entries = Vec::with_capacity(places.len());
        for place in &places {
            let mut parts = Vec::new();
            let mut seen = HashSet::new();
            let mut next = Some(&place.id);
            while let Some(id) = next {
                if !seen.insert(id) {
                    parts.push("[cycle]".into());
                    break;
                }
                match by_id.get(id) {
                    Some(p) => {
                        parts.push(p.name.clone());
                        next = p.parent_id.as_ref();
                    }
                    None => {
                        parts.push(format!("[missing {id}]"));
                        break;
                    }
                }
            }
            let label = parts.join(", ");
            entries.push(Entry {
                place: place.clone(),
                search_label: search_key(&label),
                search_name: search_key(&place.name),
                label,
                jurisdictions: jurisdiction_map.remove(&place.id).unwrap_or_default(),
                aliases: aliases.remove(&place.id).unwrap_or_default(),
            });
        }
        self.entries = entries;
        self.token = Some(token);
        self.query = None;
        Ok(())
    }

    pub(super) fn filter(&mut self, raw: &str, name_only: bool) {
        if self
            .query
            .as_ref()
            .is_some_and(|(q, n)| q == raw && *n == name_only)
        {
            return;
        }
        let trimmed = raw.trim();
        let explicit = trimmed
            .get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case("id:"));
        let id = PlaceId::from_str(if explicit {
            trimmed[3..].trim()
        } else {
            trimmed
        })
        .ok();
        let key = search_key(trimmed);
        let jurisdiction = jurisdiction_key(trimmed);
        let alias = alias_key(trimmed);
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let matched = if let Some(id) = &id {
                    &e.place.id == id
                } else if explicit {
                    false
                } else if let Some(key) = &alias {
                    !key.is_empty() && e.aliases.iter().any(|(_, name)| name.contains(key))
                } else if let Some(key) = &jurisdiction {
                    !key.is_empty() && e.jurisdictions.iter().any(|(_, name)| name.contains(key))
                } else if trimmed.is_empty() {
                    true
                } else if key.is_empty() {
                    false
                } else if name_only {
                    e.search_name == key
                } else {
                    e.search_label.contains(&key)
                };
                matched.then_some(i)
            })
            .collect();
        self.query = Some((raw.to_owned(), name_only));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variant_search_keeps_exact_identities_and_refreshes_after_edits() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let region = Place::new("Region");
        let mut a = Place::new("St.  Mary");
        a.parent_id = Some(region.id.clone());
        let b = Place::new("ST MARY");
        let mut child = Place::new("Village");
        child.parent_id = Some(a.id.clone());
        for p in [&region, &a, &b, &child] {
            db.insert_place(p).unwrap();
        }
        let token = db.change_token().unwrap();
        let mut d = Directory::default();
        d.refresh(&app).unwrap();
        d.filter("st-mary", true);
        assert_eq!(d.filtered.len(), 2);
        assert!(d.filtered.iter().any(|&i| d.entries[i].place == a));
        assert!(d.filtered.iter().any(|&i| d.entries[i].place == b));
        d.filter("st-mary", false);
        assert_eq!(d.filtered.len(), 3);
        d.filter(&format!("ID: {}", child.id), false);
        assert_eq!(d.filtered.len(), 1);
        assert_eq!(d.entries[d.filtered[0]].place, child);
        d.filter("id: invalid", false);
        assert!(d.filtered.is_empty());
        d.filter("---", false);
        assert!(d.filtered.is_empty());
        assert_eq!(db.change_token().unwrap(), token);
        a.name = "Revised recorded name".into();
        db.update_place(&a).unwrap();
        d.refresh(&app).unwrap();
        d.filter("st-mary", true);
        assert_eq!(d.filtered.len(), 1);
        assert_eq!(d.entries[d.filtered[0]].place, b);
        d.filter("village revised recorded name", false);
        assert_eq!(d.filtered.len(), 1);
        assert_eq!(
            d.entries[d.filtered[0]].label,
            "Village, Revised recorded name, Region"
        );
    }

    #[test]
    fn jurisdiction_search_keeps_competing_assertions_and_exact_places() {
        use kinforge_core::{calendar::CivilDate, models::JurisdictionId};
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let one = Place::new("Current locality");
        let other = Place::new("Current locality");
        db.insert_place(&one).unwrap();
        db.insert_place(&other).unwrap();
        let from = CivilDate::parse_iso("1800-01-01").unwrap();
        let to = CivilDate::parse_iso("1850-12-31").unwrap();
        let first = JurisdictionRecord {
            id: JurisdictionId::new(),
            place_id: one.id.clone(),
            from,
            to,
            category: "Civil".into(),
            name: "Ancienne région".into(),
            provenance: "Synthetic register A".into(),
        };
        let mut competing = first.clone();
        competing.id = JurisdictionId::new();
        competing.provenance = "Synthetic register B".into();
        db.insert_jurisdiction(&first).unwrap();
        db.insert_jurisdiction(&competing).unwrap();
        let token = db.change_token().unwrap();
        let mut d = Directory::default();
        d.refresh(&app).unwrap();
        d.filter("JURISDICTION: ancienne-région", false);
        assert_eq!(d.filtered.len(), 1);
        let entry = &d.entries[d.filtered[0]];
        assert_eq!(entry.place, one);
        let matches = entry.jurisdiction_matches("jurisdiction: ancienne");
        assert_eq!(matches.len(), 2);
        assert!(matches.contains(&&first));
        assert!(matches.contains(&&competing));
        d.filter("ancienne", false);
        assert!(d.filtered.is_empty());
        d.filter("jurisdiction: ---", false);
        assert!(d.filtered.is_empty());
        d.filter("Current locality", true);
        assert_eq!(d.filtered.len(), 2);
        assert_eq!(db.change_token().unwrap(), token);
        let mut new = first;
        new.id = JurisdictionId::new();
        new.place_id = other.id.clone();
        db.insert_jurisdiction(&new).unwrap();
        d.refresh(&app).unwrap();
        d.filter("jurisdiction: ancienne", false);
        assert_eq!(d.filtered.len(), 2);
    }
}
