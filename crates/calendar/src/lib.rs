//! Calendar dates, events and recurrence rules shared by storage and the
//! calendar UI. Kept free of GPUI so headless crates build without it.

mod date;
mod event;
mod recurrence;

pub use date::{CalendarDate, CalendarDateError};
pub use event::{CalendarEvent, CalendarEventError};
pub use recurrence::{
    GenerationMode, RecurrenceError, RecurrenceFrequency, RecurrenceOccurrence, RecurrenceRule,
    RecurrenceRuleError, RecurrenceSeries, Weekday, expand_series, project_occurrences,
};
