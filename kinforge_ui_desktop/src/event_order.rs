use kinforge_core::models::{Event, EventDate};

pub(crate) fn sort_events(events: &mut [Event]) {
    events.sort_by_cached_key(|e| {
        let anchor = e
            .date
            .as_ref()
            .and_then(EventDate::search_bounds)
            .and_then(|(a, b)| a.or(b));
        (anchor.is_none(), anchor, e.id.as_str())
    });
}
