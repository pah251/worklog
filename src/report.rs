use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use chrono::{NaiveDate, Timelike};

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
    let selected: Vec<_> = entries_for_period(entries, period, anchor)
        .into_iter()
        .filter(|entry| {
            project.is_none_or(|code| {
                entry.entry_type == EntryType::Work && entry.project_code.as_deref() == Some(code)
            })
        })
        .collect();
    let (start, end) = period.bounds(anchor);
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
        "# {}{title_project} worklog: {} to {}\n\n## Totals\n\n",
        config.company_name, start, end
    );
    for (project, minutes) in totals {
        output.push_str(&format!("- **{project}:** {}\n", format_duration(minutes)));
    }
    output.push_str(&format!("- **Worked:** {}\n", format_duration(work_total)));
    if project.is_none() {
        output.push_str(&format!("- **Breaks:** {}\n", format_duration(breaks)));
    }
    output.push_str("\n## Entries\n\n");
    if selected.is_empty() {
        output.push_str("No entries.\n");
    } else {
        for entry in selected {
            let start_time = entry.start_at.time();
            let end_time = entry.end_at.time();
            match entry.entry_type {
                EntryType::Work => output.push_str(&format!(
                    "- {} {:02}:{:02}-{:02}:{:02} [{}] {} ({})\n",
                    entry.start_at.date_naive(),
                    start_time.hour(),
                    start_time.minute(),
                    end_time.hour(),
                    end_time.minute(),
                    entry.project_code.as_deref().unwrap_or("Unknown"),
                    entry.description,
                    format_duration(entry.duration_minutes)
                )),
                EntryType::Break => output.push_str(&format!(
                    "- {} {:02}:{:02}-{:02}:{:02} [BREAK] ({})\n",
                    entry.start_at.date_naive(),
                    start_time.hour(),
                    start_time.minute(),
                    end_time.hour(),
                    end_time.minute(),
                    format_duration(entry.duration_minutes)
                )),
            }
        }
    }
    output
}

pub fn save_digest(
    paths: &Paths,
    config: &Config,
    entries: &[Entry],
    period: PeriodKind,
    anchor: NaiveDate,
    project: Option<&str>,
) -> Result<(PathBuf, String)> {
    let text = render_digest(config, entries, period, anchor, project);
    let period_name = period_name(period);
    let project_suffix = project.map_or_else(String::new, |code| format!("-{code}"));
    let path = paths
        .digests
        .join(format!("{period_name}-{anchor}{project_suffix}.md"));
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
    let path = output_dir.join(format!("{}-{anchor}.md", period_name(period)));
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
        assert!(digest.contains("**Worked:** 1h 00m (1.00 h)"));
        assert!(digest.contains("**Breaks:** 1h 00m (1.00 h)"));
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
}
