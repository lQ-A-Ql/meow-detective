use super::{counter_key, timeline_count_ranges::count_index_range};
use crate::{
    decode_key, FjallStorageError as Error, KeyPart, KeyspaceName, Result, ScanBounds,
    SourceReadSnapshot,
};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Utc};
use std::ops::RangeInclusive;

type Window = RangeInclusive<DateTime<Utc>>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Year,
    Month,
    Day,
    Hour,
    Minute,
}

impl Level {
    fn format(self) -> &'static str {
        match self {
            Self::Year => "year:%Y",
            Self::Month => "month:%Y-%m",
            Self::Day => "day:%Y-%m-%d",
            Self::Hour => "hour:%Y-%m-%dT%H",
            Self::Minute => "minute:%Y-%m-%dT%H:%M",
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Year => Some(Self::Month),
            Self::Month => Some(Self::Day),
            Self::Day => Some(Self::Hour),
            Self::Hour => Some(Self::Minute),
            Self::Minute => None,
        }
    }
}

pub(super) fn ordered_whole_seconds(windows: &[Window]) -> bool {
    let mut previous = None;
    for window in windows.iter().filter(|window| !window.is_empty()) {
        if window.start().timestamp_subsec_nanos() != 0
            || window.end().timestamp_subsec_nanos() != 999_999_999
            || !(0..=9999).contains(&window.start().year())
            || !(0..=9999).contains(&window.end().year())
            || previous.is_some_and(|last| last >= *window.start())
        {
            return false;
        }
        previous = Some(*window.end());
    }
    true
}

struct Histogram<'a> {
    snapshot: &'a SourceReadSnapshot,
    source: &'a str,
    event_type: Option<&'a str>,
    windows: Vec<(usize, &'a Window)>,
    totals: Vec<u64>,
    finest_level: Level,
}

pub(super) fn count(
    snapshot: &SourceReadSnapshot,
    source: &str,
    event_type: Option<&str>,
    windows: &[Window],
    schema: u8,
) -> Result<Vec<u64>> {
    let mut histogram = Histogram {
        snapshot,
        source,
        event_type,
        totals: vec![0; windows.len()],
        windows: windows
            .iter()
            .enumerate()
            .filter(|(_, window)| !window.is_empty())
            .collect(),
        finest_level: match schema {
            1 => Level::Day,
            2 => Level::Hour,
            3 => Level::Minute,
            _ => return Err(Error::TimelineIndexCorrupt),
        },
    };
    if let (Some((_, first)), Some((_, last))) =
        (histogram.windows.first(), histogram.windows.last())
    {
        histogram.periods(*first.start(), *last.end(), Level::Year)?;
    }
    Ok(histogram.totals)
}

impl Histogram<'_> {
    fn periods(&mut self, start: DateTime<Utc>, end: DateTime<Utc>, level: Level) -> Result<()> {
        let (scope, event_type) = self.event_type.map_or(("all", ""), |kind| ("type", kind));
        let key = |time: DateTime<Utc>| {
            counter_key(
                self.source,
                scope,
                event_type,
                &time.format(level.format()).to_string(),
            )
        };
        let bounds = ScanBounds::inclusive(key(start)?, key(end)?);
        let mut cursor = None;
        loop {
            let rows = self.snapshot.range_keyset(
                KeyspaceName::TimelineIndexes,
                bounds.clone(),
                cursor.as_deref(),
                512,
            )?;
            for entry in &rows {
                let (_, parts) = decode_key(&entry.key)?;
                let Some(KeyPart::Bytes(period)) = parts.last() else {
                    return Err(Error::TimelineIndexCorrupt);
                };
                let period =
                    std::str::from_utf8(period).map_err(|_| Error::TimelineIndexCorrupt)?;
                let (first, last) = period_bounds(period, level)?;
                let bytes: [u8; 8] = entry
                    .value
                    .as_slice()
                    .try_into()
                    .map_err(|_| Error::TimelineIndexCorrupt)?;
                self.distribute(first, last, u64::from_be_bytes(bytes), level)?;
            }
            if rows.len() < 512 {
                break;
            }
            cursor = rows.last().map(|entry| entry.key.clone());
        }
        Ok(())
    }

    fn distribute(
        &mut self,
        first: DateTime<Utc>,
        last: DateTime<Utc>,
        count: u64,
        level: Level,
    ) -> Result<()> {
        let index = self
            .windows
            .partition_point(|(_, window)| *window.end() < first);
        let Some(&(bucket, window)) = self.windows.get(index) else {
            return Ok(());
        };
        if *window.start() > last {
            return Ok(());
        }
        if window.contains(&first) && window.contains(&last) {
            self.add(bucket, count)?;
        } else if let Some(next) = level.next().filter(|next| *next <= self.finest_level) {
            self.periods(first, last, next)?;
        } else {
            for position in index..self.windows.len() {
                let (index, window) = self.windows[position];
                if *window.start() > last {
                    break;
                }
                let count = count_index_range(
                    self.snapshot,
                    self.source,
                    self.event_type,
                    first.max(*window.start()),
                    last.min(*window.end()),
                    false,
                )?;
                self.add(index, count)?;
            }
        }
        Ok(())
    }

    fn add(&mut self, index: usize, count: u64) -> Result<()> {
        self.totals[index] = self.totals[index]
            .checked_add(count)
            .ok_or(Error::TimelineIndexCorrupt)?;
        Ok(())
    }
}

