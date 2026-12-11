//! A read-only index of verbatim repository descriptions in source records.
//! Matching descriptions are not evidence of a shared repository identity.
use kinforge_core::models::{Source, SourceId};
use std::collections::BTreeMap;

pub(super) struct Group<'a> {
    pub(super) description: Option<&'a str>,
    pub(super) sources: Vec<&'a Source>,
}

pub(super) fn groups<'a>(sources: &'a [Source], query: &str) -> Vec<Group<'a>> {
    let query = query.trim().to_lowercase();
    let mut groups: BTreeMap<Option<&str>, Vec<&Source>> = BTreeMap::new();
    for source in sources {
        let description = source.repository.as_deref();
        let searchable = description.unwrap_or("No repository recorded");
        if searchable.to_lowercase().contains(&query) {
            groups.entry(description).or_default().push(source);
        }
    }
    groups
        .into_iter()
        .map(|(description, mut sources)| {
            sources.sort_by(|a, b| {
                a.title
                    .cmp(&b.title)
                    .then_with(|| a.id.as_str().cmp(&b.id.as_str()))
            });
            Group {
                description,
                sources,
            }
        })
        .collect()
}

pub(super) fn matches(source: &Source, filter: &Option<Option<String>>) -> bool {
    filter
        .as_ref()
        .is_none_or(|value| &source.repository == value)
}

pub(super) fn source_id_query(query: &str) -> Option<Option<SourceId>> {
    let query = query.trim();
    if query
        .get(..3)
        .is_some_and(|p| p.eq_ignore_ascii_case("id:"))
    {
        Some(SourceId::from_str(query[3..].trim()).ok())
    } else {
        SourceId::from_str(query).ok().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_repository_groups_preserve_multiline_descriptions_and_distinct_sources() {
        let mut a = Source::new("Same title");
        a.repository = Some("Archive A\nADDR: 12 Main St\nCITY: Town".into());
        let mut b = a.clone();
        b.id = SourceId::new();
        let mut c = Source::new("Another source");
        c.repository = Some("Archive A\nADDR: 14 Main St\nCITY: Town".into());
        let d = Source::new("Unrecorded");
        let records = vec![a.clone(), b.clone(), c.clone(), d.clone()];
        let all = groups(&records, "");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].sources, vec![&d]);
        let matches_by_address = groups(&records, "12 MAIN");
        assert_eq!(matches_by_address.len(), 1);
        let group = &matches_by_address[0];
        assert_eq!(group.description, a.repository.as_deref());
        assert_eq!(group.sources.len(), 2);
        assert!(group.sources.contains(&&a) && group.sources.contains(&&b));
        assert!(matches(&a, &Some(a.repository.clone())));
        assert!(!matches(&c, &Some(a.repository.clone())));
        assert!(matches(&d, &Some(None)));
        assert_eq!(source_id_query(&format!("ID: {}", b.id)), Some(Some(b.id)));
        assert_eq!(source_id_query("id: bad"), Some(None));
    }
}
