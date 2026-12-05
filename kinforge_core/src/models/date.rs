use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EventDate {
    Exact(NaiveDate),
    Approximate(NaiveDate),
    Before(NaiveDate),
    After(NaiveDate),
    Between(NaiveDate, NaiveDate),
    /// Original partial date, historical calendar expression, or unresolved wording.
    /// Never treat this as a complete Gregorian calendar date.
    Verbatim(String),
    Unknown,
}

impl EventDate {
    /// Parse a precise or partial ISO-style date without manufacturing missing fields.
    /// Partial dates are rendered as GEDCOM-compatible expressions.
    pub fn parse_calendar_input(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
            return Some(Self::Exact(date));
        }
        if value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit()) {
            let year: i32 = value.parse().ok()?;
            if year > 0 {
                return Some(Self::Verbatim(value.to_string()));
            }
        }
        if value.len() == 7 && value.is_ascii() && value.as_bytes()[4] == b'-' {
            let year: i32 = value[..4].parse().ok()?;
            let month: usize = value[5..].parse().ok()?;
            const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
            if year > 0 && (1..=12).contains(&month) {
                return Some(Self::Verbatim(format!("{} {:04}", MONTHS[month - 1], year)));
            }
        }
        None
    }

    pub fn kind_str(&self) -> &'static str {
        match self {
            EventDate::Exact(_) => "exact",
            EventDate::Approximate(_) => "approximate",
            EventDate::Before(_) => "before",
            EventDate::After(_) => "after",
            EventDate::Between(_, _) => "between",
            EventDate::Verbatim(_) => "verbatim",
            EventDate::Unknown => "unknown",
        }
    }

    pub fn date_str(&self) -> Option<String> {
        match self {
            EventDate::Exact(d)
            | EventDate::Approximate(d)
            | EventDate::Before(d)
            | EventDate::After(d) => Some(d.format("%Y-%m-%d").to_string()),
            EventDate::Between(d1, _) => Some(d1.format("%Y-%m-%d").to_string()),
            EventDate::Verbatim(value) => Some(value.clone()),
            EventDate::Unknown => None,
        }
    }

    pub fn date2_str(&self) -> Option<String> {
        match self {
            EventDate::Between(_, d2) => Some(d2.format("%Y-%m-%d").to_string()),
            _ => None,
        }
    }

    pub fn from_parts(kind: &str, date_val: Option<&str>, date_val2: Option<&str>) -> Option<Self> {
        let parse =
            |s: &str| -> Option<NaiveDate> { NaiveDate::parse_from_str(s, "%Y-%m-%d").ok() };

        match kind {
            "exact" => parse(date_val?).map(EventDate::Exact),
            "approximate" => parse(date_val?).map(EventDate::Approximate),
            "before" => parse(date_val?).map(EventDate::Before),
            "after" => parse(date_val?).map(EventDate::After),
            "between" => {
                let d1 = parse(date_val?)?;
                let d2 = parse(date_val2?)?;
                Some(EventDate::Between(d1, d2))
            }
            "verbatim" => date_val.map(|value| EventDate::Verbatim(value.to_owned())),
            "unknown" | "" => Some(EventDate::Unknown),
            _ => None,
        }
    }
}

impl fmt::Display for EventDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EventDate::Exact(d) => write!(f, "{}", d.format("%d %b %Y")),
            EventDate::Approximate(d) => write!(f, "about {}", d.format("%d %b %Y")),
            EventDate::Before(d) => write!(f, "before {}", d.format("%d %b %Y")),
            EventDate::After(d) => write!(f, "after {}", d.format("%d %b %Y")),
            EventDate::Between(d1, d2) => {
                write!(
                    f,
                    "between {} and {}",
                    d1.format("%d %b %Y"),
                    d2.format("%d %b %Y")
                )
            }
            EventDate::Verbatim(value) => write!(f, "{value}"),
            EventDate::Unknown => write!(f, "unknown"),
        }
    }
}


#[cfg(test)]
mod precision_tests {
    use super::*;

    #[test]
    fn partial_input_does_not_invent_a_day_or_month() {
        assert_eq!(EventDate::parse_calendar_input("1837"), Some(EventDate::Verbatim("1837".into())));
        assert_eq!(EventDate::parse_calendar_input("1837-12"), Some(EventDate::Verbatim("DEC 1837".into())));
        assert_eq!(EventDate::parse_calendar_input("1837-13"), None);
        assert_eq!(EventDate::parse_calendar_input("1837-02-30"), None);
        assert_eq!(EventDate::parse_calendar_input("1837-12-10"), Some(EventDate::Exact(NaiveDate::from_ymd_opt(1837, 12, 10).unwrap())));
        let original = EventDate::Verbatim("BET 1836 AND 1838".into());
        assert_eq!(EventDate::from_parts(original.kind_str(), original.date_str().as_deref(), None), Some(original));
    }
}
