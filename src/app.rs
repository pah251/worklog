use std::{fs, path::PathBuf};

use anyhow::{Context, Result, bail};
use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveTime, TimeZone, Timelike};

use crate::{
    model::{Config, Entry, Mode, PeriodKind, WorkState, overlaps},
    report::{save_digest, save_ranged_digest, save_translation_prompt},
    storage::{
        Paths, append_entry, load_config, load_entries, load_state, save_config, save_entries,
        save_state,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualField {
    Start,
    End,
    Description,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    Undo,
    EndDiscard,
    Clear,
}

pub struct App {
    pub paths: Paths,
    pub config: Config,
    pub state: WorkState,
    pub entries: Vec<Entry>,
    pub selected_date: NaiveDate,
    pub input: String,
    pub input_cursor: usize,
    pub manual_start: String,
    pub manual_start_cursor: usize,
    pub manual_end: String,
    pub manual_end_cursor: usize,
    pub manual_field: ManualField,
    pub status: String,
    pub report: Option<String>,
    pub confirmation: Option<Confirmation>,
    pub pending_clear_range: Option<(NaiveDate, NaiveDate)>,
    pub should_quit: bool,
    pub should_setup: bool,
}

impl App {
    pub fn load(paths: Paths, mut config: Config) -> Result<Self> {
        config.normalize();
        let state = load_state(&paths.state)?;
        let entries = load_entries(&paths.entries)?;
        let mut app = Self {
            paths,
            config,
            state,
            entries,
            selected_date: Local::now().date_naive(),
            input: String::new(),
            input_cursor: 0,
            manual_start: String::new(),
            manual_start_cursor: 0,
            manual_end: String::new(),
            manual_end_cursor: 0,
            manual_field: ManualField::Description,
            status: "Type /start to begin the day; /help lists commands".into(),
            report: None,
            confirmation: None,
            pending_clear_range: None,
            should_quit: false,
            should_setup: false,
        };
        app.prepare_manual_fields();
        Ok(app)
    }

    pub fn existing_config(paths: &Paths) -> Result<Option<Config>> {
        load_config(&paths.config)
    }

    pub fn persist_config(&self) -> Result<()> {
        save_config(&self.paths.config, &self.config)
    }

    pub fn cycle_project(&mut self, backwards: bool) -> Result<()> {
        let count = self.config.project_codes.len();
        self.config.selected_project = if backwards {
            (self.config.selected_project + count - 1) % count
        } else {
            (self.config.selected_project + 1) % count
        };
        self.persist_config()?;
        self.status = format!("Selected project {}", self.config.selected_code());
        Ok(())
    }

    pub fn advance_manual_field(&mut self) {
        if self.manual_field == ManualField::Start {
            self.refresh_end_default();
        }
        self.manual_field = match self.manual_field {
            ManualField::Start => ManualField::End,
            ManualField::End => ManualField::Description,
            ManualField::Description => ManualField::Start,
        };
        match self.manual_field {
            ManualField::Start => self.manual_start_cursor = 0,
            ManualField::End => self.manual_end_cursor = 0,
            ManualField::Description => {}
        }
    }

    pub fn insert_character(&mut self, character: char) {
        let is_time = self.config.mode == Mode::Manual
            && matches!(self.manual_field, ManualField::Start | ManualField::End);
        if is_time {
            let (text, cursor) = self.active_editor_mut();
            overwrite_time_character(text, cursor, character);
            return;
        }
        let (text, cursor) = self.active_editor_mut();
        insert_at_cursor(text, cursor, character);
    }

    pub fn backspace(&mut self) {
        if self.config.mode == Mode::Manual
            && matches!(self.manual_field, ManualField::Start | ManualField::End)
        {
            let (text, cursor) = self.active_editor_mut();
            remove_time_before_cursor(text, cursor);
            return;
        }
        let (text, cursor) = self.active_editor_mut();
        remove_before_cursor(text, cursor);
    }

    pub fn delete(&mut self) {
        if self.config.mode == Mode::Manual
            && matches!(self.manual_field, ManualField::Start | ManualField::End)
        {
            let (text, cursor) = self.active_editor_mut();
            remove_time_at_cursor(text, cursor);
            return;
        }
        let (text, cursor) = self.active_editor_mut();
        remove_at_cursor(text, cursor);
    }

    pub fn move_cursor_left(&mut self) {
        let (_, cursor) = self.active_editor_mut();
        *cursor = cursor.saturating_sub(1);
    }

    pub fn move_cursor_right(&mut self) {
        let (text, cursor) = self.active_editor_mut();
        *cursor = (*cursor + 1).min(text.chars().count());
    }

    pub fn move_cursor_home(&mut self) {
        let (_, cursor) = self.active_editor_mut();
        *cursor = 0;
    }

    pub fn move_cursor_end(&mut self) {
        let (text, cursor) = self.active_editor_mut();
        *cursor = text.chars().count();
    }

    pub fn active_cursor(&self) -> usize {
        if self.config.mode == Mode::Auto {
            return self.input_cursor;
        }
        match self.manual_field {
            ManualField::Start => self.manual_start_cursor,
            ManualField::End => self.manual_end_cursor,
            ManualField::Description => self.input_cursor,
        }
    }

    fn active_editor_mut(&mut self) -> (&mut String, &mut usize) {
        if self.config.mode == Mode::Auto {
            return (&mut self.input, &mut self.input_cursor);
        }
        match self.manual_field {
            ManualField::Start => (&mut self.manual_start, &mut self.manual_start_cursor),
            ManualField::End => (&mut self.manual_end, &mut self.manual_end_cursor),
            ManualField::Description => (&mut self.input, &mut self.input_cursor),
        }
    }

    pub fn submit(&mut self) -> Result<()> {
        if self.input.starts_with('/') {
            let command = std::mem::take(&mut self.input);
            self.input_cursor = 0;
            return self.execute_command(command.trim());
        }
        match self.config.mode {
            Mode::Auto => self.log_automatic(),
            Mode::Manual => self.log_manual(),
        }
    }

    pub fn submit_manual_time_field(&mut self) -> Result<()> {
        let value = match self.manual_field {
            ManualField::Start => &self.manual_start,
            ManualField::End => &self.manual_end,
            ManualField::Description => return self.submit(),
        };
        if value.trim().is_empty() {
            self.advance_manual_field();
            return Ok(());
        }
        self.submit()
    }

    pub fn answer_confirmation(&mut self, accepted: bool) -> Result<()> {
        let Some(action) = self.confirmation.take() else {
            return Ok(());
        };
        if !accepted {
            if action == Confirmation::Clear {
                self.pending_clear_range = None;
            }
            self.status = "Cancelled".into();
            return Ok(());
        }
        match action {
            Confirmation::Undo => self.perform_undo(),
            Confirmation::EndDiscard => self.finish_day(),
            Confirmation::Clear => self.perform_clear(),
        }
    }

    fn execute_command(&mut self, command: &str) -> Result<()> {
        if let Some(path) = command.strip_prefix("/outdir ") {
            return self.set_prompt_output_dir(path);
        }
        let parts: Vec<_> = command.split_whitespace().collect();
        match parts.as_slice() {
            ["/start"] => self.start_day(),
            ["/breaktime"] => self.log_break(),
            ["/mode", mode] => self.set_mode(mode),
            ["/project", "add", code] => self.add_project(code),
            ["/project", "remove", code] => self.remove_project(code),
            ["/colour", code, colour] => self.set_project_colour(code, colour),
            ["/loaddate", date] => self.load_date(date),
            ["/clear"] => self.request_clear(None, None),
            ["/clear", date] => self.request_clear(Some(date), None),
            ["/clear", start, end] => self.request_clear(Some(start), Some(end)),
            ["/digest"] => self.create_digest("day", None, None),
            ["/digest", argument] => {
                if PeriodKind::parse(argument).is_some() {
                    self.create_digest(argument, None, None)
                } else {
                    self.create_single_day_digest(argument)
                }
            }
            ["/digest", first, second] => {
                if is_compact_date(first) && is_compact_date(second) {
                    self.create_ranged_digest(first, second)
                } else if NaiveDate::parse_from_str(second, "%Y-%m-%d").is_ok() {
                    self.create_digest(first, None, Some(second))
                } else {
                    self.create_digest(first, Some(second), None)
                }
            }
            ["/digest", period, project, date] => {
                self.create_digest(period, Some(project), Some(date))
            }
            ["/translate", period] => self.create_translation_prompt(period, None),
            ["/translate", period, date] => self.create_translation_prompt(period, Some(date)),
            ["/outdir"] => {
                self.status = self.config.prompt_output_dir.as_ref().map_or_else(
                    || {
                        format!(
                            "Default outputs — digests: {}; prompts: {}",
                            self.paths.digests.display(),
                            self.paths.prompts.display()
                        )
                    },
                    |path| format!("Output directory: {}", path.display()),
                );
                Ok(())
            }
            ["/undo"] => self.request_undo(),
            ["/resettime"] => {
                self.reset_manual_times();
                Ok(())
            }
            ["/end"] => self.request_end(),
            ["/setup"] => {
                self.should_setup = true;
                self.should_quit = true;
                Ok(())
            }
            ["/help"] => {
                self.report = Some(help_text().into());
                Ok(())
            }
            ["/quit"] => {
                self.should_quit = true;
                Ok(())
            }
            _ => bail!("unknown command; use /help"),
        }
    }

    fn start_day(&mut self) -> Result<()> {
        if self.state.active_day.is_some() {
            bail!("a workday is already active");
        }
        let now = now_minute();
        self.selected_date = now.date_naive();
        self.state.active_day = Some(now.date_naive());
        self.state.day_started_at = Some(now);
        self.state.boundary = Some(now);
        save_state(&self.paths.state, &self.state)?;
        self.prepare_manual_fields();
        self.status = format!("Day started at {}", now.format("%H:%M"));
        Ok(())
    }

    fn log_automatic(&mut self) -> Result<()> {
        let description = self.input.trim();
        if description.is_empty() {
            bail!("description cannot be empty");
        }
        let start = self.require_boundary()?;
        if self.selected_date != start.date_naive() {
            bail!("automatic logging is available only on the active date");
        }
        let end = now_minute();
        self.validate_interval(start, end, true)?;
        let entry = Entry::new_work(
            self.next_id(end),
            start,
            end,
            self.config.selected_code().to_owned(),
            description.to_owned(),
        );
        self.add_entry(entry)?;
        self.state.boundary = Some(end);
        save_state(&self.paths.state, &self.state)?;
        self.input.clear();
        self.input_cursor = 0;
        self.prepare_manual_fields();
        self.status = format!("Logged {} minutes", (end - start).num_minutes());
        Ok(())
    }

    fn log_manual(&mut self) -> Result<()> {
        let day = self.selected_date;
        let description = self.input.trim();
        if description.is_empty() {
            bail!("description cannot be empty");
        }
        let start = local_time(day, &self.manual_start)?;
        let end = local_time(day, &self.manual_end)?;
        self.validate_interval(start, end, false)?;
        let gap_start = self.manual_gap_start(day);
        let entry = Entry::new_work(
            self.next_id(end),
            start,
            end,
            self.config.selected_code().to_owned(),
            description.to_owned(),
        );
        let mut new_entries = Vec::new();
        if let Some(gap_start) = gap_start {
            if start < gap_start {
                bail!("manual start cannot precede the latest entry on the loaded date");
            }
            if start > gap_start {
                let mut gap = Entry::new_break(self.next_id(start), gap_start, start);
                gap.description = "Automatic manual gap".into();
                new_entries.push(gap);
            }
        }
        new_entries.push(entry);
        self.add_entries(new_entries)?;
        if self.state.active_day == Some(day) {
            self.state.boundary = Some(end);
            save_state(&self.paths.state, &self.state)?;
        }
        self.input.clear();
        self.input_cursor = 0;
        self.manual_start = end.format("%H:%M").to_string();
        self.manual_start_cursor = 0;
        self.refresh_end_default();
        self.manual_field = ManualField::Description;
        self.status = format!("Logged {} minutes", (end - start).num_minutes());
        Ok(())
    }

    fn log_break(&mut self) -> Result<()> {
        let start = self.require_boundary()?;
        let end = now_minute();
        self.validate_interval(start, end, true)?;
        let entry = Entry::new_break(self.next_id(end), start, end);
        self.add_entry(entry)?;
        self.state.boundary = Some(end);
        save_state(&self.paths.state, &self.state)?;
        self.prepare_manual_fields();
        self.status = format!(
            "Logged {} minutes of break time",
            (end - start).num_minutes()
        );
        Ok(())
    }

    fn set_mode(&mut self, mode: &str) -> Result<()> {
        self.config.mode = match mode {
            "auto" => Mode::Auto,
            "manual" => Mode::Manual,
            _ => bail!("mode must be auto or manual"),
        };
        self.persist_config()?;
        self.prepare_manual_fields();
        self.status = format!("Mode changed to {mode}");
        Ok(())
    }

    fn add_project(&mut self, code: &str) -> Result<()> {
        let code = normalize_code(code)?;
        if self.config.project_codes.contains(&code) {
            bail!("project {code} already exists");
        }
        self.config.project_codes.push(code.clone());
        self.config.selected_project = self.config.project_codes.len() - 1;
        self.persist_config()?;
        self.status = format!("Added and selected project {code}");
        Ok(())
    }

    fn remove_project(&mut self, code: &str) -> Result<()> {
        let code = normalize_code(code)?;
        if self.config.project_codes.len() == 1 {
            bail!("at least one project is required");
        }
        if self
            .entries
            .iter()
            .any(|entry| entry.project_code.as_deref() == Some(&code))
        {
            bail!("project {code} is used by existing entries");
        }
        let selected_code = self.config.selected_code().to_owned();
        let index = self
            .config
            .project_codes
            .iter()
            .position(|existing| existing == &code)
            .with_context(|| format!("project {code} does not exist"))?;
        self.config.project_codes.remove(index);
        self.config.project_colours.remove(&code);
        self.config.selected_project = self
            .config
            .project_codes
            .iter()
            .position(|existing| existing == &selected_code)
            .unwrap_or(0);
        self.persist_config()?;
        self.status = format!("Removed project {code}");
        Ok(())
    }

    fn set_project_colour(&mut self, code: &str, colour: &str) -> Result<()> {
        let code = normalize_code(code)?;
        if !self.config.project_codes.contains(&code) {
            bail!("project {code} does not exist");
        }
        let colour = normalize_colour(colour).context(
            "colour must be bright-red, bright-yellow, bright-green, bright-cyan, bright-blue, bright-magenta, or white",
        )?;
        self.config
            .project_colours
            .insert(code.clone(), colour.to_owned());
        self.persist_config()?;
        self.status = format!("Set {code} colour to {colour}");
        Ok(())
    }

    fn load_date(&mut self, date: &str) -> Result<()> {
        self.selected_date = NaiveDate::parse_from_str(date, "%Y%m%d")
            .with_context(|| format!("invalid date {date:?}; use YYYYMMDD"))?;
        self.reset_manual_times();
        self.status = format!("Loaded {}", self.selected_date);
        Ok(())
    }

    fn create_digest(
        &mut self,
        period: &str,
        project: Option<&str>,
        date: Option<&str>,
    ) -> Result<()> {
        let (period, anchor) = parse_period(period, date, self.selected_date)?;
        let project = project.map(normalize_code).transpose()?;
        if let Some(code) = &project
            && !self.config.project_codes.contains(code)
        {
            bail!("project {code} does not exist");
        }
        let (path, text) = save_digest(
            self.digest_output_dir(),
            &self.config,
            &self.entries,
            period,
            anchor,
            project.as_deref(),
        )?;
        self.report = Some(text);
        self.status = format!("Saved {}", path.display());
        Ok(())
    }

    fn create_single_day_digest(&mut self, date: &str) -> Result<()> {
        let anchor = parse_clear_date(date)?;
        let (path, text) = save_digest(
            self.digest_output_dir(),
            &self.config,
            &self.entries,
            PeriodKind::Day,
            anchor,
            None,
        )?;
        self.report = Some(text);
        self.status = format!("Saved {}", path.display());
        Ok(())
    }

    fn create_ranged_digest(&mut self, start: &str, end: &str) -> Result<()> {
        let start = parse_clear_date(start)?;
        let end = parse_clear_date(end)?;
        if end < start {
            bail!("digest end date cannot precede its start date");
        }
        let (path, text) = save_ranged_digest(
            self.digest_output_dir(),
            &self.config,
            &self.entries,
            start,
            end,
        )?;
        self.report = Some(text);
        self.status = format!("Saved {}", path.display());
        Ok(())
    }

    fn create_translation_prompt(&mut self, period: &str, date: Option<&str>) -> Result<()> {
        let (period, anchor) = parse_period(period, date, self.selected_date)?;
        let path = save_translation_prompt(
            &self.paths,
            self.prompt_output_dir(),
            &self.entries,
            period,
            anchor,
        )?;
        self.status = format!("Saved translation prompt to {}", path.display());
        Ok(())
    }

    fn set_prompt_output_dir(&mut self, path: &str) -> Result<()> {
        let path = path.trim().trim_matches('"');
        if path.is_empty() {
            bail!("usage: /outdir PATH");
        }
        let path = PathBuf::from(path);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .context("failed to determine the current directory")?
                .join(path)
        };
        fs::create_dir_all(&path)
            .with_context(|| format!("failed to create output directory {}", path.display()))?;
        let path = path
            .canonicalize()
            .with_context(|| format!("failed to resolve output directory {}", path.display()))?;
        self.config.prompt_output_dir = Some(path.clone());
        self.persist_config()?;
        self.status = format!("Output directory set to {}", path.display());
        Ok(())
    }

    fn digest_output_dir(&self) -> &std::path::Path {
        self.config
            .prompt_output_dir
            .as_deref()
            .unwrap_or(&self.paths.digests)
    }

    fn prompt_output_dir(&self) -> &std::path::Path {
        self.config
            .prompt_output_dir
            .as_deref()
            .unwrap_or(&self.paths.prompts)
    }

    fn request_undo(&mut self) -> Result<()> {
        let day = self.selected_date;
        if !self
            .entries
            .iter()
            .any(|entry| entry.start_at.date_naive() == day)
        {
            bail!("there is no entry to undo on the loaded date");
        }
        self.confirmation = Some(Confirmation::Undo);
        self.status = "Undo the most recent entry? (y/n)".into();
        Ok(())
    }

    fn perform_undo(&mut self) -> Result<()> {
        let day = self.selected_date;
        let index = self
            .entries
            .iter()
            .rposition(|entry| entry.start_at.date_naive() == day)
            .context("there is no entry to undo on the loaded date")?;
        let removed = &self.entries[index];
        let mut first_removed = index;
        if removed.entry_type == crate::model::EntryType::Work
            && index > 0
            && self.entries[index - 1].entry_type == crate::model::EntryType::Break
            && self.entries[index - 1].description == "Automatic manual gap"
        {
            first_removed -= 1;
        }
        let restored_boundary = self.entries[first_removed].start_at;
        let mut updated = self.entries.clone();
        updated.drain(first_removed..=index);
        save_entries(&self.paths.entries, &updated)?;
        self.entries = updated;
        if self.state.active_day == Some(day) {
            self.state.boundary = Some(restored_boundary);
            save_state(&self.paths.state, &self.state)?;
        }
        self.prepare_manual_fields();
        self.status = "Removed the most recent entry".into();
        Ok(())
    }

    fn request_clear(&mut self, start: Option<&str>, end: Option<&str>) -> Result<()> {
        let today = Local::now().date_naive();
        let start = start.map(parse_clear_date).transpose()?.unwrap_or(today);
        let end = end.map(parse_clear_date).transpose()?.unwrap_or(start);
        if end < start {
            bail!("clear end date cannot precede its start date");
        }
        let count = self
            .entries
            .iter()
            .filter(|entry| {
                let date = entry.start_at.date_naive();
                date >= start && date <= end
            })
            .count();
        if count == 0 {
            bail!("there are no entries to clear in that date range");
        }
        self.pending_clear_range = Some((start, end));
        self.confirmation = Some(Confirmation::Clear);
        self.status = if start == end {
            format!("Clear {count} entries from {start}? (y/n)")
        } else {
            format!("Clear {count} entries from {start} through {end}? (y/n)")
        };
        Ok(())
    }

    fn perform_clear(&mut self) -> Result<()> {
        let (start, end) = self
            .pending_clear_range
            .take()
            .context("there is no pending date range to clear")?;
        let original_count = self.entries.len();
        let mut updated = self.entries.clone();
        updated.retain(|entry| {
            let date = entry.start_at.date_naive();
            date < start || date > end
        });
        save_entries(&self.paths.entries, &updated)?;
        self.entries = updated;

        if self
            .state
            .active_day
            .is_some_and(|date| date >= start && date <= end)
        {
            self.state.boundary = self.state.day_started_at;
            save_state(&self.paths.state, &self.state)?;
        }
        if self.selected_date >= start && self.selected_date <= end {
            self.prepare_manual_fields();
        }
        self.status = format!(
            "Cleared {} entries from {} through {}",
            original_count - self.entries.len(),
            start,
            end
        );
        Ok(())
    }

    fn request_end(&mut self) -> Result<()> {
        let boundary = self.require_boundary()?;
        if now_minute() > boundary {
            self.confirmation = Some(Confirmation::EndDiscard);
            self.status = "Unlogged time will be discarded. End the day? (y/n)".into();
            Ok(())
        } else {
            self.finish_day()
        }
    }

    fn finish_day(&mut self) -> Result<()> {
        self.state = WorkState::default();
        save_state(&self.paths.state, &self.state)?;
        self.status = "Workday ended".into();
        self.manual_start.clear();
        self.manual_end.clear();
        Ok(())
    }

    fn add_entry(&mut self, entry: Entry) -> Result<()> {
        append_entry(&self.paths.entries, &entry)?;
        self.entries.push(entry);
        Ok(())
    }

    fn add_entries(&mut self, entries: Vec<Entry>) -> Result<()> {
        let mut updated = self.entries.clone();
        updated.extend(entries);
        save_entries(&self.paths.entries, &updated)?;
        self.entries = updated;
        Ok(())
    }

    fn validate_interval(
        &self,
        start: DateTime<FixedOffset>,
        end: DateTime<FixedOffset>,
        enforce_clock: bool,
    ) -> Result<()> {
        if start.date_naive() != end.date_naive() {
            bail!("entries must remain within one day");
        }
        if end <= start {
            bail!("end time must be later than start time");
        }
        if enforce_clock && end > now_minute() {
            bail!("end time cannot be in the future");
        }
        if overlaps(&self.entries, start, end) {
            bail!("the interval overlaps an existing entry");
        }
        Ok(())
    }

    fn require_active_day(&self) -> Result<NaiveDate> {
        self.state
            .active_day
            .context("no active workday; use /start first")
    }

    fn require_boundary(&self) -> Result<DateTime<FixedOffset>> {
        self.require_active_day()?;
        self.state
            .boundary
            .context("active day has no timing boundary")
    }

    fn next_id(&self, end: DateTime<FixedOffset>) -> String {
        format!("{}-{}", end.timestamp(), self.entries.len() + 1)
    }

    fn prepare_manual_fields(&mut self) {
        let status = self.status.clone();
        self.reset_manual_times();
        self.status = status;
    }

    fn reset_manual_times(&mut self) {
        let start = self.default_manual_start();
        self.manual_start = start.format("%H:%M").to_string();
        self.manual_start_cursor = 0;
        self.refresh_end_default();
        self.manual_field = ManualField::Description;
        self.status = format!("Manual start reset to {}", self.manual_start);
    }

    fn default_manual_start(&self) -> DateTime<FixedOffset> {
        let day = self.selected_date;
        self.state
            .boundary
            .filter(|boundary| boundary.date_naive() == day)
            .or_else(|| {
                self.entries
                    .iter()
                    .filter(|entry| entry.end_at.date_naive() == day)
                    .map(|entry| entry.end_at)
                    .max()
            })
            .unwrap_or_else(|| local_default_time(day))
    }

    fn refresh_end_default(&mut self) {
        let Ok(start) = NaiveTime::parse_from_str(self.manual_start.trim(), "%H:%M") else {
            return;
        };
        let end_minutes =
            (i64::from(start.hour()) * 60 + i64::from(start.minute()) + 60).min(23 * 60 + 59);
        self.manual_end = format!("{:02}:{:02}", end_minutes / 60, end_minutes % 60);
        self.manual_end_cursor = 0;
    }

    pub fn current_entries(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .filter(|entry| entry.start_at.date_naive() == self.selected_date)
            .collect()
    }

    fn manual_gap_start(&self, day: NaiveDate) -> Option<DateTime<FixedOffset>> {
        let latest_entry = self
            .entries
            .iter()
            .filter(|entry| entry.end_at.date_naive() == day)
            .map(|entry| entry.end_at)
            .max();
        let active_boundary = self
            .state
            .boundary
            .filter(|boundary| boundary.date_naive() == day);
        match (latest_entry, active_boundary) {
            (Some(entry), Some(boundary)) => Some(entry.max(boundary)),
            (Some(entry), None) => Some(entry),
            (None, Some(boundary)) => Some(boundary),
            (None, None) => None,
        }
    }
}

pub fn now_minute() -> DateTime<FixedOffset> {
    Local::now()
        .with_second(0)
        .expect("zero seconds are valid")
        .with_nanosecond(0)
        .expect("zero nanoseconds are valid")
        .fixed_offset()
}

fn local_time(day: NaiveDate, text: &str) -> Result<DateTime<FixedOffset>> {
    let time = NaiveTime::parse_from_str(text.trim(), "%H:%M")
        .with_context(|| format!("invalid time {text:?}; use HH:MM"))?;
    let naive = day.and_time(time);
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => Ok(value.fixed_offset()),
        chrono::LocalResult::Ambiguous(first, _) => Ok(first.fixed_offset()),
        chrono::LocalResult::None => bail!("time {text} does not exist in the local timezone"),
    }
}

