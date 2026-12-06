//! Stable genealogy calendar representations backed by time.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use time::{Date, Month, OffsetDateTime, Time, UtcOffset};

pub const MIN_YEAR: i32 = -262143;
pub const MAX_YEAR: i32 = 262142;
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDate(Date);
impl CivilDate {
    fn bounded(date: Date) -> Option<Self> {
        (MIN_YEAR..=MAX_YEAR)
            .contains(&date.year())
            .then_some(Self(date))
    }
    pub fn from_ymd_opt(year: i32, month: u32, day: u32) -> Option<Self> {
        if !(MIN_YEAR..=MAX_YEAR).contains(&year) {
            return None;
        }
        let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
        Self::bounded(Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()?)
    }
    pub fn year(self) -> i32 {
        self.0.year()
    }
    pub fn month(self) -> u32 {
        u32::from(self.0.month() as u8)
    }
    pub fn day(self) -> u32 {
        u32::from(self.0.day())
    }

    pub fn parse_iso(value: &str) -> Result<Self, &'static str> {
        let value = value.trim_start();
        let (year_month, day) = value.rsplit_once('-').ok_or("Invalid civil date")?;
        let (year, month) = year_month.rsplit_once('-').ok_or("Invalid civil date")?;
        let year = year.trim_start();
        let month = month.trim_start();
        let day = day.trim_start();
        let signed = year.starts_with(['+', '-']);
        let digits = if signed { &year[1..] } else { year };
        if digits.is_empty()
            || !digits.bytes().all(|b| b.is_ascii_digit())
            || (!signed && digits.len() > 4)
            || month.is_empty()
            || month.len() > 2
            || !month.bytes().all(|b| b.is_ascii_digit())
            || day.is_empty()
            || day.len() > 2
            || !day.bytes().all(|b| b.is_ascii_digit())
        {
            return Err("Invalid civil date");
        }
        Self::from_ymd_opt(
            year.parse().map_err(|_| "Invalid year")?,
            month.parse().map_err(|_| "Invalid month")?,
            day.parse().map_err(|_| "Invalid day")?,
        )
        .ok_or("Civil date outside supported calendar")
    }
    pub fn year_string(self) -> String {
        match self.year() {
            y if y < 0 => format!("-{:04}", y.unsigned_abs()),
            y if y > 9999 => format!("+{y}"),
            y => format!("{y:04}"),
        }
    }
    pub fn iso(self) -> String {
        self.to_string()
    }
    pub fn short(self) -> String {
        format!(
            "{:02} {} {}",
            self.day(),
            &MONTHS[self.month() as usize - 1][..3],
            self.year_string()
        )
    }
    pub fn long(self) -> String {
        format!(
            "{:02} {} {}",
            self.day(),
            MONTHS[self.month() as usize - 1],
            self.year_string()
        )
    }
    pub fn from_num_days_from_ce_opt(days: i32) -> Option<Self> {
        Self::bounded(Date::from_julian_day(days.checked_add(1721425)?).ok()?)
    }
    pub fn checked_add_days(self, days: u64) -> Option<Self> {
        let jd = i64::from(self.0.to_julian_day()).checked_add(i64::try_from(days).ok()?)?;
        Self::bounded(Date::from_julian_day(i32::try_from(jd).ok()?).ok()?)
    }
    pub fn succ_opt(self) -> Option<Self> {
        self.checked_add_days(1)
    }
    pub fn pred_opt(self) -> Option<Self> {
        Self::bounded(Date::from_julian_day(self.0.to_julian_day().checked_sub(1)?).ok()?)
    }
    pub fn days_since(self, other: Self) -> i64 {
        i64::from(self.0.to_julian_day()) - i64::from(other.0.to_julian_day())
    }
}
impl fmt::Display for CivilDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}-{:02}-{:02}",
            self.year_string(),
            self.month(),
            self.day()
        )
    }
}
impl Serialize for CivilDate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for CivilDate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = String::deserialize(d)?;
        Self::parse_iso(&value).map_err(serde::de::Error::custom)
    }
}

fn local_now() -> OffsetDateTime {
    let utc = OffsetDateTime::now_utc();
    match UtcOffset::local_offset_at(utc) {
        Ok(offset) => utc.to_offset(offset),
        Err(err) => {
            eprintln!("Kinforge: local timezone unavailable ({err}); using UTC");
            utc
        }
    }
}
pub fn local_today() -> CivilDate {
    CivilDate::bounded(local_now().date()).expect("system date within supported range")
}
pub fn local_task_timestamp() -> String {
    let now = local_now();
    let date = CivilDate::bounded(now.date()).expect("system date within supported range");
    format!(
        "{date}T{:02}:{:02}:{:02}",
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// UTC timestamp of a generated backup or sync generation. Existing
/// RFC 3339 manifests remain readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcTimestamp(OffsetDateTime);
impl UtcTimestamp {
    pub fn now() -> Self {
        Self(OffsetDateTime::now_utc())
    }
    pub fn backup_stamp(self) -> String {
        let d = CivilDate::bounded(self.0.date()).expect("system date within supported range");
        format!(
            "{d}_{:02}-{:02}-{:02}_{:09}",
            self.0.hour(),
            self.0.minute(),
            self.0.second(),
            self.0.nanosecond()
        )
    }
    pub fn generation_stamp(self) -> String {
        let d = CivilDate::bounded(self.0.date()).expect("system date within supported range");
        format!(
            "{}{:02}{:02}{:02}{:02}{:02}{:09}",
            d.year_string(),
            d.month(),
            d.day(),
            self.0.hour(),
            self.0.minute(),
            self.0.second(),
            self.0.nanosecond()
        )
    }
    pub fn minute_display(self) -> String {
        let d = CivilDate::bounded(self.0.date()).expect("timestamp date within supported range");
        format!("{d} {:02}:{:02} UTC", self.0.hour(), self.0.minute())
    }
}
impl Serialize for UtcTimestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        time::serde::rfc3339::serialize(&self.0, serializer)
    }
}
impl<'de> Deserialize<'de> for UtcTimestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        time::serde::rfc3339::deserialize(deserializer).map(|dt| Self(dt.to_offset(UtcOffset::UTC)))
    }
}

