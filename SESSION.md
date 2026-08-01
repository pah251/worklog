# Session Handover

## What Was Built

The repository now contains a functional Rust 2024 terminal worklog application. It uses Ratatui/Crossterm for the UI, Chrono for time handling, CSV and TOML for persistence, and the `directories` crate for OS-specific application storage.

Implemented workflows include:

- First-run company and project setup.
- Automatic logging between `/start`, description submissions, `/breaktime`, and `/end`.
- Manual logging without requiring `/start`.
- Persistent project management and bright project-specific colors.
- Daily, weekly, and monthly terminal/Markdown digests.
- LNDM prompt export using an editable Markdown examples file.
- Confirmation-based undo and active-day recovery after restart.

The approved specification is maintained in `PROJECT.md`; contributor instructions are in `AGENTS.md`.

## Current Commands and Controls

- `/start`, `/end`, `/breaktime`, `/undo`
- `/mode auto|manual`, `/resettime`
- `/project add CODE`, `/project remove CODE`
- `/colour CODE COLOUR`
- `/loaddate YYYYMMDD`
- `/digest day|week|month [YYYY-MM-DD]`
- `/translate day|week|month [YYYY-MM-DD]`
- `/help`, `/quit`

Shift+Tab cycles projects and Ctrl+Shift+Tab cycles backward. Tab moves through manual fields in description/start/end order. Arrow, Home, End, Backspace, and Delete keys edit at a visible Unicode-aware insert cursor.

## Important Behavior

- Manual entries use the loaded date and may contain future clock times.
- Manual entries must be chronological and non-overlapping. A gap after the latest entry is persisted as a break row and included in break totals.
- Generated manual gaps use the internal description `Automatic manual gap`. Undo removes this break together with its associated work entry.
- `/loaddate` changes the displayed, editable, undo, and default digest date for the current process; it is not persisted across launches.
- `/colour` accepts red, yellow, green, cyan, blue, magenta, or white, with optional `bright-` prefixes. Overrides are stored in `config.toml`.
- Automatic timing is restricted to the active date. `/start` switches the selected date back to today.
- For dates without entries, manual time defaults to the current time today or 09:00 on another loaded date. End defaults to one hour later, capped at 23:59.

## Persistence

The application data directory contains `config.toml`, `state.toml`, `entries.csv`, `lndm-examples.md`, `digests/`, and `prompts/`. The CSV schema is:

`id,entry_type,start_at,end_at,duration_minutes,project_code,description,japanese_translation`

Configuration migration is backward compatible because the new `project_colours` map uses Serde defaults.

## Verification and Follow-up

The last verification completed successfully:

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test` — 12 tests passed

The TUI has compiled but has not been manually smoke-tested in an interactive terminal during this session. The next agent should run `cargo run`, exercise first-run setup and each input field, and visually check cursor placement, bright colors, Ctrl+Shift+Tab support in the target terminal, and narrow-window layout behavior.
