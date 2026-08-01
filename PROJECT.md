# Worklog CLI Implementation Plan

## Summary

Build a cross-platform Rust terminal UI for minute-accurate work logging. It will persist projects and entries in the OS user-data directory, support automatic/manual intervals and break tracking, and generate terminal and Markdown digests.

Use `ratatui`, `crossterm`, `chrono`, `csv`, `serde`, `toml`, `directories`, and `anyhow`.

## User Interface and Commands

- Display company name, `worklog`, date, project totals, break total, chronological entries, input fields, and a one-line shortcut hint.
- Run a first-launch wizard for company name and initial project codes.
- `/start` begins the workday at the current local time, rounded down to the minute.
- In automatic mode, plain text plus Enter logs work from the previous boundary to the current time.
- `/breaktime` is entered when returning from a break:
  - Log the interval from the previous boundary through the command time as a break.
  - Do not assign the interval to a project.
  - Move the automatic boundary to the command time so the next work entry starts after the break.
- In manual mode, show project, start, end, and description fields. Tab advances fields; Shift+Tab cycles projects. Default start to the preceding entry’s end.
- Reject zero-length, reversed, future, or overlapping intervals.
- Commands:
  - `/mode auto|manual`
  - `/project add CODE`
  - `/project remove CODE`
  - `/digest day|week|month [YYYY-MM-DD]`
  - `/translate day|week|month [YYYY-MM-DD]`
  - `/breaktime`
  - `/undo`
  - `/end`
  - `/help`
  - `/quit`
- Project removal is blocked if the code appears in existing logs.
- `/undo` requires confirmation, applies only to the active day, and can remove either work or break entries.
- `/end` warns before discarding elapsed unlogged time.

## Persistence and Outputs

Store these files beneath the OS-specific application data directory:

- `config.toml`: company name, project codes, selected project, and mode.
- `state.toml`: active day, start time, and latest automatic boundary.
- `entries.csv`: `id,entry_type,start_at,end_at,duration_minutes,project_code,description,japanese_translation`.
  - `entry_type` is `work` or `break`.
  - Break rows have empty project, description, and translation fields.
- `digests/`: Markdown summaries.
- `lndm-examples.md`: editable starter translation examples.
- `prompts/`: exported LNDM translation prompts.

Digests will show work totals per project, overall worked time, and break time separately. Breaks are excluded from project and total-work calculations but included in the chronological entry list. Display durations as minutes, `Hh Mm`, and decimal hours.

`/translate` exports untranslated LNDM descriptions and the example file into a prompt. No OpenAI API or translation import is included.

## Reliability and Tests

- Persist entries immediately and safely quote CSV content.
- Rewrite CSV atomically for `/undo`; restore the timing boundary to the removed entry’s start.
- Recover active-day state after restart.
- Unit-test automatic timing, manual validation, overlapping intervals, break logging, undo after a break, date periods, and digest totals.
- Verify that breaks never contribute to project or worked-hour totals.
- Test CSV round trips, state recovery, first-run setup, and LNDM prompt generation using temporary directories.
- Run formatting checks, strict Clippy, and the complete test suite.

## Assumptions

- One workday can be active at a time, and logging requires `/start`.
- All timestamps use the machine’s local timezone and minute precision.
- Weeks begin on Monday.
- `/breaktime` must be entered after returning; forgetting it requires correcting the records through undo/manual entry.
- LNDM behaves like a normal project except for translation-prompt export.
