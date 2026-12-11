//! Read-only exact-place inspection; actions retain stable place/event identities.
use super::*;
use kinforge_core::{KinforgeError, KinforgeResult};

pub(super) struct Usage {
    pub(super) place: Place,
    pub(super) parent: Option<Place>,
    pub(super) children: Vec<Place>,
    pub(super) duplicates: Vec<Place>,
    pub(super) events: Vec<Event>,
    pub(super) jurisdictions: Vec<JurisdictionRecord>,
    token: (u64, i64),
}

impl Usage {
    pub(super) fn capture(app: &Application, id: &PlaceId) -> KinforgeResult<Self> {
        let db = app.database();
        let token = db.change_token()?;
        let mut result = db.atomic(|| {
            let places = db.list_places()?;
            let place = places
                .iter()
                .find(|p| &p.id == id)
                .cloned()
                .ok_or_else(|| {
                    KinforgeError::Validation("Selected place no longer exists".into())
                })?;
            let parent = places
                .iter()
                .find(|p| Some(&p.id) == place.parent_id.as_ref())
                .cloned();
            let mut duplicates: Vec<_> = places
                .iter()
                .filter(|p| {
                    p.id != place.id
                        && p.name == place.name
                        && p.latitude == place.latitude
                        && p.longitude == place.longitude
                        && p.parent_id == place.parent_id
                })
                .cloned()
                .collect();
            duplicates.sort_by_key(|p| p.id.as_str());
            let mut children: Vec<_> = places
                .into_iter()
                .filter(|p| p.parent_id.as_ref() == Some(id))
                .collect();
            children.sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.id.as_str().cmp(&b.id.as_str()))
            });
            let mut events = db.list_events_for_place(id)?;
            event_order::sort_events(&mut events);
            let jurisdictions = db
                .list_jurisdictions()?
                .into_iter()
                .filter(|r| &r.place_id == id)
                .collect();

            Ok(Self {
                place,
                parent,
                children,
                duplicates,
                events,
                jurisdictions,
                token,
            })
        })?;
        let after = db.change_token()?;
        if after != token {
            return Err(KinforgeError::Validation(
                "Library changed while reading place; refresh the inspection".into(),
            ));
        }
        result.token = after;
        Ok(result)
    }

    pub(super) fn current(&self, app: &Application) -> bool {
        app.database()
            .change_token()
            .is_ok_and(|token| token == self.token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_place_usage_distinguishes_same_names_and_descendant_events() {
        let app = Application::open_in_memory().unwrap();
        let db = app.database();
        let country = Place::new("Country");
        let mut town = Place::new("Town");
        town.parent_id = Some(country.id.clone());
        let mut village = Place::new("Village");
        village.parent_id = Some(town.id.clone());
        let other = Place::new("Town");
        for place in [&country, &town, &village, &other] {
            db.insert_place(place).unwrap();
        }
        let person = Person::new(Sex::Unknown);
        db.insert_person(&person).unwrap();
        let mut exact = Event::new(EventType::Birth, person.id.clone());
        exact.place_id = Some(town.id.clone());
        let mut child = Event::new(EventType::Residence, person.id.clone());
        child.place_id = Some(village.id.clone());
        let mut unrelated = Event::new(EventType::Death, person.id.clone());
        unrelated.place_id = Some(other.id.clone());
        for event in [&exact, &child, &unrelated] {
            db.insert_event(event).unwrap();
        }
        let usage = Usage::capture(&app, &town.id).unwrap();
        assert_eq!(usage.place, town);
        assert_eq!(usage.parent.as_ref(), Some(&country));
        assert_eq!(usage.children, vec![village]);
        assert_eq!(usage.events, vec![exact.clone()]);
        assert!(usage.current(&app));
        assert_eq!(
            Usage::capture(&app, &other.id).unwrap().events,
            vec![unrelated]
        );
        exact.place_id = Some(country.id.clone());
        db.update_event(&exact).unwrap();
        assert!(!usage.current(&app));
        assert!(Usage::capture(&app, &town.id).unwrap().events.is_empty());
        assert_eq!(
            Usage::capture(&app, &country.id).unwrap().events,
            vec![exact]
        );
    }
}
