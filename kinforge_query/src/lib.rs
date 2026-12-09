use kinforge_core::{models::*, KinforgeError, KinforgeResult};
use kinforge_storage::Database;

// ── Person query ──────────────────────────────────────────────────────────────

/// Fluent filter for querying people.
#[derive(Default)]
pub struct PersonQuery {
    pub name_contains: Option<String>,
    pub given_contains: Option<String>,
    pub surname_contains: Option<String>,
    pub sex: Option<Sex>,
}

impl PersonQuery {
    pub fn new() -> Self {
        Self::default()
    }

    /// Match people whose given or surname contains `s`.
    pub fn name_contains(mut self, s: impl Into<String>) -> Self {
        self.name_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn given_contains(mut self, s: impl Into<String>) -> Self {
        self.given_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn surname_contains(mut self, s: impl Into<String>) -> Self {
        self.surname_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn sex(mut self, sex: Sex) -> Self {
        self.sex = Some(sex);
        self
    }

    pub fn run(&self, db: &Database) -> KinforgeResult<Vec<Person>> {
        // If we have a name filter, use storage-level SQL search for efficiency
        let candidates = if let Some(ref q) = self.name_contains {
            db.search_people(q)?
        } else {
            db.list_people()?
        };

        let search = RecordedNameSearch::new(self.name_contains.as_deref().unwrap_or(""));
        let given = self
            .given_contains
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let surname = self
            .surname_contains
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_lowercase();
        Ok(candidates
            .into_iter()
            .filter(|person| {
                if self.sex.as_ref().is_some_and(|sex| sex != &person.sex) {
                    return false;
                }
                if search.is_empty() && given.is_empty() && surname.is_empty() {
                    return true;
                }
                person.names.iter().any(|name| {
                    search.matches(name)
                        && (given.is_empty()
                            || name
                                .given
                                .as_ref()
                                .is_some_and(|part| part.to_lowercase().contains(&given)))
                        && (surname.is_empty()
                            || name
                                .surname
                                .as_ref()
                                .is_some_and(|part| part.to_lowercase().contains(&surname)))
                })
            })
            .collect())
    }
}

// ── Event query ───────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct EventQuery {
    pub person_id: Option<PersonId>,
    pub event_type: Option<EventType>,
    pub place_name_contains: Option<String>,
    pub from_year: Option<i32>,
    pub to_year: Option<i32>,
}

impl EventQuery {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_person(mut self, id: PersonId) -> Self {
        self.person_id = Some(id);
        self
    }

    pub fn of_type(mut self, et: EventType) -> Self {
        self.event_type = Some(et);
        self
    }

    pub fn place_contains(mut self, s: impl Into<String>) -> Self {
        self.place_name_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn from_year(mut self, year: i32) -> Self {
        self.from_year = Some(year);
        self
    }

    pub fn to_year(mut self, year: i32) -> Self {
        self.to_year = Some(year);
        self
    }

    pub fn run(&self, db: &Database) -> KinforgeResult<Vec<Event>> {
        if matches!((self.from_year,self.to_year),(Some(a),Some(b)) if a>b)
            || [self.from_year, self.to_year]
                .into_iter()
                .flatten()
                .any(|y| kinforge_core::calendar::CivilDate::from_ymd_opt(y, 1, 1).is_none())
        {
            return Err(KinforgeError::Validation("Invalid event year range".into()));
        }
        let events = if let Some(ref pid) = self.person_id {
            db.list_events_for_person(pid)?
        } else {
            db.list_all_events()?
        };

        let mut result: Vec<Event> = events
            .into_iter()
            .filter(|e| {
                if let Some(ref et) = self.event_type {
                    if &e.event_type != et {
                        return false;
                    }
                }
                // Year range filter
                (self.from_year.is_none() && self.to_year.is_none())
                    || e.date
                        .as_ref()
                        .is_some_and(|date| date.overlaps_years(self.from_year, self.to_year))
            })
            .collect();

        if let Some(ref place_filter) = self.place_name_contains {
            result.retain(|e| {
                e.place_id.as_ref().is_some_and(|pid| {
                    db.get_place(pid)
                        .map(|pl| pl.name.to_lowercase().contains(place_filter.as_str()))
                        .unwrap_or(false)
                })
            });
        }

        Ok(result)
    }
}

// ── Source query ──────────────────────────────────────────────────────────────

#[derive(Default)]
pub struct SourceQuery {
    pub title_contains: Option<String>,
    pub author_contains: Option<String>,
    pub year_range: Option<(i32, i32)>,
}

impl SourceQuery {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title_contains(mut self, s: impl Into<String>) -> Self {
        self.title_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn author_contains(mut self, s: impl Into<String>) -> Self {
        self.author_contains = Some(s.into().to_lowercase());
        self
    }

    pub fn year_range(mut self, from: i32, to: i32) -> Self {
        self.year_range = Some((from, to));
        self
    }

    pub fn run(&self, db: &Database) -> KinforgeResult<Vec<Source>> {
        let all = db.list_sources()?;
        Ok(all
            .into_iter()
            .filter(|s| {
                if let Some(ref f) = self.title_contains {
                    if !s.title.to_lowercase().contains(f.as_str()) {
                        return false;
                    }
                }
                if let Some(ref f) = self.author_contains {
                    let matches = s
                        .author
                        .as_deref()
                        .map(|a| a.to_lowercase().contains(f.as_str()))
                        .unwrap_or(false);
                    if !matches {
                        return false;
                    }
                }
                if let Some((from, to)) = self.year_range {
                    match s.year {
                        Some(y) if y >= from && y <= to => {}
                        _ => return false,
                    }
                }
                true
            })
            .collect())
    }
}

// ── Convenience function ──────────────────────────────────────────────────────

/// Quick full-text search across people names.
pub fn search_people(db: &Database, query: &str) -> KinforgeResult<Vec<Person>> {
    db.search_people(query)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_storage::Database;

    fn setup() -> Database {
        let db = Database::open_in_memory().unwrap();
        let names = [
            ("Alice", "Anderson", Sex::Female),
            ("Bob", "Baker", Sex::Male),
            ("Carol", "Anderson", Sex::Female),
        ];
        for (g, s, sex) in names {
            let mut p = Person::new(sex);
            p.names.push(PersonName {
                given: Some(g.to_string()),
                surname: Some(s.to_string()),
                name_type: NameType::Birth,
                prefix: None,
                suffix: None,
            });
            db.insert_person(&p).unwrap();
        }
        db
    }

    #[test]
    fn test_person_query_surname() {
        let db = setup();
        let results = PersonQuery::new()
            .surname_contains("Anderson")
            .run(&db)
            .unwrap();
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn combined_name_filters_require_one_recorded_variant() {
        let db = Database::open_in_memory().unwrap();
        let mut p = Person::new(Sex::Female);
        p.names.push(PersonName {
            given: Some("Ada".into()),
            surname: Some("West".into()),
            name_type: NameType::Birth,
            prefix: None,
            suffix: None,
        });
        p.names.push(PersonName {
            given: Some("Eve".into()),
            surname: Some("North".into()),
            name_type: NameType::AlsoKnownAs,
            prefix: None,
            suffix: None,
        });
        db.insert_person(&p).unwrap();
        assert!(PersonQuery::new()
            .given_contains("Ada")
            .surname_contains("North")
            .run(&db)
            .unwrap()
            .is_empty());
        assert!(PersonQuery::new()
            .name_contains("Ada")
            .surname_contains("North")
            .run(&db)
            .unwrap()
            .is_empty());
        assert_eq!(
            PersonQuery::new()
                .name_contains("North Eve")
                .given_contains("EVE")
                .surname_contains("north")
                .run(&db)
                .unwrap(),
            vec![p]
        );
    }

    #[test]
    fn test_person_query_sex() {
        let db = setup();
        let results = PersonQuery::new().sex(Sex::Male).run(&db).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].names[0].given, Some("Bob".to_string()));
    }

    #[test]
    fn test_search_people() {
        let db = setup();
        let results = search_people(&db, "ali").unwrap();
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn test_source_query() {
        let db = Database::open_in_memory().unwrap();
        let mut s1 = Source::new("1900 US Census");
        s1.year = Some(1900);
        let mut s2 = Source::new("1910 US Census");
        s2.year = Some(1910);
        let mut s3 = Source::new("Birth Register");
        s3.year = Some(1850);
        db.insert_source(&s1).unwrap();
        db.insert_source(&s2).unwrap();
        db.insert_source(&s3).unwrap();

        let results = SourceQuery::new()
            .title_contains("census")
            .run(&db)
            .unwrap();
        assert_eq!(results.len(), 2);

        let results = SourceQuery::new().year_range(1900, 1910).run(&db).unwrap();
        assert_eq!(results.len(), 2);
    }

    #[test]
    fn partial_dates_ranges_and_custom_event_types_match_correctly() {
        let db = setup();
        let person = db.list_people().unwrap().remove(0);
        let mut a = Event::new(EventType::Birth, person.id.clone());
        a.date = Some(EventDate::Verbatim("BET 1836 AND 1838".into()));
        db.insert_event(&a).unwrap();
        let mut b = Event::new(EventType::Other("Confirmation".into()), person.id.clone());
        b.date = Some(EventDate::Verbatim("1837".into()));
        db.insert_event(&b).unwrap();
        let mut c = Event::new(EventType::Other("Probate".into()), person.id.clone());
        c.date = Some(EventDate::Verbatim("DEC 1837".into()));
        db.insert_event(&c).unwrap();
        assert_eq!(
            EventQuery::new()
                .from_year(1837)
                .to_year(1837)
                .run(&db)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            EventQuery::new()
                .of_type(EventType::Other("Probate".into()))
                .run(&db)
                .unwrap(),
            vec![c]
        );
        assert!(EventQuery::new()
            .from_year(1840)
            .to_year(1830)
            .run(&db)
            .is_err());
    }
}
