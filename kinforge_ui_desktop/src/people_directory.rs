//! Indexed, read-only presentation of the current in-memory people library.
//! Rebuild only when filters or the library revision change, not on every frame.
use eframe::egui;
use kinforge_core::models::{Person, PersonId, RecordedNameSearch, Sex};
use std::cmp::Reverse;

/// Copy only the exact identifier of the explicitly selected record.
pub(crate) fn copy_person_id(ui: &mut egui::Ui, id: &PersonId) -> egui::Response {
    let response = ui
        .small_button("Copy person ID")
        .on_hover_text(format!("Copy exact record identifier: {id}"));
    if response.clicked() {
        ui.ctx().copy_text(id.to_string());
    }
    response
}

/// Positions in the current filtered, sorted result set, not database indices.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ListNavigation {
    pub(crate) position: Option<usize>,
    pub(crate) previous: Option<usize>,
    pub(crate) next: Option<usize>,
}
impl ListNavigation {
    pub(crate) fn new(people: &[Person], rows: &[usize], selected: Option<&PersonId>) -> Self {
        let position = selected.and_then(|id| rows.iter().position(|&i| &people[i].id == id));
        let previous = position.and_then(|i| i.checked_sub(1));
        let next = match (selected, position) {
            (_, Some(i)) if i + 1 < rows.len() => Some(i + 1),
            (None, _) if !rows.is_empty() => Some(0),
            _ => None,
        };
        Self {
            position,
            previous,
            next,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Order {
    #[default]
    Library,
    SurnameAscending,
    SurnameDescending,
    GivenAscending,
    GivenDescending,
}

impl Order {
    const ALL: [Self; 5] = [
        Self::Library,
        Self::SurnameAscending,
        Self::SurnameDescending,
        Self::GivenAscending,
        Self::GivenDescending,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Library => "Library order",
            Self::SurnameAscending => "Surname A–Z",
            Self::SurnameDescending => "Surname Z–A",
            Self::GivenAscending => "Given name A–Z",
            Self::GivenDescending => "Given name Z–A",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SexFilter {
    #[default]
    All,
    Male,
    Female,
    Unknown,
}
impl SexFilter {
    const ALL: [Self; 4] = [Self::All, Self::Male, Self::Female, Self::Unknown];
    fn label(self) -> &'static str {
        match self {
            Self::All => "All recorded sexes",
            Self::Male => "Male",
            Self::Female => "Female",
            Self::Unknown => "Unknown",
        }
    }
    fn matches(self, sex: &Sex) -> bool {
        matches!(
            (self, sex),
            (Self::All, _)
                | (Self::Male, Sex::Male)
                | (Self::Female, Sex::Female)
                | (Self::Unknown, Sex::Unknown)
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum NameFilter {
    #[default]
    All,
    Named,
    Unnamed,
}
impl NameFilter {
    const ALL: [Self; 3] = [Self::All, Self::Named, Self::Unnamed];
    fn label(self) -> &'static str {
        match self {
            Self::All => "All name records",
            Self::Named => "Named individuals",
            Self::Unnamed => "Unnamed individuals",
        }
    }
    fn matches(self, person: &Person) -> bool {
        let named = person.names.iter().any(|name| {
            [name.given.as_deref(), name.surname.as_deref()]
                .into_iter()
                .flatten()
                .any(|part| !part.trim().is_empty())
        });
        match self {
            Self::All => true,
            Self::Named => named,
            Self::Unnamed => !named,
        }
    }
}

#[derive(PartialEq, Eq)]
struct CacheKey {
    query: String,
    order: Order,
    sex: SexFilter,
    name: NameFilter,
}

#[derive(Default)]
pub(crate) struct Directory {
    pub(crate) order: Order,
    pub(crate) sex: SexFilter,
    pub(crate) name: NameFilter,
    cache: Option<CacheKey>,
    rows: Vec<usize>,
}

impl Directory {
    pub(crate) fn invalidate(&mut self) {
        self.cache = None;
        self.rows.clear();
    }

    pub(crate) fn has_filters(&self, query: &str) -> bool {
        !query.is_empty() || self.sex != SexFilter::All || self.name != NameFilter::All
    }

    pub(crate) fn clear_filters(&mut self, query: &mut String) {
        self.sex = SexFilter::All;
        self.name = NameFilter::All;
        query.clear();
        self.invalidate();
    }

    /// Focus an exact record, removing directory filters but preserving sort order.
    pub(crate) fn focus_person(&mut self, query: &mut String, id: &PersonId) {
        self.sex = SexFilter::All;
        self.name = NameFilter::All;
        *query = format!("id:{id}");
        self.invalidate();
    }

    pub(crate) fn controls(&mut self, ui: &mut egui::Ui, query: &mut String) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("people_directory_order")
                .selected_text(self.order.label())
                .width(125.0)
                .show_ui(ui, |ui| {
                    for order in Order::ALL {
                        ui.selectable_value(&mut self.order, order, order.label());
                    }
                });
            let active =
                usize::from(self.sex != SexFilter::All) + usize::from(self.name != NameFilter::All);
            let label = if active == 0 {
                "Filters".to_owned()
            } else {
                format!("Filters ({active})")
            };
            ui.menu_button(label, |ui| {
                ui.label("Recorded sex");
                for filter in SexFilter::ALL {
                    ui.selectable_value(&mut self.sex, filter, filter.label());
                }
                ui.separator();
                ui.label("Name availability");
                for filter in NameFilter::ALL {
                    ui.selectable_value(&mut self.name, filter, filter.label());
                }
                ui.separator();
                if ui
                    .button("Reset directory search, sort and filters")
                    .clicked()
                {
                    *self = Self::default();
                    query.clear();
                    ui.close();
                }
            });
        });
    }

    /// Indices are stable within the current people vector. Call invalidate
    /// whenever the vector is replaced, including a same-length refresh.
    pub(crate) fn indices(&mut self, people: &[Person], query: &str) -> &[usize] {
        if self.cache.as_ref().is_some_and(|key| {
            key.query == query
                && key.order == self.order
                && key.sex == self.sex
                && key.name == self.name
        }) {
            return &self.rows;
        }
        let trimmed = query.trim();
        let explicit_id = trimmed
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("id:"));
        let id_query = if explicit_id {
            trimmed[3..].trim()
        } else {
            trimmed
        };
        let exact_id = PersonId::from_str(id_query).ok();
        let search = RecordedNameSearch::new(query);
        self.rows.clear();
        self.rows
            .extend(people.iter().enumerate().filter_map(|(index, person)| {
                (self.sex.matches(&person.sex)
                    && self.name.matches(person)
                    && match &exact_id {
                        Some(id) => person.id == *id,
                        None if explicit_id => false,
                        None => {
                            search.is_empty()
                                || person.names.iter().any(|name| search.matches(name))
                        }
                    })
                .then_some(index)
            }));
        // Missing primary sort fields remain last in both directions. Ties
        // use the exact identifier, never a name-based identity inference.
        let by_given = matches!(self.order, Order::GivenAscending | Order::GivenDescending);
        let key = |index: &usize| {
            let person = &people[*index];
            let given = person
                .primary_name()
                .and_then(|name| name.given.as_deref())
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let surname = person
                .primary_name()
                .and_then(|name| name.surname.as_deref())
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            let (primary, secondary) = if by_given {
                (given, surname)
            } else {
                (surname, given)
            };
            (primary.is_empty(), primary, secondary, person.id.as_str())
        };
        match self.order {
            Order::Library => {}
            Order::SurnameAscending | Order::GivenAscending => self.rows.sort_by_cached_key(key),
            Order::SurnameDescending | Order::GivenDescending => {
                self.rows.sort_by_cached_key(|index| {
                    let (missing, primary, secondary, id) = key(index);
                    (missing, Reverse(primary), Reverse(secondary), id)
                })
            }
        }
        self.cache = Some(CacheKey {
            query: query.to_owned(),
            order: self.order,
            sex: self.sex,
            name: self.name,
        });
        &self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kinforge_core::models::{NameType, PersonName};

    fn name(given: &str, surname: &str, kind: NameType) -> PersonName {
        PersonName {
            given: Some(given.into()),
            surname: Some(surname.into()),
            name_type: kind,
            prefix: None,
            suffix: None,
        }
    }
    fn person(given: &str, surname: &str, sex: Sex) -> Person {
        let mut person = Person::new(sex);
        person.names.push(name(given, surname, NameType::Birth));
        person
    }

    #[test]
    fn sort_is_stable_and_missing_names_stay_last() {
        let people = [
            person("Alice", "Zulu", Sex::Female),
            person("Zoe", "alpha", Sex::Female),
            Person::new(Sex::Unknown),
            person("Zoe", "alpha", Sex::Male),
        ];
        let mut directory = Directory::default();
        assert_eq!(directory.indices(&people, ""), &[0, 1, 2, 3]);
        let (first, second) = if people[1].id.as_str() < people[3].id.as_str() {
            (1, 3)
        } else {
            (3, 1)
        };
        directory.order = Order::SurnameAscending;
        assert_eq!(directory.indices(&people, ""), &[first, second, 0, 2]);
        directory.order = Order::SurnameDescending;
        assert_eq!(directory.indices(&people, ""), &[0, first, second, 2]);
        directory.order = Order::GivenAscending;
        assert_eq!(directory.indices(&people, ""), &[0, first, second, 2]);
        directory.order = Order::GivenDescending;
        assert_eq!(directory.indices(&people, ""), &[first, second, 0, 2]);
    }

    #[test]
    fn copy_id_control_emits_only_explicitly_clicked_record_id() {
        let people = [
            person("Same", "Name", Sex::Unknown),
            person("Same", "Name", Sex::Unknown),
            Person::new(Sex::Unknown),
        ];
        let ctx = egui::Context::default();
        for index in [1, 2] {
            let mut rect = egui::Rect::NOTHING;
            let mut render = |events| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(640., 480.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        rect = copy_person_id(ui, &people[index].id).rect;
                    },
                )
            };
            let idle = render(vec![]);
            assert!(idle.platform_output.commands.is_empty());
            // The button is in the root layout at the same position each frame.
            let pos = rect.center();
            let render = |events| {
                ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(640., 480.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let _ = copy_person_id(ui, &people[index].id);
                    },
                )
            };
            let _ = render(vec![egui::Event::PointerMoved(pos)]);
            let press = render(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert!(press.platform_output.commands.is_empty());
            let release = render(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            assert_eq!(
                release.platform_output.commands,
                vec![egui::OutputCommand::CopyText(people[index].id.to_string())]
            );
        }
    }

    #[test]
    fn navigation_uses_filtered_order_and_exact_identity_without_wrapping() {
        let people = [
            person("Same", "Name", Sex::Female),
            person("Same", "Name", Sex::Female),
            person("Other", "Name", Sex::Male),
            Person::new(Sex::Unknown),
        ];
        let rows = [3, 1, 0];
        let nav = |id| ListNavigation::new(&people, &rows, id);
        assert_eq!(
            nav(None),
            ListNavigation {
                position: None,
                previous: None,
                next: Some(0)
            }
        );
        assert_eq!(
            nav(Some(&people[3].id)),
            ListNavigation {
                position: Some(0),
                previous: None,
                next: Some(1)
            }
        );
        assert_eq!(
            nav(Some(&people[1].id)),
            ListNavigation {
                position: Some(1),
                previous: Some(0),
                next: Some(2)
            }
        );
        assert_eq!(
            nav(Some(&people[0].id)),
            ListNavigation {
                position: Some(2),
                previous: Some(1),
                next: None
            }
        );
        assert_eq!(
            nav(Some(&people[2].id)),
            ListNavigation {
                position: None,
                previous: None,
                next: None
            }
        );
        assert_eq!(
            ListNavigation::new(&people, &[], None),
            ListNavigation {
                position: None,
                previous: None,
                next: None
            }
        );
    }

    #[test]
    fn clearing_directory_filters_preserves_order_and_invalidates_cached_results() {
        let people = [
            person("Zoe", "Name", Sex::Female),
            person("Amy", "Name", Sex::Male),
        ];
        let mut directory = Directory {
            order: Order::GivenAscending,
            sex: SexFilter::Female,
            name: NameFilter::Named,
            ..Default::default()
        };
        let mut query = "Zoe".to_owned();
        assert!(directory.has_filters(&query));
        assert_eq!(directory.indices(&people, &query), &[0]);
        directory.clear_filters(&mut query);
        assert!(!directory.has_filters(&query));
        assert_eq!(directory.order, Order::GivenAscending);
        assert_eq!(directory.indices(&people, &query), &[1, 0]);
    }

    #[test]
    fn focus_person_removes_conflicting_filters_but_keeps_sort_order() {
        let people = [
            person("Same", "Name", Sex::Female),
            person("Same", "Name", Sex::Female),
            Person::new(Sex::Unknown),
        ];
        let mut directory = Directory {
            order: Order::SurnameDescending,
            sex: SexFilter::Male,
            name: NameFilter::Named,
            ..Default::default()
        };
        let mut query = "unrelated".to_owned();
        assert!(directory.indices(&people, &query).is_empty());
        directory.focus_person(&mut query, &people[2].id);
        assert_eq!(directory.order, Order::SurnameDescending);
        assert_eq!(directory.sex, SexFilter::All);
        assert_eq!(directory.name, NameFilter::All);
        assert_eq!(query, format!("id:{}", people[2].id));
        assert_eq!(directory.indices(&people, &query), &[2]);
        directory.focus_person(&mut query, &people[1].id);
        assert_eq!(directory.indices(&people, &query), &[1]);
    }

    #[test]
    fn exact_id_search_distinguishes_duplicates_and_unnamed_records() {
        let people = [
            person("Anna", "Schmidt", Sex::Female),
            person("Anna", "Schmidt", Sex::Female),
            Person::new(Sex::Unknown),
            person("id:", "invalid", Sex::Male),
        ];
        let mut directory = Directory::default();
        assert_eq!(directory.indices(&people, "Anna Schmidt"), &[0, 1]);
        let id = people[1].id.as_str();
        assert_eq!(directory.indices(&people, &id), &[1]);
        assert_eq!(
            directory.indices(&people, &format!(" ID: {} ", id.to_uppercase())),
            &[1]
        );
        assert_eq!(
            directory.indices(&people, &format!("id:{}", people[2].id)),
            &[2]
        );
        assert!(directory.indices(&people, "id:invalid").is_empty());
        assert!(directory.indices(&people, "id:").is_empty());
        assert!(directory
            .indices(&people, &format!("id:{}", &id[..8]))
            .is_empty());
        assert!(directory
            .indices(&people, &PersonId::new().as_str())
            .is_empty());
        directory.sex = SexFilter::Male;
        assert!(directory.indices(&people, &id).is_empty());
        directory.sex = SexFilter::All;
        directory.name = NameFilter::Unnamed;
        assert!(directory.indices(&people, &id).is_empty());
        assert_eq!(directory.indices(&people, &people[2].id.as_str()), &[2]);
        directory.name = NameFilter::All;
        assert_eq!(directory.indices(&people, "Anna Schmidt"), &[0, 1]);
    }

    #[test]
    fn combine_name_variant_sex_and_availability_without_merging_people() {
        let mut a = person("Anna", "Müller", Sex::Female);
        a.names.push(name("Anna", "Schmidt", NameType::Married));
        let b = person("Anna", "Schmidt", Sex::Male);
        let mut people = vec![a, b, Person::new(Sex::Unknown)];
        let mut directory = Directory::default();
        assert_eq!(directory.indices(&people, "Anna Schmidt"), &[0, 1]);
        directory.sex = SexFilter::Female;
        assert_eq!(directory.indices(&people, "anna schmidt"), &[0]);
        assert!(directory.indices(&people, "Müller Schmidt").is_empty());
        assert!(directory.indices(&people, "Muller").is_empty());
        directory.sex = SexFilter::Unknown;
        directory.name = NameFilter::Unnamed;
        assert_eq!(directory.indices(&people, ""), &[2]);
        // A same-length library refresh must invalidate the cache.
        people[2].names.push(name("New", "Record", NameType::Birth));
        directory.invalidate();
        assert!(directory.indices(&people, "").is_empty());
        directory.name = NameFilter::Named;
        assert_eq!(directory.indices(&people, ""), &[2]);
    }
}
