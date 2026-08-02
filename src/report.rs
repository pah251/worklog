use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use chrono::{Duration, NaiveDate, Timelike};

use crate::{
    model::{Config, Entry, EntryType, PeriodKind},
    storage::{Paths, write_atomic},
};

pub fn entries_for_period(entries: &[Entry], period: PeriodKind, anchor: NaiveDate) -> Vec<&Entry> {
    let (start, end) = period.bounds(anchor);
    entries
        .iter()
        .filter(|entry| {
            let date = entry.start_at.date_naive();
            date >= start && date <= end
        })
        .collect()
}

pub fn render_digest(
    config: &Config,
    entries: &[Entry],
    period: PeriodKind,
    anchor: NaiveDate,
    project: Option<&str>,
) -> String {
    let (start, end) = period.bounds(anchor);
    render_digest_range(
        config,
        entries,
        start,
        end,
        project,
        matches!(period, PeriodKind::Week | PeriodKind::Month),
    )
}

pub fn render_ranged_digest(
    config: &Config,
    entries: &[Entry],
    start: NaiveDate,
    end: NaiveDate,
    project: Option<&str>,
) -> String {
    render_digest_range(config, entries, start, end, project, true)
}

fn render_digest_range(
    config: &Config,
    entries: &[Entry],
    start: NaiveDate,
    end: NaiveDate,
    project: Option<&str>,
    show_daily_breakdown: bool,
) -> String {
    let selected: Vec<_> = entries
        .iter()
        .filter(|entry| {
            let date = entry.start_at.date_naive();
            date >= start && date <= end
        })
        .filter(|entry| {
            project.is_none_or(|code| {
                entry.entry_type == EntryType::Work && entry.project_code.as_deref() == Some(code)
            })
        })
        .collect();
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    let mut breaks = 0;

    for entry in &selected {
        match entry.entry_type {
            EntryType::Work => {
                *totals
                    .entry(entry.project_code.as_deref().unwrap_or("Unknown"))
                    .or_default() += entry.duration_minutes;
            }
            EntryType::Break => breaks += entry.duration_minutes,
        }
    }
    let work_total: i64 = totals.values().sum();
    let title_project = project.map_or_else(String::new, |code| format!(" {code}"));
    let mut output = format!(
        "# {}{title_project} worklog: {} to {}\n\n## Project totals\n\n",
        config.company_name, start, end
    );

    output.push_str("| Project | Hours | Duration |\n| --- | ---: | ---: |\n");
    let projects: Vec<&str> = project.map_or_else(
        || config.project_codes.iter().map(String::as_str).collect(),
        |code| vec![code],
    );
    for code in &projects {
        let minutes = *totals.get(code).unwrap_or(&0);
        output.push_str(&format!(
            "| {code} | {:.2} | {} |\n",
            hours(minutes),
            format_duration(minutes)
        ));
    }

    output.push_str("\n## Summary\n\n| Metric | Hours | Duration |\n| --- | ---: | ---: |\n");
    output.push_str(&format!(
        "| Worked | {:.2} | {} |\n",
        hours(work_total),
        format_duration(work_total)
    ));
    if project.is_none() {
        output.push_str(&format!(
            "| Breaks | {:.2} | {} |\n",
            hours(breaks),
            format_duration(breaks)
        ));
    }

    if show_daily_breakdown {
        output.push_str("\n## Daily project hours\n\n| Date");
        for code in &projects {
            output.push_str(&format!(" | {code}"));
        }
        output.push_str(" |\n| ---");
        for _ in &projects {
            output.push_str(" | ---:");
        }
        output.push_str(" |\n");

        let mut date = start;
        while date <= end {
            output.push_str(&format!("| {date}"));
            for code in &projects {
                let minutes: i64 = selected
                    .iter()
                    .filter(|entry| {
                        entry.entry_type == EntryType::Work
                            && entry.start_at.date_naive() == date
                            && entry.project_code.as_deref() == Some(*code)
                    })
                    .map(|entry| entry.duration_minutes)
                    .sum();
                output.push_str(&format!(" | {:.2}", hours(minutes)));
            }
            output.push_str(" |\n");
            date += Duration::days(1);
        }
    }

    output.push_str(
        "\n## Entries\n\n| Date | Time | Project | Hours | Description |\n| --- | --- | --- | ---: | --- |\n",
    );
    if selected.is_empty() {
        output.push_str("| — | — | — | 0.00 | No entries |\n");
    } else {
        for entry in selected {
            let start_time = entry.start_at.time();
            let end_time = entry.end_at.time();
            let (code, description) = match entry.entry_type {
                EntryType::Work => (
                    entry.project_code.as_deref().unwrap_or("Unknown"),
                    escape_table_cell(&entry.description),
                ),
                EntryType::Break => ("BREAK", "Break time".to_owned()),
            };
            output.push_str(&format!(
                "| {} | {:02}:{:02}–{:02}:{:02} | {code} | {:.2} | {description} |\n",
                entry.start_at.date_naive(),
                start_time.hour(),
                start_time.minute(),
                end_time.hour(),
                end_time.minute(),
                hours(entry.duration_minutes)
            ));
        }
    }
    output
}