fn period_bounds(period: &str, level: Level) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    match level {
        Level::Year => {
            let year = period
                .strip_prefix("year:")
                .ok_or(Error::TimelineIndexCorrupt)?
                .parse::<i32>()
                .map_err(|_| Error::TimelineIndexCorrupt)?;
            let first = NaiveDate::from_ymd_opt(year, 1, 1).ok_or(Error::TimelineIndexCorrupt)?;
            let last = NaiveDate::from_ymd_opt(year, 12, 31).ok_or(Error::TimelineIndexCorrupt)?;
            Ok((at_start(first)?, at_end(last)?))
        }
        Level::Month => {
            let value = period
                .strip_prefix("month:")
                .ok_or(Error::TimelineIndexCorrupt)?;
            let first = NaiveDate::parse_from_str(&format!("{value}-01"), "%Y-%m-%d")
                .map_err(|_| Error::TimelineIndexCorrupt)?;
            let last = first
                .with_day(u32::from(first.num_days_in_month()))
                .ok_or(Error::TimelineIndexCorrupt)?;
            Ok((at_start(first)?, at_end(last)?))
        }
        Level::Day => {
            let value = period
                .strip_prefix("day:")
                .ok_or(Error::TimelineIndexCorrupt)?;
            let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .map_err(|_| Error::TimelineIndexCorrupt)?;
            Ok((at_start(date)?, at_end(date)?))
        }
        Level::Hour | Level::Minute => {
            let first = if level == Level::Hour {
                NaiveDateTime::parse_from_str(&format!("{period}:00"), "hour:%Y-%m-%dT%H:%M")
            } else {
                NaiveDateTime::parse_from_str(period, "minute:%Y-%m-%dT%H:%M")
            }
            .map_err(|_| Error::TimelineIndexCorrupt)?
            .and_utc();
            let duration = if level == Level::Hour {
                chrono::Duration::hours(1)
            } else {
                chrono::Duration::minutes(1)
            };
            let last = first
                .checked_add_signed(duration)
                .and_then(|end| end.checked_sub_signed(chrono::Duration::nanoseconds(1)))
                .ok_or(Error::TimelineIndexCorrupt)?;
            Ok((first, last))
        }
    }
}

fn at_start(date: NaiveDate) -> Result<DateTime<Utc>> {
    date.and_time(chrono::NaiveTime::MIN)
        .and_local_timezone(Utc)
        .single()
        .ok_or(Error::InvalidTimelineTimestampEncoding)
}

fn at_end(date: NaiveDate) -> Result<DateTime<Utc>> {
    date.and_hms_nano_opt(23, 59, 59, 999_999_999)
        .map(|timestamp| timestamp.and_utc())
        .ok_or(Error::InvalidTimelineTimestampEncoding)
}
