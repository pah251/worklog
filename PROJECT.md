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
- In manual mode, show description, start, and end fields without requiring `/start`. Tab advances fields; Shift+Tab cycles projects and Ctrl+Shift+Tab cycles backward. Default start to the latest boundary and end to one hour later; `/resettime` restores those defaults.
- In manual mode, Enter in a populated start or end field immediately logs the current entry and returns focus to the description field. Enter on a blank time field only advances focus.
- Manual start and end values use fixed-position `HH:MM` overwrite editing. They accept at most four digits plus the protected colon, and focus begins at the first character so existing defaults can be replaced directly.
- Lay out manual fields as description, start, and end; show the selected project in the description title and focus description by default.
- Convert every gap between consecutive manual entries into a persisted break entry so project, work, and break totals remain consistent.
- Edit every text field at a movable insert cursor using arrow, Home, End, Backspace, and Delete keys. Time fields display the required `HH:MM` format and insert the colon while typing an empty value.
- Assign a stable display color to each project in totals and entry rows.
- Reject zero-length, reversed, future, or overlapping intervals.
- Commands:
  - `/mode auto|manual`
  - `/project add CODE`
  - `/project remove CODE`
  - `/digest [day|week|month] [PROJECT_CODE] [YYYY-MM-DD]`
  - `/digest [YYYYMMDD] [YYYYMMDD]`
  - `/translate day|week|month [YYYY-MM-DD]`
  - `/outdir PATH`
  - `/setup`
  - `/breaktime`
  - `/resettime`
  - `/loaddate YYYYMMDD`
  - `/clear [YYYYMMDD] [YYYYMMDD]`
  - `/colour CODE COLOUR`
  - `/undo`
  - `/end`
  - `/help`
  - `/quit`
- Project removal is blocked if the code appears in existing logs.
- `/undo` requires confirmation and removes the loaded date's latest work entry together with its generated gap break, when present.
- `/clear` requires confirmation and removes entries from today, one `YYYYMMDD` date, or an inclusive two-date range. Clearing the active date restores its automatic boundary to the original day start.
- `/end` warns before discarding elapsed unlogged time.

## Persistence and Outputs

Store these files beneath the OS-specific application data directory:

- `config.toml`: company name, project codes, selected project, mode, project colours, and an optional translation-prompt output directory.
- `state.toml`: active day, start time, and latest automatic boundary.
- `entries.csv`: `id,entry_type,start_at,end_at,duration_minutes,project_code,description,japanese_translation`.
  - `entry_type` is `work` or `break`.
  - Break rows have empty project and translation fields; generated manual gaps carry an internal description so undo can remove the work and gap together.
- `digests/`: Markdown summaries.
- `lndm-examples.md`: editable starter translation examples.
- `prompts/`: exported LNDM translation prompts.

`/outdir PATH` creates the directory when needed and persists its absolute path for future digest and translation-prompt exports. With no configured override, digests and prompts continue to use their separate application-data directories. Translation prompt filenames begin with `translate-` so they cannot collide with digests in a shared directory.

Digests use Markdown tables for project totals, overall worked and break time, and chronological entries. `/digest` defaults to a day digest for the loaded date; one compact `YYYYMMDD` argument selects a day, while two select an inclusive custom range. Weekly, monthly, and custom-range digests contain a row for every date in the period and one decimal-hours column per included project. A project-filtered digest contains only that project's work entries and omits unassigned breaks. Breaks are excluded from project and total-work calculations but included in the chronological entry table for unfiltered digests. Display durations as minutes, `Hh Mm`, and decimal hours.

`/setup` cleanly leaves the terminal UI, reruns the first-launch company and project wizard, saves the replacement configuration, and reopens the UI. Existing entries, timing state, digests, and prompts are retained.

`/translate` exports untranslated LNDM descriptions and the example file into a prompt. No OpenAI API or translation import is included.

## Reliability and Tests

- Persist entries immediately and safely quote CSV content.
- Rewrite CSV atomically for `/undo`; restore the timing boundary to the removed entry’s start.
- Recover active-day state after restart.
- Rewrite CSV atomically for confirmed date-range clearing and restore the active-day boundary when applicable.
- Unit-test automatic timing, manual validation, overlapping intervals, break logging, undo after a break, date periods, and digest totals.
- Verify that breaks never contribute to project or worked-hour totals.
- Test CSV round trips, state recovery, first-run setup, and LNDM prompt generation using temporary directories.
- Run formatting checks, strict Clippy, and the complete test suite.

## Assumptions

- One automatically timed workday can be active at a time. Automatic logging and breaks require `/start`; manual entries do not.
- Manual entries may use times later than the current system clock, but must remain within one date and may not overlap existing entries.
- `/loaddate` changes the date shown, edited, undone, and used as the default digest date. Project colour overrides are saved in configuration and use bright terminal colours.
- The header displays the loaded date together with its day of the week.
- All timestamps use the machine’s local timezone and minute precision.
- Weeks begin on Monday.
- `/breaktime` must be entered after returning; forgetting it requires correcting the records through undo/manual entry.
- LNDM behaves like a normal project except for translation-prompt export.