fn hours(minutes: i64) -> f64 {
    minutes as f64 / 60.0
}

fn escape_table_cell(value: &str) -> String {
    value.replace('|', "\\|").replace(['\r', '\n'], " ")
}

pub fn save_digest(
    output_dir: &Path,
    config: &Config,
    entries: &[Entry],
    period: PeriodKind,
    anchor: NaiveDate,
    project: Option<&str>,
) -> Result<(PathBuf, String)> {
    let text = render_digest(config, entries, period, anchor, project);
    let period_name = period_name(period);
    let project_suffix = project.map_or_else(String::new, |code| format!("-{code}"));
    let path = output_dir.join(format!("{period_name}-{anchor}{project_suffix}.md"));
    write_atomic(&path, text.as_bytes())?;
    Ok((path, text))
}

pub fn save_ranged_digest(
    output_dir: &Path,
    config: &Config,
    entries: &[Entry],
    start: NaiveDate,
    end: NaiveDate,
) -> Result<(PathBuf, String)> {
    let text = render_ranged_digest(config, entries, start, end, None);
    let path = output_dir.join(format!("range-{start}-to-{end}.md"));
    write_atomic(&path, text.as_bytes())?;
    Ok((path, text))
}

pub fn save_translation_prompt(
    paths: &Paths,
    output_dir: &Path,
    entries: &[Entry],
    period: PeriodKind,
    anchor: NaiveDate,
) -> Result<PathBuf> {
    let examples = fs::read_to_string(&paths.examples)
        .with_context(|| format!("failed to read {}", paths.examples.display()))?;
    let candidates: Vec<_> = entries_for_period(entries, period, anchor)
        .into_iter()
        .filter(|entry| {
            entry.entry_type == EntryType::Work
                && entry.project_code.as_deref() == Some("LNDM")
                && entry
                    .japanese_translation
                    .as_deref()
                    .unwrap_or("")
                    .is_empty()
        })
        .collect();

    let mut prompt = String::from(
        "# LNDM worklog translation request\n\nTranslate each worklog description into natural Japanese that follows the supplied approved examples. Preserve each entry ID and return one `ID | Japanese translation` line per entry. Do not invent work that is not present.\n\n## Style examples\n\n",
    );
    prompt.push_str(&examples);
    prompt.push_str("\n\n## Entries to translate\n\n");
    if candidates.is_empty() {
        prompt.push_str("No untranslated LNDM entries for this period.\n");
    } else {
        for entry in candidates {
            prompt.push_str(&format!("- {} | {}\n", entry.id, entry.description));
        }
    }
    let path = output_dir.join(format!("translate-{}-{anchor}.md", period_name(period)));
    write_atomic(&path, prompt.as_bytes())?;
    Ok(path)
}

