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

    /// Search interval, not a claim of exact precision. Approximate expressions
    /// use the stated period as an anchor; unknown calendars and prose stay unknown.
    /// None bounds denote an open-ended interval.
    pub fn search_bounds(&self) -> Option<(Option<NaiveDate>, Option<NaiveDate>)> {
        match self {
            Self::Exact(d) | Self::Approximate(d) => Some((Some(*d), Some(*d))),
            Self::Before(d) => Some((None, Some(d.pred_opt()?))),
            Self::After(d) => Some((Some(d.succ_opt()?), None)),
            Self::Between(a,b) if a <= b => Some((Some(*a),Some(*b))),
            Self::Verbatim(text) => expression_bounds(text),
            _ => None,
        }
    }

    pub fn overlaps_years(&self, from: Option<i32>, to: Option<i32>) -> bool {
        let Some((start,end)) = self.search_bounds() else { return false };
        let lower = from.and_then(|y| NaiveDate::from_ymd_opt(y,1,1));
        let upper = to.and_then(|y| NaiveDate::from_ymd_opt(y,12,31));
        if from.is_some() && lower.is_none() || to.is_some() && upper.is_none() { return false; }
        if matches!((lower,upper), (Some(a),Some(b)) if a>b) { return false; }
        !matches!((end,lower),(Some(a),Some(b)) if a<b)
            && !matches!((start,upper),(Some(a),Some(b)) if a>b)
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

// Strict Gregorian-style expressions only. Do not guess calendar conversions
// or pull a year out of arbitrary prose.
fn period_bounds(text: &str) -> Option<(NaiveDate, NaiveDate)> {
    let text = text.trim().to_ascii_uppercase();
    if let Some(julian) = text.strip_prefix("@#DJULIAN@ ")
        .or_else(|| text.strip_prefix("JULIAN ")) {
        return julian_period_bounds(julian);
    }
    // An explicit Gregorian calendar marker does not change the date.
    // Keep the original expression in storage, stripping the marker only for search.
    let text = text.strip_prefix("@#DGREGORIAN@ ")
        .or_else(|| text.strip_prefix("GREGORIAN "))
        .unwrap_or(&text).to_owned();
    if let Some(EventDate::Exact(day)) = EventDate::parse_calendar_input(&text) { return Some((day,day)); }
    if text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit()) {
        let year = text.parse::<i32>().ok()?;
        if year <= 0 { return None; }
        return Some((NaiveDate::from_ymd_opt(year,1,1)?,NaiveDate::from_ymd_opt(year,12,31)?));
    }
    let canonical = match EventDate::parse_calendar_input(&text) {
        Some(EventDate::Verbatim(v)) => v,
        _ => text,
    };
    let parts: Vec<_> = canonical.split_whitespace().collect();
    const MONTHS: [&str;12] = ["JAN","FEB","MAR","APR","MAY","JUN","JUL","AUG","SEP","OCT","NOV","DEC"];
    let (day, month, year) = match parts.as_slice() {
        [m,y] => (None,*m,*y),
        [d,m,y] => (Some(d.parse::<u32>().ok()?),*m,*y),
        _ => return None,
    };
    if year.len()!=4 || !year.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let year = year.parse::<i32>().ok()?;
    if year <= 0 { return None; }
    let month = MONTHS.iter().position(|m| *m==month)? as u32+1;
    if let Some(day)=day { let date=NaiveDate::from_ymd_opt(year,month,day)?; return Some((date,date)); }
    let first=NaiveDate::from_ymd_opt(year,month,1)?;
    let next=if month==12 {NaiveDate::from_ymd_opt(year+1,1,1)?} else {NaiveDate::from_ymd_opt(year,month+1,1)?};
    Some((first,next.pred_opt()?))
}
// Convert supported positive-year Julian dates to proleptic Gregorian search
// bounds using the integer Julian day number. Never replace the recorded date.
fn julian_period_bounds(text: &str) -> Option<(NaiveDate, NaiveDate)> {
    const MONTHS: [&str; 12] = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
    let parts: Vec<_> = text.split_whitespace().collect();
    let (day, month, year) = match parts.as_slice() {
        [y] => (None, None, *y),
        [m,y] => (None, Some(MONTHS.iter().position(|v| v == m)? as i32 + 1), *y),
        [d,m,y] => (Some(d.parse::<i32>().ok()?), Some(MONTHS.iter().position(|v| v == m)? as i32 + 1), *y),
        _ => return None,
    };
    if year.is_empty() || year.len() > 4 || !year.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let year: i32 = year.parse().ok()?;
    if year < 1 { return None; }
    let month_days = |m| match m { 2 if year % 4 == 0 => 29, 2 => 28, 4 | 6 | 9 | 11 => 30, _ => 31 };
    let convert = |m: i32, d: i32| -> Option<NaiveDate> {
        if !(1..=12).contains(&m) || !(1..=month_days(m)).contains(&d) { return None; }
        let a = (14 - m) / 12;
        let y = year + 4800 - a;
        let mm = m + 12 * a - 3;
        let jdn = d + (153 * mm + 2) / 5 + 365 * y + y / 4 - 32083;
        NaiveDate::from_num_days_from_ce_opt(jdn - 1721425)
    };
    match (month, day) {
        (Some(m), Some(d)) => { let d = convert(m, d)?; Some((d, d)) },
        (Some(m), None) => Some((convert(m, 1)?, convert(m, month_days(m))?)),
        (None, None) => Some((convert(1, 1)?, convert(12, 31)?)),
        _ => None,
    }
}