fn normalize_code(code: &str) -> Result<String> {
    let code = code.trim().to_uppercase();
    if code.is_empty()
        || !code.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
    {
        bail!("project codes may contain only letters, numbers, '-' and '_'");
    }
    Ok(code)
}

fn parse_clear_date(value: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y%m%d")
        .with_context(|| format!("invalid date {value:?}; use YYYYMMDD"))
}

fn is_compact_date(value: &str) -> bool {
    NaiveDate::parse_from_str(value, "%Y%m%d").is_ok()
}

fn parse_period(
    period: &str,
    date: Option<&str>,
    default_date: NaiveDate,
) -> Result<(PeriodKind, NaiveDate)> {
    let period = PeriodKind::parse(period).context("period must be day, week, or month")?;
    let anchor = match date {
        Some(value) => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .with_context(|| format!("invalid date {value:?}; use YYYY-MM-DD"))?,
        None => default_date,
    };
    Ok((period, anchor))
}

fn help_text() -> &'static str {
    "# Commands\n\n/start — begin automatic timing\n/breaktime — log elapsed time as a break when returning\n/mode auto|manual — choose entry mode\n/resettime — reset manual start to the latest boundary\n/loaddate YYYYMMDD — view and edit another date\n/clear [YYYYMMDD] [YYYYMMDD] — clear today, one date, or an inclusive range\n/project add|remove CODE — manage projects\n/colour CODE COLOUR — set a bright project colour\n/digest [day|week|month] [PROJECT] [YYYY-MM-DD] — show and save a period digest\n/digest [YYYYMMDD] [YYYYMMDD] — save today, one date, or an inclusive range\n/translate day|week|month [YYYY-MM-DD] — export an LNDM prompt\n/outdir PATH — set the digest and prompt output directory\n/setup — rerun company and project setup\n/undo — remove the loaded date's last entry\n/end — end automatic timing\n/quit — exit\n\nShift+Tab cycles projects; Ctrl+Shift+Tab reverses. Tab moves between manual fields. Manual times overwrite at the cursor in HH:MM format. Enter in a populated manual time field logs the entry. Arrow/Home/End keys move the cursor. Esc closes this view."
}

