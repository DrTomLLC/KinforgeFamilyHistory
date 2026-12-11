mod parser;
mod writer;

pub use parser::import_gedcom;
pub use writer::export_gedcom;

/// GEDCOM 5.5.1 SOURCE_MEDIA_TYPE is a singleton per call number.
pub(crate) fn standard_holding_media(index: usize, media: &str) -> bool {
    index == 0
        && matches!(
            media,
            "audio"
                | "book"
                | "card"
                | "electronic"
                | "fiche"
                | "film"
                | "magazine"
                | "manuscript"
                | "map"
                | "newspaper"
                | "photo"
                | "tombstone"
                | "video"
        )
}
