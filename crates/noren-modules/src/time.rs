//! Time zones for modules (clock, battery's `{eta}`): jiff's tz database, handed to the format
//! engine as chrono times.

use std::borrow::Cow;

use chrono::{DateTime, FixedOffset, NaiveDate};
use jiff::tz::TimeZone;
use jiff::Timestamp;
use noren_format::Value as Arg;

/// A time for the format engine: chrono's fixed offset plus the zone's abbreviation for `%Z`.
#[derive(Debug, Clone)]
pub struct Moment {
    pub at: DateTime<FixedOffset>,
    pub zone: String,
}

impl Moment {
    pub fn new(ts: Timestamp, tz: &TimeZone) -> Self {
        let info = tz.to_offset_info(ts);
        let offset = FixedOffset::east_opt(info.offset().seconds())
            .unwrap_or(FixedOffset::east_opt(0).unwrap());
        let at = DateTime::from_timestamp(ts.as_second(), ts.subsec_nanosecond().max(0) as u32)
            .unwrap_or_default()
            .with_timezone(&offset);
        Moment {
            at,
            zone: info.abbreviation().to_string(),
        }
    }

    /// The same wall-clock time on another date.
    pub fn on(&self, date: NaiveDate) -> Moment {
        let at = date
            .and_time(self.at.time())
            .and_local_timezone(*self.at.offset())
            .single()
            .unwrap_or(self.at);
        Moment {
            at,
            zone: self.zone.clone(),
        }
    }

    pub fn arg(&self) -> Arg<'_> {
        Arg::Time {
            at: self.at,
            zone: Some(Cow::Borrowed(&self.zone)),
        }
    }
}

/// The local zone, looked up now rather than through a cache (so zone changes show).
pub fn local_zone() -> TimeZone {
    if let Ok(name) = std::env::var("TZ") {
        let name = name.trim_start_matches(':');
        match TimeZone::get(name) {
            Ok(tz) => return tz,
            Err(e) => tracing::warn!("clock: TZ={name:?}: {e}"),
        }
    }
    if let Ok(target) = std::fs::read_link("/etc/localtime") {
        let t = target.to_string_lossy();
        if let Some((_, name)) = t.split_once("zoneinfo/") {
            if let Ok(tz) = TimeZone::get(name) {
                return tz;
            }
        }
    }
    TimeZone::system()
}