fn normalize_colour(colour: &str) -> Option<&'static str> {
    match colour
        .trim()
        .to_ascii_lowercase()
        .replace('_', "-")
        .as_str()
    {
        "bright-red" | "red" => Some("bright-red"),
        "bright-yellow" | "yellow" => Some("bright-yellow"),
        "bright-green" | "green" => Some("bright-green"),
        "bright-cyan" | "cyan" => Some("bright-cyan"),
        "bright-blue" | "blue" => Some("bright-blue"),
        "bright-magenta" | "magenta" => Some("bright-magenta"),
        "white" | "bright-white" => Some("white"),
        _ => None,
    }
}

fn local_default_time(day: NaiveDate) -> DateTime<FixedOffset> {
    if day == Local::now().date_naive() {
        return now_minute();
    }
    let default = day.and_hms_opt(9, 0, 0).expect("09:00 is valid");
    match Local.from_local_datetime(&default) {
        chrono::LocalResult::Single(value) | chrono::LocalResult::Ambiguous(value, _) => {
            value.fixed_offset()
        }
        chrono::LocalResult::None => now_minute(),
    }
}

fn byte_index(text: &str, character_index: usize) -> usize {
    text.char_indices()
        .nth(character_index)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

fn insert_at_cursor(text: &mut String, cursor: &mut usize, character: char) {
    let index = byte_index(text, *cursor);
    text.insert(index, character);
    *cursor += 1;
}

fn remove_before_cursor(text: &mut String, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    let start = byte_index(text, *cursor - 1);
    let end = byte_index(text, *cursor);
    text.replace_range(start..end, "");
    *cursor -= 1;
}

fn remove_at_cursor(text: &mut String, cursor: &mut usize) {
    if *cursor >= text.chars().count() {
        return;
    }
    let start = byte_index(text, *cursor);
    let end = byte_index(text, *cursor + 1);
    text.replace_range(start..end, "");
}

fn overwrite_time_character(text: &mut String, cursor: &mut usize, character: char) {
    let mut digits: Vec<char> = text.chars().filter(char::is_ascii_digit).take(4).collect();
    if character == ':' {
        if digits.len() >= 2 {
            *text = format_time_digits(&digits);
            *cursor = 3;
        }
        return;
    }
    if !character.is_ascii_digit() {
        return;
    }

    let slot = time_digit_slot(*cursor);
    if slot < digits.len() {
        digits[slot] = character;
    } else if slot == digits.len() && digits.len() < 4 {
        digits.push(character);
    } else {
        return;
    }
    *text = format_time_digits(&digits);
    *cursor = cursor_after_time_slot(slot).min(text.chars().count());
}

fn remove_time_before_cursor(text: &mut String, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    let mut digits: Vec<char> = text.chars().filter(char::is_ascii_digit).take(4).collect();
    let slot = match *cursor {
        1 => 0,
        2 | 3 => 1,
        4 => 2,
        _ => 3,
    };
    if slot >= digits.len() {
        return;
    }
    digits.remove(slot);
    *text = format_time_digits(&digits);
    *cursor = cursor_before_time_slot(slot).min(text.chars().count());
}

fn remove_time_at_cursor(text: &mut String, cursor: &mut usize) {
    let mut digits: Vec<char> = text.chars().filter(char::is_ascii_digit).take(4).collect();
    let slot = time_digit_slot(*cursor);
    if slot >= digits.len() {
        return;
    }
    digits.remove(slot);
    *text = format_time_digits(&digits);
    *cursor = cursor_before_time_slot(slot).min(text.chars().count());
}

fn time_digit_slot(cursor: usize) -> usize {
    match cursor {
        0 => 0,
        1 => 1,
        2 | 3 => 2,
        4 => 3,
        _ => 4,
    }
}

fn cursor_after_time_slot(slot: usize) -> usize {
    match slot {
        0 => 1,
        1 => 3,
        2 => 4,
        _ => 5,
    }
}

fn cursor_before_time_slot(slot: usize) -> usize {
    match slot {
        0 => 0,
        1 => 1,
        2 => 3,
        _ => 4,
    }
}

fn format_time_digits(digits: &[char]) -> String {
    let mut output = String::with_capacity(5);
    for (index, digit) in digits.iter().enumerate() {
        if index == 2 {
            output.push(':');
        }
        output.push(*digit);
    }
    if digits.len() == 2 {
        output.push(':');
    }
    output
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Duration};
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn project_codes_are_normalized() {
        assert_eq!(normalize_code(" lndm-2 ").unwrap(), "LNDM-2");
        assert!(normalize_code("bad code").is_err());
    }

    #[test]
    fn period_defaults_parse() {
        let default = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap();
        let (kind, date) = parse_period("day", Some("2026-08-01"), default).unwrap();
        assert_eq!(kind, PeriodKind::Day);
        assert_eq!(date, NaiveDate::from_ymd_opt(2026, 8, 1).unwrap());
    }

    #[test]
    fn breaktime_is_persisted_and_undo_restores_boundary() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["LNDM".into()],
            selected_project: 0,
            mode: Mode::Auto,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        let boundary = now_minute() - Duration::minutes(60);
        app.state.active_day = Some(boundary.date_naive());
        app.state.day_started_at = Some(boundary);
        app.state.boundary = Some(boundary);

        app.log_break().unwrap();
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].entry_type, crate::model::EntryType::Break);
        assert!(app.entries[0].duration_minutes >= 60);

        app.perform_undo().unwrap();
        assert!(app.entries.is_empty());
        assert_eq!(app.state.boundary, Some(boundary));
        assert!(load_entries(&app.paths.entries).unwrap().is_empty());
    }

    #[test]
    fn manual_validation_allows_future_intervals() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let app = App::load(paths, config).unwrap();
        let start = DateTime::parse_from_rfc3339("2030-01-01T09:00:00+09:00").unwrap();
        let end = DateTime::parse_from_rfc3339("2030-01-01T10:00:00+09:00").unwrap();
        assert!(app.validate_interval(start, end, false).is_ok());
        assert!(app.validate_interval(start, end, true).is_err());
    }

    #[test]
    fn manual_end_defaults_to_one_hour_after_start() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        app.manual_start = "10:15".into();
        app.refresh_end_default();
        assert_eq!(app.manual_end, "11:15");
        assert_eq!(app.manual_end_cursor, 0);
    }

    #[test]
    fn enter_in_populated_manual_time_field_logs_and_focuses_description() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        app.selected_date = NaiveDate::from_ymd_opt(2030, 1, 1).unwrap();
        app.input = "Completed task".into();
        app.manual_start = "09:00".into();
        app.manual_end = "10:00".into();
        app.manual_field = ManualField::End;

        app.submit_manual_time_field().unwrap();

        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.manual_field, ManualField::Description);
        assert!(app.input.is_empty());
    }

    #[test]
    fn enter_in_blank_manual_time_field_does_not_log() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        app.input = "Completed task".into();
        app.manual_start.clear();
        app.manual_field = ManualField::Start;

        app.submit_manual_time_field().unwrap();

        assert!(app.entries.is_empty());
        assert_eq!(app.manual_field, ManualField::End);
    }

    #[test]
    fn cursor_edits_unicode_text_at_character_boundaries() {
        let mut text = "仕事".to_owned();
        let mut cursor = 1;
        insert_at_cursor(&mut text, &mut cursor, 'の');
        assert_eq!(text, "仕の事");
        remove_before_cursor(&mut text, &mut cursor);
        assert_eq!(text, "仕事");
        assert_eq!(cursor, 1);
    }

    #[test]
    fn manual_time_input_overwrites_and_stays_in_hh_mm_shape() {
        let mut text = "09:00".to_owned();
        let mut cursor = 0;

        for character in ['1', '2', '3', '4', '5'] {
            overwrite_time_character(&mut text, &mut cursor, character);
        }

        assert_eq!(text, "12:34");
        assert_eq!(cursor, 5);
        assert_eq!(text.chars().count(), 5);
        overwrite_time_character(&mut text, &mut cursor, '9');
        assert_eq!(text, "12:34");

        text.clear();
        cursor = 0;
        for character in ['0', '8', '3', '0'] {
            overwrite_time_character(&mut text, &mut cursor, character);
        }
        assert_eq!(text, "08:30");
    }

    #[test]
    fn manual_gap_becomes_break_and_is_undone_with_work() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        let day = app.selected_date;
        let first_start = local_time(day, "09:00").unwrap();
        let first_end = local_time(day, "10:00").unwrap();
        app.entries.push(Entry::new_work(
            "first".into(),
            first_start,
            first_end,
            "A".into(),
            "First".into(),
        ));
        app.manual_start = "11:00".into();
        app.manual_end = "12:00".into();
        app.input = "Second".into();

        app.log_manual().unwrap();
        assert_eq!(app.entries.len(), 3);
        assert_eq!(app.entries[1].entry_type, crate::model::EntryType::Break);
        assert_eq!(app.entries[1].duration_minutes, 60);

        app.perform_undo().unwrap();
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].id, "first");
    }

    #[test]
    fn load_date_and_colour_commands_update_state() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["LNDM".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();

        app.execute_command("/loaddate 20260801").unwrap();
        app.execute_command("/colour LNDM magenta").unwrap();

        assert_eq!(
            app.selected_date,
            NaiveDate::from_ymd_opt(2026, 8, 1).unwrap()
        );
        assert_eq!(
            app.config.project_colours.get("LNDM").map(String::as_str),
            Some("bright-magenta")
        );
        assert_eq!(app.manual_field, ManualField::Description);

        app.execute_command("/setup").unwrap();
        assert!(app.should_setup);
        assert!(app.should_quit);
    }

    #[test]
    fn outdir_is_persisted_and_used_for_translation_prompts() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().join("app data"));
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["LNDM".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        let output = directory.path().join("custom prompts");

        app.execute_command(&format!("/outdir {}", output.display()))
            .unwrap();
        app.execute_command("/translate day").unwrap();
        app.execute_command("/digest").unwrap();

        let configured = app.config.prompt_output_dir.as_deref().unwrap();
        assert_eq!(configured, output.canonicalize().unwrap());
        assert!(
            configured
                .join(format!("translate-day-{}.md", app.selected_date))
                .exists()
        );
        assert!(
            configured
                .join(format!("day-{}.md", app.selected_date))
                .exists()
        );
        let saved = load_config(&app.paths.config).unwrap().unwrap();
        assert_eq!(saved.prompt_output_dir, app.config.prompt_output_dir);
    }

    #[test]
    fn compact_digest_dates_create_single_day_and_range_outputs() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();

        app.execute_command("/digest 20260801").unwrap();
        assert!(app.paths.digests.join("day-2026-08-01.md").exists());

        app.execute_command("/digest 20260801 20260803").unwrap();
        assert!(
            app.paths
                .digests
                .join("range-2026-08-01-to-2026-08-03.md")
                .exists()
        );
        let report = app.report.as_deref().unwrap();
        assert!(report.contains("worklog: 2026-08-01 to 2026-08-03"));
        assert!(report.contains("| 2026-08-03 | 0.00 |"));
    }

    #[test]
    fn digest_command_filters_by_project_code() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into(), "B".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        app.selected_date = NaiveDate::from_ymd_opt(2026, 8, 1).unwrap();
        let start = local_time(app.selected_date, "09:00").unwrap();
        let middle = local_time(app.selected_date, "10:00").unwrap();
        let end = local_time(app.selected_date, "11:00").unwrap();
        app.entries = vec![
            Entry::new_work("1".into(), start, middle, "A".into(), "A task".into()),
            Entry::new_work("2".into(), middle, end, "B".into(), "B task".into()),
        ];

        app.execute_command("/digest day A").unwrap();

        let report = app.report.as_deref().unwrap();
        assert!(report.contains("A task"));
        assert!(!report.contains("B task"));
        assert!(app.paths.digests.join("day-2026-08-01-A.md").exists());
    }

    #[test]
    fn clear_range_removes_inclusive_dates_and_resets_active_boundary() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        let first = DateTime::parse_from_rfc3339("2026-08-01T09:00:00+09:00").unwrap();
        let second = DateTime::parse_from_rfc3339("2026-08-02T09:00:00+09:00").unwrap();
        let third = DateTime::parse_from_rfc3339("2026-08-03T09:00:00+09:00").unwrap();
        app.entries = vec![
            Entry::new_work(
                "1".into(),
                first,
                first + Duration::hours(1),
                "A".into(),
                "First".into(),
            ),
            Entry::new_work(
                "2".into(),
                second,
                second + Duration::hours(1),
                "A".into(),
                "Second".into(),
            ),
            Entry::new_work(
                "3".into(),
                third,
                third + Duration::hours(1),
                "A".into(),
                "Third".into(),
            ),
        ];
        app.state.active_day = Some(second.date_naive());
        app.state.day_started_at = Some(second - Duration::hours(1));
        app.state.boundary = Some(second + Duration::hours(1));

        app.execute_command("/clear 20260801 20260802").unwrap();
        assert_eq!(app.entries.len(), 3);
        assert_eq!(app.confirmation, Some(Confirmation::Clear));
        app.answer_confirmation(true).unwrap();

        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].id, "3");
        assert_eq!(app.state.boundary, app.state.day_started_at);
        assert_eq!(load_entries(&app.paths.entries).unwrap(), app.entries);
    }

    #[test]
    fn clear_without_date_targets_today() {
        let directory = tempdir().unwrap();
        let paths = Paths::at(directory.path().to_path_buf());
        paths.initialize().unwrap();
        let config = Config {
            company_name: "Example".into(),
            project_codes: vec!["A".into()],
            selected_project: 0,
            mode: Mode::Manual,
            project_colours: Default::default(),
            prompt_output_dir: None,
        };
        let mut app = App::load(paths, config).unwrap();
        let today = Local::now().date_naive();
        let start = local_time(today, "12:00").unwrap();
        let end = local_time(today, "13:00").unwrap();
        app.entries.push(Entry::new_work(
            "today".into(),
            start,
            end,
            "A".into(),
            "Today".into(),
        ));

        app.execute_command("/clear").unwrap();

        assert_eq!(app.pending_clear_range, Some((today, today)));
    }
}
