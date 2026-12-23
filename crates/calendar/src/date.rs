use std::{fmt, str::FromStr};

use chrono::{Datelike, NaiveDate, Weekday as ChronoWeekday};
use jiff::civil;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct CalendarDate(NaiveDate);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarDateError {
    InvalidFormat,
    InvalidDate,
}

impl fmt::Display for CalendarDateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFormat => formatter.write_str("date must use YYYY-MM-DD format"),
            Self::InvalidDate => formatter.write_str("date is not a valid calendar date"),
        }
    }
}

impl std::error::Error for CalendarDateError {}

impl CalendarDate {
    pub fn parse(value: &str) -> Result<Self, CalendarDateError> {
        let bytes = value.as_bytes();
        let valid_shape = bytes.len() == 10
            && bytes[4] == b'-'
            && bytes[7] == b'-'
            && bytes
                .iter()
                .enumerate()
                .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit());

        if !valid_shape {
            return Err(CalendarDateError::InvalidFormat);
        }

        NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map(Self)
            .map_err(|_| CalendarDateError::InvalidDate)
    }

    pub fn from_ymd(year: i32, month: u32, day: u32) -> Result<Self, CalendarDateError> {
        NaiveDate::from_ymd_opt(year, month, day)
            .map(Self)
            .ok_or(CalendarDateError::InvalidDate)
    }

    pub fn year(self) -> i32 {
        self.0.year()
    }

    pub fn month(self) -> u32 {
        self.0.month()
    }

    pub(crate) fn month0(self) -> u32 {
        self.0.month0()
    }

    pub fn day(self) -> u32 {
        self.0.day()
    }

    pub fn checked_add_days(self, days: i64) -> Option<Self> {
        self.0
            .checked_add_signed(chrono::Duration::days(days))
            .map(Self)
    }

    pub fn days_until(self, other: Self) -> i64 {
        other.0.signed_duration_since(self.0).num_days()
    }

    pub fn is_leap_year(self) -> bool {
        is_leap_year(self.year())
    }

    /// The GPUI Kit date picker's value for this date, when it is in the
    /// picker's supported year range.
    pub fn to_picker_date(self) -> Option<civil::Date> {
        civil::Date::new(
            i16::try_from(self.year()).ok()?,
            i8::try_from(self.month()).ok()?,
            i8::try_from(self.day()).ok()?,
        )
        .ok()
    }

    pub fn from_picker_date(date: civil::Date) -> Option<Self> {
        Self::from_ymd(
            date.year().into(),
            u32::try_from(date.month()).ok()?,
            u32::try_from(date.day()).ok()?,
        )
        .ok()
    }

    pub(crate) fn as_naive(self) -> NaiveDate {
        self.0
    }

    pub(crate) fn from_naive(value: NaiveDate) -> Self {
        Self(value)
    }

    pub(crate) fn chrono_weekday(self) -> ChronoWeekday {
        self.0.weekday()
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.format("%Y-%m-%d").fmt(formatter)
    }
}

impl FromStr for CalendarDate {
    type Err = CalendarDateError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl From<NaiveDate> for CalendarDate {
    fn from(value: NaiveDate) -> Self {
        Self::from_naive(value)
    }
}

impl From<CalendarDate> for NaiveDate {
    fn from(value: CalendarDate) -> Self {
        value.as_naive()
    }
}

impl Serialize for CalendarDate {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for CalendarDate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

pub(crate) fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_dates_round_trip_through_the_kit_representation() {
        let date = CalendarDate::from_ymd(2024, 2, 29).expect("leap day should be valid");
        let picker_date = date.to_picker_date().expect("picker should support 2024");

        assert_eq!(picker_date, civil::date(2024, 2, 29));
        assert_eq!(CalendarDate::from_picker_date(picker_date), Some(date));
    }

    #[test]
    fn dates_outside_the_picker_range_have_no_picker_value() {
        let date = CalendarDate::from_ymd(10_000, 1, 1).expect("chrono supports year 10000");

        assert_eq!(date.to_picker_date(), None);
    }
}