/// Recognize generated UTC filenames with the original fixed-width grammar.
pub fn valid_backup_stamp(stamp: &str) -> bool {
    if stamp.len() != 29 || !stamp.is_ascii() {
        return false;
    }
    let parts: Vec<_> = stamp.split('_').collect();
    let [date, clock, nanos] = parts.as_slice() else {
        return false;
    };
    if date.len() != 10
        || clock.len() != 8
        || nanos.len() != 9
        || !nanos.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    if CivilDate::parse_iso(date).is_err() {
        return false;
    }
    let clock: Vec<_> = clock.split('-').collect();
    let [h, m, s] = clock.as_slice() else {
        return false;
    };
    if [h, m, s]
        .iter()
        .any(|v| v.len() != 2 || !v.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    match (h.parse(), m.parse(), s.parse(), nanos.parse()) {
        (Ok(h), Ok(m), Ok(s), Ok(n)) => Time::from_hms_nano(h, m, s, n).is_ok(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_date_wire_format_and_boundaries() {
        for (year, month, day, iso, short) in [
            (MIN_YEAR, 1, 1, "-262143-01-01", "01 Jan -262143"),
            (-43, 3, 15, "-0043-03-15", "15 Mar -0043"),
            (0, 2, 29, "0000-02-29", "29 Feb 0000"),
            (1, 1, 1, "0001-01-01", "01 Jan 0001"),
            (999, 1, 12, "0999-01-12", "12 Jan 0999"),
            (1837, 12, 10, "1837-12-10", "10 Dec 1837"),
            (9999, 12, 31, "9999-12-31", "31 Dec 9999"),
            (10000, 1, 1, "+10000-01-01", "01 Jan +10000"),
            (MAX_YEAR, 12, 31, "+262142-12-31", "31 Dec +262142"),
        ] {
            let date = CivilDate::from_ymd_opt(year, month, day).unwrap();
            assert_eq!(date.iso(), iso);
            assert_eq!(date.short(), short);
            assert_eq!(serde_json::to_string(&date).unwrap(), format!("\"{iso}\""));
            assert_eq!(
                serde_json::from_str::<CivilDate>(&format!("\"{iso}\"")).unwrap(),
                date
            );
        }
        let min = CivilDate::from_ymd_opt(MIN_YEAR, 1, 1).unwrap();
        let max = CivilDate::from_ymd_opt(MAX_YEAR, 12, 31).unwrap();
        assert!(min.pred_opt().is_none());
        assert!(max.succ_opt().is_none());
        assert!(CivilDate::from_ymd_opt(MIN_YEAR - 1, 1, 1).is_none());
        assert!(CivilDate::from_ymd_opt(MAX_YEAR + 1, 1, 1).is_none());
        assert!(min.checked_add_days(u64::MAX).is_none());
        assert_eq!(min.checked_add_days(max.days_since(min) as u64), Some(max));
        assert_eq!(
            CivilDate::from_num_days_from_ce_opt(1).unwrap().iso(),
            "0001-01-01"
        );
        assert_eq!(
            CivilDate::from_num_days_from_ce_opt(0).unwrap().iso(),
            "0000-12-31"
        );
        assert_eq!(
            CivilDate::parse_iso("1837- 2- 3").unwrap().iso(),
            "1837-02-03"
        );
        for bad in [
            "1837-02-03 ",
            "1837 -02-03",
            "10000-01-01",
            "1900-02-29",
            "1837-002-03",
            "1837-02-003",
            "1837-00-01",
        ] {
            assert!(CivilDate::parse_iso(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn legacy_utc_names_and_sync_manifest_timestamps() {
        let old = "\"2026-12-06T14:22:10.211823400Z\"";
        let timestamp: UtcTimestamp = serde_json::from_str(old).unwrap();
        assert_eq!(timestamp.backup_stamp(), "2026-12-06_14-22-10_211823400");
        assert_eq!(timestamp.generation_stamp(), "20261206142210211823400");
        assert_eq!(timestamp.minute_display(), "2026-12-06 14:22 UTC");
        let offset: UtcTimestamp =
            serde_json::from_str("\"2026-12-06T09:22:10.211823400-05:00\"").unwrap();
        assert_eq!(timestamp, offset);
        let roundtrip: UtcTimestamp =
            serde_json::from_str(&serde_json::to_string(&timestamp).unwrap()).unwrap();
        assert_eq!(roundtrip, timestamp);
        assert!(valid_backup_stamp(&timestamp.backup_stamp()));
        for bad in [
            "2026-02-30_14-22-10_211823400",
            "2026-12-06_24-22-10_211823400",
            "2026-12-06_14-22-10_21182340",
            "2026-12-06_14-22-10_21182340x",
        ] {
            assert!(!valid_backup_stamp(bad), "{bad}");
        }
        let local = local_task_timestamp();
        assert_eq!(local.len(), 19);
        assert!(CivilDate::parse_iso(&local[..10]).is_ok());
    }
}
