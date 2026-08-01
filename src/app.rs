use anyhow::{Context, Result, bail};
use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveTime, TimeZone, Timelike};

use crate::{
    model::{Config, Entry, Mode, PeriodKind, WorkState, overlaps},
    report::{save_digest, save_translation_prompt},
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
}

pub struct App {
    pub paths: Paths,
    pub config: Config,
    pub state: WorkState,
    pub entries: Vec<Entry>,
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
    pub should_quit: bool,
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
            should_quit: false,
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
    }

    pub fn insert_character(&mut self, character: char) {
        let is_time = self.config.mode == Mode::Manual
            && matches!(self.manual_field, ManualField::Start | ManualField::End);
        if is_time && !character.is_ascii_digit() && character != ':' {
            return;
        }
        let (text, cursor) = self.active_editor_mut();
        insert_at_cursor(text, cursor, character);
        if is_time {
            auto_insert_time_colon(text, cursor);
        }
    }

    pub fn backspace(&mut self) {
        let (text, cursor) = self.active_editor_mut();
        remove_before_cursor(text, cursor);
    }

    pub fn delete(&mut self) {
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

    pub fn answer_confirmation(&mut self, accepted: bool) -> Result<()> {
        let Some(action) = self.confirmation.take() else {
            return Ok(());
        };
        if !accepted {
            self.status = "Cancelled".into();
            return Ok(());
        }
        match action {
            Confirmation::Undo => self.perform_undo(),
            Confirmation::EndDiscard => self.finish_day(),
        }
    }

    fn execute_command(&mut self, command: &str) -> Result<()> {
        let parts: Vec<_> = command.split_whitespace().collect();
        match parts.as_slice() {
            ["/start"] => self.start_day(),
            ["/breaktime"] => self.log_break(),
            ["/mode", mode] => self.set_mode(mode),
            ["/project", "add", code] => self.add_project(code),
            ["/project", "remove", code] => self.remove_project(code),
            ["/digest", period] => self.create_digest(period, None),
            ["/digest", period, date] => self.create_digest(period, Some(date)),
            ["/translate", period] => self.create_translation_prompt(period, None),
            ["/translate", period, date] => self.create_translation_prompt(period, Some(date)),
            ["/undo"] => self.request_undo(),
            ["/resettime"] => {
                self.reset_manual_times();
                Ok(())
            }
            ["/end"] => self.request_end(),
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
        let day = Local::now().date_naive();
        let description = self.input.trim();
        if description.is_empty() {
            bail!("description cannot be empty");
        }
        let start = local_time(day, &self.manual_start)?;
        let end = local_time(day, &self.manual_end)?;
        self.validate_interval(start, end, false)?;
        let entry = Entry::new_work(
            self.next_id(end),
            start,
            end,
            self.config.selected_code().to_owned(),
            description.to_owned(),
        );
        self.add_entry(entry)?;
        if self.state.active_day == Some(day) {
            self.state.boundary = Some(end);
            save_state(&self.paths.state, &self.state)?;
        }
        self.input.clear();
        self.input_cursor = 0;
        self.manual_start = end.format("%H:%M").to_string();
        self.manual_start_cursor = self.manual_start.len();
        self.refresh_end_default();
        self.manual_field = ManualField::End;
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

    fn create_digest(&mut self, period: &str, date: Option<&str>) -> Result<()> {
        let (period, anchor) = parse_period(period, date)?;
        let (path, text) = save_digest(&self.paths, &self.config, &self.entries, period, anchor)?;
        self.report = Some(text);
        self.status = format!("Saved {}", path.display());
        Ok(())
    }

    fn create_translation_prompt(&mut self, period: &str, date: Option<&str>) -> Result<()> {
        let (period, anchor) = parse_period(period, date)?;
        let path = save_translation_prompt(&self.paths, &self.entries, period, anchor)?;
        self.status = format!("Saved translation prompt to {}", path.display());
        Ok(())
    }

    fn request_undo(&mut self) -> Result<()> {
        let day = self
            .state
            .active_day
            .unwrap_or_else(|| Local::now().date_naive());
        if !self
            .entries
            .iter()
            .any(|entry| entry.start_at.date_naive() == day)
        {
            bail!("there is no entry to undo today");
        }
        self.confirmation = Some(Confirmation::Undo);
        self.status = "Undo the most recent entry? (y/n)".into();
        Ok(())
    }

    fn perform_undo(&mut self) -> Result<()> {
        let day = self
            .state
            .active_day
            .unwrap_or_else(|| Local::now().date_naive());
        let index = self
            .entries
            .iter()
            .rposition(|entry| entry.start_at.date_naive() == day)
            .context("there is no entry to undo today")?;
        let removed = self.entries.remove(index);
        if let Err(error) = save_entries(&self.paths.entries, &self.entries) {
            self.entries.insert(index, removed);
            return Err(error);
        }
        self.state.boundary = Some(removed.start_at);
        save_state(&self.paths.state, &self.state)?;
        self.prepare_manual_fields();
        self.status = "Removed the most recent entry".into();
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
        self.manual_start_cursor = self.manual_start.chars().count();
        self.refresh_end_default();
        self.manual_field = ManualField::Start;
        self.status = format!("Manual start reset to {}", self.manual_start);
    }

    fn default_manual_start(&self) -> DateTime<FixedOffset> {
        let today = Local::now().date_naive();
        self.state
            .boundary
            .filter(|boundary| boundary.date_naive() == today)
            .or_else(|| {
                self.entries
                    .iter()
                    .filter(|entry| entry.end_at.date_naive() == today)
                    .map(|entry| entry.end_at)
                    .max()
            })
            .unwrap_or_else(now_minute)
    }

    fn refresh_end_default(&mut self) {
        let Ok(start) = NaiveTime::parse_from_str(self.manual_start.trim(), "%H:%M") else {
            return;
        };
        let end_minutes =
            (i64::from(start.hour()) * 60 + i64::from(start.minute()) + 60).min(23 * 60 + 59);
        self.manual_end = format!("{:02}:{:02}", end_minutes / 60, end_minutes % 60);
        self.manual_end_cursor = self.manual_end.chars().count();
    }

    pub fn today_entries(&self) -> Vec<&Entry> {
        let today = Local::now().date_naive();
        self.entries
            .iter()
            .filter(|entry| entry.start_at.date_naive() == today)
            .collect()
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

fn parse_period(period: &str, date: Option<&str>) -> Result<(PeriodKind, NaiveDate)> {
    let period = PeriodKind::parse(period).context("period must be day, week, or month")?;
    let anchor = match date {
        Some(value) => NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .with_context(|| format!("invalid date {value:?}; use YYYY-MM-DD"))?,
        None => Local::now().date_naive(),
    };
    Ok((period, anchor))
}

fn help_text() -> &'static str {
    "# Commands\n\n/start — begin automatic timing\n/breaktime — log elapsed time as a break when returning\n/mode auto|manual — choose entry mode\n/resettime — reset manual start to the latest boundary\n/project add|remove CODE — manage projects\n/digest day|week|month [YYYY-MM-DD] — show and save a digest\n/translate day|week|month [YYYY-MM-DD] — export an LNDM prompt\n/undo — remove today's last entry\n/end — end automatic timing\n/quit — exit\n\nShift+Tab cycles projects; Ctrl+Shift+Tab reverses. Tab moves between manual fields. Arrow/Home/End keys move the cursor. Esc closes this view."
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

fn auto_insert_time_colon(text: &mut String, cursor: &mut usize) {
    if !text.contains(':') && text.len() == 2 && text.chars().all(|value| value.is_ascii_digit()) {
        text.push(':');
        *cursor += 1;
    }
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
        let (kind, date) = parse_period("day", Some("2026-08-01")).unwrap();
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
        };
        let mut app = App::load(paths, config).unwrap();
        app.manual_start = "10:15".into();
        app.refresh_end_default();
        assert_eq!(app.manual_end, "11:15");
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
}
