use std::{collections::BTreeMap, path::PathBuf};

use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub company_name: String,
    pub project_codes: Vec<String>,
    #[serde(default)]
    pub selected_project: usize,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub project_colours: BTreeMap<String, String>,
    #[serde(default)]
    pub prompt_output_dir: Option<PathBuf>,
}

impl Config {
    pub fn normalize(&mut self) {
        self.project_codes = self
            .project_codes
            .drain(..)
            .map(|code| code.trim().to_uppercase())
            .filter(|code| !code.is_empty())
            .fold(Vec::new(), |mut codes, code| {
                if !codes.contains(&code) {
                    codes.push(code);
                }
                codes
            });
        if self.project_codes.is_empty() {
            self.project_codes.push("LNDM".to_owned());
        }
        self.selected_project = self.selected_project.min(self.project_codes.len() - 1);
        self.project_colours
            .retain(|code, _| self.project_codes.contains(code));
    }

    pub fn selected_code(&self) -> &str {
        &self.project_codes[self.selected_project]
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkState {
    pub active_day: Option<NaiveDate>,
    pub day_started_at: Option<DateTime<FixedOffset>>,
    pub boundary: Option<DateTime<FixedOffset>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryType {
    Work,
    Break,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub entry_type: EntryType,
    pub start_at: DateTime<FixedOffset>,
    pub end_at: DateTime<FixedOffset>,
    pub duration_minutes: i64,
    #[serde(default)]
    pub project_code: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub japanese_translation: Option<String>,
}

impl Entry {
    pub fn new_work(
        id: String,
        start_at: DateTime<FixedOffset>,
        end_at: DateTime<FixedOffset>,
        project_code: String,
        description: String,
    ) -> Self {
        Self {
            id,
            entry_type: EntryType::Work,
            start_at,
            end_at,
            duration_minutes: (end_at - start_at).num_minutes(),
            project_code: Some(project_code),
            description,
            japanese_translation: None,
        }
    }

    pub fn new_break(
        id: String,
        start_at: DateTime<FixedOffset>,
        end_at: DateTime<FixedOffset>,
    ) -> Self {
        Self {
            id,
            entry_type: EntryType::Break,
            start_at,
            end_at,
            duration_minutes: (end_at - start_at).num_minutes(),
            project_code: None,
            description: String::new(),
            japanese_translation: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodKind {
    Day,
    Week,
    Month,
}

impl PeriodKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "month" => Some(Self::Month),
            _ => None,
        }
    }

    pub fn bounds(self, anchor: NaiveDate) -> (NaiveDate, NaiveDate) {
        match self {
            Self::Day => (anchor, anchor),
            Self::Week => {
                let offset = match anchor.weekday() {
                    Weekday::Mon => 0,
                    Weekday::Tue => 1,
                    Weekday::Wed => 2,
                    Weekday::Thu => 3,
                    Weekday::Fri => 4,
                    Weekday::Sat => 5,
                    Weekday::Sun => 6,
                };
                let start = anchor - Duration::days(offset);
                (start, start + Duration::days(6))
            }
            Self::Month => {
                let start = anchor.with_day(1).expect("day one is valid");
                let next = if anchor.month() == 12 {
                    NaiveDate::from_ymd_opt(anchor.year() + 1, 1, 1).expect("valid date")
                } else {
                    NaiveDate::from_ymd_opt(anchor.year(), anchor.month() + 1, 1)
                        .expect("valid date")
                };
                (start, next - Duration::days(1))
            }
        }
    }
}

pub fn overlaps(
    entries: &[Entry],
    start: DateTime<FixedOffset>,
    end: DateTime<FixedOffset>,
) -> bool {
    entries
        .iter()
        .any(|entry| start < entry.end_at && end > entry.start_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn week_starts_on_monday() {
        let anchor = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
        let (start, end) = PeriodKind::Week.bounds(anchor);
        assert_eq!(start, NaiveDate::from_ymd_opt(2026, 7, 27).unwrap());
        assert_eq!(end, NaiveDate::from_ymd_opt(2026, 8, 2).unwrap());
    }

    #[test]
    fn month_bounds_cross_year() {
        let anchor = NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        let (start, end) = PeriodKind::Month.bounds(anchor);
        assert_eq!(start, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(end, NaiveDate::from_ymd_opt(2026, 12, 31).unwrap());
    }
}
