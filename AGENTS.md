# Repository Guidelines

## Project Structure & Module Organization

This repository is a Rust 2024 binary crate named `worklog`. The executable entry point is `src/main.rs`; add focused modules under `src/` as functionality grows (for example, `src/parser.rs` with `mod parser;` in `main.rs`). Keep reusable domain logic separate from command-line input and output. Place integration tests in `tests/`; colocate small unit tests with their implementation in a `#[cfg(test)] mod tests` block. Cargo build artifacts belong in `target/`, which is ignored and must not be committed.

## Build, Test, and Development Commands

- `cargo run` builds and runs the application locally.
- `cargo build` creates a debug build in `target/debug/`.
- `cargo test` runs all unit, integration, and documentation tests.
- `cargo fmt --all -- --check` verifies formatting without changing files.
- `cargo clippy --all-targets --all-features -- -D warnings` runs the Rust linter and treats warnings as failures.
- `cargo check` performs a fast compile-time validation during development.

Run formatting, Clippy, and tests before submitting changes.

## Coding Style & Naming Conventions

Use standard `rustfmt` output with four-space indentation. Follow Rust naming conventions: `snake_case` for modules, functions, variables, and test names; `CamelCase` for structs, enums, and traits; and `SCREAMING_SNAKE_CASE` for constants. Prefer small, single-purpose functions and explicit error propagation with `Result` over panics. Add dependencies only when the standard library or existing code cannot reasonably solve the problem.

## Testing Guidelines

Write a regression test for every bug fix and cover success, failure, and boundary cases for new behavior. Give tests behavior-oriented names such as `rejects_empty_worklog_entry`. There is no coverage threshold yet; prioritize meaningful assertions over line coverage. Run `cargo test` from the repository root.

## Commit & Pull Request Guidelines

The repository has no commit history, so no established convention exists. Use short, imperative commit subjects such as `Add worklog entry parser`, and keep unrelated changes separate. Pull requests should explain the problem and solution, list validation commands run, and link relevant issues. Include terminal output or screenshots when behavior visible to users changes. Keep `Cargo.lock` committed for this application crate.

## Security & Configuration

Never commit credentials, tokens, personal worklog data, or machine-specific configuration. Document any future environment variables in the README and provide safe example values.