pub fn format_duration(minutes: i64) -> String {
    format!(
        "{}h {:02}m ({:.2} h)",
        minutes / 60,
        minutes % 60,
        minutes as f64 / 60.0
    )
}

fn period_name(period: PeriodKind) -> &'static str {
    match period {
        PeriodKind::Day => "day",
        PeriodKind::Week => "week",
        PeriodKind::Month => "month",
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn config() -> Config {
        Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Default::default(),
            project_colours: Default::default(),
            prompt_output_dir: None,
        }
    }

    #[test]
    fn breaks_are_separate_from_work_total() {
        let start = DateTime::parse_from_rfc3339("2026-08-01T09:00:00+09:00").unwrap();
        let work_end = DateTime::parse_from_rfc3339("2026-08-01T10:00:00+09:00").unwrap();
        let break_end = DateTime::parse_from_rfc3339("2026-08-01T11:00:00+09:00").unwrap();
        let entries = vec![
            Entry::new_work("1".into(), start, work_end, "A".into(), "Task".into()),
            Entry::new_break("2".into(), work_end, break_end),
        ];
        let digest = render_digest(
            &config(),
            &entries,
            PeriodKind::Day,
            NaiveDate::from_ymd_opt(2026, 8, 1).unwrap(),
            None,
        );
        assert!(digest.contains("| Worked | 1.00 | 1h 00m (1.00 h) |"));
        assert!(digest.contains("| Breaks | 1.00 | 1h 00m (1.00 h) |"));
    }

    #[test]
    fn project_digest_excludes_other_projects_and_breaks() {
        let start = DateTime::parse_from_rfc3339("2026-08-01T09:00:00+09:00").unwrap();
        let middle = DateTime::parse_from_rfc3339("2026-08-01T10:00:00+09:00").unwrap();
        let end = DateTime::parse_from_rfc3339("2026-08-01T11:00:00+09:00").unwrap();
        let entries = vec![
            Entry::new_work("1".into(), start, middle, "A".into(), "A task".into()),
            Entry::new_work("2".into(), middle, end, "B".into(), "B task".into()),
            Entry::new_break("3".into(), end, end + chrono::Duration::minutes(30)),
        ];

        let digest = render_digest(
            &config(),
            &entries,
            PeriodKind::Day,
            NaiveDate::from_ymd_opt(2026, 8, 1).unwrap(),
            Some("A"),
        );

        assert!(digest.contains("Example A worklog"));
        assert!(digest.contains("A task"));
        assert!(!digest.contains("B task"));
        assert!(!digest.contains("BREAK"));
        assert!(!digest.contains("**Breaks:**"));
    }

    #[test]
    fn weekly_digest_has_daily_project_hours_table() {
        let mut config = config();
        config.project_codes.push("B".into());
        let monday = DateTime::parse_from_rfc3339("2026-07-27T09:00:00+09:00").unwrap();
        let tuesday = DateTime::parse_from_rfc3339("2026-07-28T09:00:00+09:00").unwrap();
        let entries = vec![
            Entry::new_work(
                "1".into(),
                monday,
                monday + Duration::minutes(90),
                "A".into(),
                "A task".into(),
            ),
            Entry::new_work(
                "2".into(),
                tuesday,
                tuesday + Duration::minutes(30),
                "B".into(),
                "B task".into(),
            ),
        ];

        let digest = render_digest(
            &config,
            &entries,
            PeriodKind::Week,
            NaiveDate::from_ymd_opt(2026, 8, 1).unwrap(),
            None,
        );

        assert!(digest.contains("| Date | A | B |"));
        assert!(digest.contains("| 2026-07-27 | 1.50 | 0.00 |"));
        assert!(digest.contains("| 2026-07-28 | 0.00 | 0.50 |"));
        assert!(digest.contains("| 2026-08-02 | 0.00 | 0.00 |"));
    }
}
