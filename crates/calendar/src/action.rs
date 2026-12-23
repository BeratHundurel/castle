use gpui_kit::Action;
use serde::Deserialize;

/// Saves the reminder or item open in the calendar details.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct SaveCalendarDetailsAction;

/// Steps back one level: details, then the day agenda, then the month.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct CloseCalendarDetailsAction;

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct SelectPreviousCalendarDayAction;

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct SelectNextCalendarDayAction;

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct SelectPreviousCalendarWeekAction;

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct SelectNextCalendarWeekAction;

/// Opens the selected day: its first item, or a new reminder when it is empty.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = calendar, no_json)]
pub struct OpenCalendarDayAction;
