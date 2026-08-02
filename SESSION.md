# Session Handover

## What Was Built

The repository now contains a functional Rust 2024 terminal worklog application. It uses Ratatui/Crossterm for the UI, Chrono for time handling, CSV and TOML for persistence, and the `directories` crate for OS-specific application storage.

Implemented workflows include:

- First-run company and project setup.
- Automatic logging between `/start`, description submissions, `/breaktime`, and `/end`.
- Manual logging without requiring `/start`.
- Persistent project management and bright project-specific colors.
- Table-based daily, weekly, and monthly terminal/Markdown digests, including daily project-hour breakdowns for weekly and monthly periods.
- LNDM prompt export using an editable Markdown examples file.
- Confirmation-based undo and active-day recovery after restart.

The approved specification is maintained in `PROJECT.md`; contributor instructions are in `AGENTS.md`.

## Current Commands and Controls

- `/start`, `/end`, `/breaktime`, `/undo`
- `/mode auto|manual`, `/resettime`
- `/project add CODE`, `/project remove CODE`
- `/colour CODE COLOUR`
- `/loaddate YYYYMMDD`
- `/clear [YYYYMMDD] [YYYYMMDD]`
- `/digest [day|week|month] [PROJECT_CODE] [YYYY-MM-DD]`
- `/digest [YYYYMMDD] [YYYYMMDD]`
- `/translate day|week|month [YYYY-MM-DD]`
- `/outdir [PATH]`
- `/setup`
- `/help`, `/quit`

Shift+Tab cycles projects and Ctrl+Shift+Tab cycles backward. Tab moves through manual fields in description/start/end order. Arrow, Home, End, Backspace, and Delete keys edit at a visible Unicode-aware insert cursor.

Enter in a populated manual start or end field logs the entry immediately and returns focus to the description field. If the focused time field is blank, Enter only advances focus.

Manual time fields use fixed-position overwrite input in `HH:MM` form, never exceed five characters, protect the colon, and place the cursor on the first character when focused or reset.

## Important Behavior

- Manual entries use the loaded date and may contain future clock times.
- Manual entries must be chronological and non-overlapping. A gap after the latest entry is persisted as a break row and included in break totals.
- Generated manual gaps use the internal description `Automatic manual gap`. Undo removes this break together with its associated work entry.
- `/loaddate` changes the displayed, editable, undo, and default digest date for the current process; it is not persisted across launches.
- `/clear` targets today with no argument, one `YYYYMMDD` day with one argument, or an inclusive range with two arguments. It requires `y/n` confirmation, rewrites the CSV atomically, and resets the boundary to the original start when the active day is included.
- `/colour` accepts red, yellow, green, cyan, blue, magenta, or white, with optional `bright-` prefixes. Overrides are stored in `config.toml`.
- `/digest` defaults to the loaded date. One compact `YYYYMMDD` argument exports that day; two export an inclusive custom range with a daily project-hours table. A project argument on a named period exports only that project's work and omits breaks. The existing optional `YYYY-MM-DD` period anchor remains supported.
- `/outdir PATH` creates and persists one absolute directory for digests and translation prompts. Without an override they retain separate default directories. Prompt filenames use a `translate-` prefix to avoid collisions. `/outdir` without a path displays the active/default directories.
- `/setup` exits the TUI, reruns the original company/project wizard, saves a replacement configuration, and reopens the TUI. Work entries and timing state are not deleted.
- Digest totals and chronological entries are Markdown tables. Weekly and monthly digests add a `Date | CODE...` table with decimal hours for every date in the period, including zero-hour dates.
- Automatic timing is restricted to the active date. `/start` switches the selected date back to today.
- For dates without entries, manual time defaults to the current time today or 09:00 on another loaded date. End defaults to one hour later, capped at 23:59.
- The header shows the loaded date and its weekday.

## Persistence

The application data directory contains `config.toml`, `state.toml`, `entries.csv`, `lndm-examples.md`, `digests/`, and `prompts/`. The CSV schema is:

`id,entry_type,start_at,end_at,duration_minutes,project_code,description,japanese_translation`

Configuration migration is backward compatible because `project_colours` and the optional prompt output directory use Serde defaults.

## Verification and Follow-up

The last verification completed successfully:

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test` — 22 tests passed

The TUI has compiled but has not been manually smoke-tested in an interactive terminal during this session. The next agent should run `cargo run`, exercise first-run setup and each input field, and visually check cursor placement, bright colors, Ctrl+Shift+Tab support in the target terminal, and narrow-window layout behavior.