fn expression_bounds(text: &str) -> Option<(Option<NaiveDate>,Option<NaiveDate>)> {
    let text = text.trim().to_ascii_uppercase();
    for (prefix,separator) in [("BET "," AND "),("BETWEEN "," AND "),("FROM "," TO ")] {
        if let Some(rest)=text.strip_prefix(prefix) {
            let (a,b)=rest.split_once(separator)?;
            let (start,_)=period_bounds(a)?;
            let (_,end)=period_bounds(b)?;
            return (start<=end).then_some((Some(start),Some(end)));
        }
    }
    for prefix in ["BEF ","BEFORE "] {
        if let Some(rest)=text.strip_prefix(prefix) { return Some((None,Some(period_bounds(rest)?.0.pred_opt()?))); }
    }
    for prefix in ["AFT ","AFTER "] {
        if let Some(rest)=text.strip_prefix(prefix) { return Some((Some(period_bounds(rest)?.1.succ_opt()?),None)); }
    }
    if let Some(rest)=text.strip_prefix("FROM ") { return Some((Some(period_bounds(rest)?.0),None)); }
    if let Some(rest)=text.strip_prefix("TO ") { return Some((None,Some(period_bounds(rest)?.1))); }
    for prefix in ["ABT ","ABOUT ","CAL ","EST "] {
        if let Some(rest)=text.strip_prefix(prefix) {
            let (a,b)=period_bounds(rest)?;
            return Some((Some(a),Some(b)));
        }
    }
    let (a,b)=period_bounds(&text)?;
    Some((Some(a),Some(b)))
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

    #[test]
    fn julian_search_bounds_convert_without_altering_the_record() {
        let verbatim = |s: &str| EventDate::Verbatim(s.into());
        let d = |y,m,d| NaiveDate::from_ymd_opt(y,m,d).unwrap();
        let original = verbatim("@#DJULIAN@ 10 DEC 1837");
        assert_eq!(original.search_bounds(), Some((Some(d(1837,12,22)),Some(d(1837,12,22)))));
        assert_eq!(original.date_str().as_deref(), Some("@#DJULIAN@ 10 DEC 1837"));
        assert_eq!(verbatim("JULIAN 29 FEB 1700").search_bounds(), Some((Some(d(1700,3,11)),Some(d(1700,3,11)))));
        assert_eq!(verbatim("JULIAN FEB 1700").search_bounds(), Some((Some(d(1700,2,11)),Some(d(1700,3,11)))));
        assert!(verbatim("JULIAN 31 DEC 1837").overlaps_years(Some(1838),Some(1838)));
        assert!(!verbatim("JULIAN 31 DEC 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("JULIAN 29 FEB 1701").search_bounds().is_none());
        assert!(verbatim("@#DHEBREW@ 10 TSH 5600").search_bounds().is_none());
        assert!(verbatim("JULIAN 10 FEB 1731/32").search_bounds().is_none());
    }

    #[test]
    fn search_bounds_preserve_precision_and_unresolved_calendars() {
        let verbatim = |s:&str| EventDate::Verbatim(s.into());
        assert!(verbatim("1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("DEC 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("BET 1836 AND 1838").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("BEF 1837").overlaps_years(Some(1830),Some(1836)));
        assert!(!verbatim("BEF 1837").overlaps_years(Some(1837),None));
        assert!(!verbatim("AFT 1837").overlaps_years(None,Some(1837)));
        assert!(verbatim("AFT 1837").overlaps_years(Some(1838),None));
        assert!(verbatim("ABT 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("@#DJULIAN@ 10 DEC 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("@#DGREGORIAN@ 10 DEC 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("GREGORIAN DEC 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("BET @#DGREGORIAN@ DEC 1836 AND @#DGREGORIAN@ JAN 1838").overlaps_years(Some(1837),Some(1837)));
        assert!(!verbatim("GREGORIAN 31 FEB 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(verbatim("BET @#DJULIAN@ 1836 AND @#DGREGORIAN@ 1838").overlaps_years(Some(1837),Some(1837)));
        assert!(!verbatim("probably in 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(!verbatim("FEB 30 1837").overlaps_years(Some(1837),Some(1837)));
        assert!(!verbatim("1837").overlaps_years(Some(1838),Some(1836)));
    }
}
