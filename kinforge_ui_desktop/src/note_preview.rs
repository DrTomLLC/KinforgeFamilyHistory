/// Keep search previews at most 60 Unicode scalar values without splitting UTF-8.
pub(crate) fn note_preview(notes: &str) -> String {
    let mut chars = notes.chars();
    let mut preview: String = chars.by_ref().take(60).collect();
    if chars.next().is_some() {
        preview.pop();
        preview.push('…');
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_preview_never_slices_inside_historical_unicode_text() {
        let text = format!("{}éßü — archive note", "a".repeat(58));
        assert_eq!(note_preview(&text), format!("{}é…", "a".repeat(58)));
        let text = "祖先".repeat(40);
        let preview = note_preview(&text);
        assert_eq!(preview.chars().count(), 60);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn note_preview_preserves_short_and_exact_limit_text() {
        for text in ["", "Église — Müller", &"é".repeat(60)] {
            assert_eq!(note_preview(text), text);
        }
        assert_eq!(
            note_preview(&"a".repeat(61)),
            format!("{}…", "a".repeat(59))
        );
    }
}
