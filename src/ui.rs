use std::{collections::BTreeMap, io, time::Duration};

use anyhow::Result;
use chrono::Timelike;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, Wrap},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{App, ManualField},
    model::{EntryType, Mode},
    report::format_duration,
};

pub fn run(app: &mut App) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_loop(&mut terminal, app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn run_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    while !app.should_quit {
        terminal.draw(|frame| draw(frame, app))?;
        if event::poll(Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            handle_key(app, key.code, key.modifiers);
        }
    }
    Ok(())
}

fn handle_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    if modifiers.contains(KeyModifiers::CONTROL) && code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }
    if app.report.is_some() {
        if matches!(code, KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter) {
            app.report = None;
        }
        return;
    }
    if app.confirmation.is_some() {
        let result = match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => app.answer_confirmation(true),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                app.answer_confirmation(false)
            }
            _ => return,
        };
        if let Err(error) = result {
            app.status = format!("Error: {error:#}");
        }
        return;
    }

    let result = match code {
        KeyCode::BackTab => app.cycle_project(modifiers.contains(KeyModifiers::CONTROL)),
        KeyCode::Tab if app.config.mode == Mode::Manual => {
            app.advance_manual_field();
            Ok(())
        }
        KeyCode::Enter
            if app.config.mode == Mode::Manual
                && app.manual_field != ManualField::Description
                && !app.input.starts_with('/') =>
        {
            app.submit_manual_time_field()
        }
        KeyCode::Enter => app.submit(),
        KeyCode::Backspace => {
            app.backspace();
            Ok(())
        }
        KeyCode::Delete => {
            app.delete();
            Ok(())
        }
        KeyCode::Left => {
            app.move_cursor_left();
            Ok(())
        }
        KeyCode::Right => {
            app.move_cursor_right();
            Ok(())
        }
        KeyCode::Home => {
            app.move_cursor_home();
            Ok(())
        }
        KeyCode::End => {
            app.move_cursor_end();
            Ok(())
        }
        KeyCode::Esc => {
            app.input.clear();
            app.input_cursor = 0;
            app.status = "Input cleared".into();
            Ok(())
        }
        KeyCode::Char(character)
            if !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
        {
            app.insert_character(character);
            Ok(())
        }
        _ => Ok(()),
    };
    if let Err(error) = result {
        app.status = format!("Error: {error:#}");
    }
}

fn draw(frame: &mut ratatui::Frame<'_>, app: &App) {
    if let Some(report) = &app.report {
        let block = Block::default()
            .title(" Report — Esc to close ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan));
        frame.render_widget(
            Paragraph::new(report.as_str())
                .block(block)
                .wrap(Wrap { trim: false }),
            frame.area(),
        );
        return;
    }

    let input_height = if app.config.mode == Mode::Manual {
        5
    } else {
        3
    };
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(5),
            Constraint::Min(6),
            Constraint::Length(input_height),
            Constraint::Length(2),
        ])
        .split(frame.area());

    let active = match (app.state.active_day, app.state.day_started_at) {
        (Some(_), Some(start)) => format!("ACTIVE START: {}", start.format("%H:%M")),
        (Some(_), None) => "ACTIVE".into(),
        _ => "NOT STARTED".into(),
    };
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!("{} — worklog", app.config.company_name),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            " — {} ({}) — {}",
            app.selected_date,
            app.selected_date.format("%A"),
            active
        )),
    ]))
    .block(Block::default().borders(Borders::ALL));
    frame.render_widget(header, areas[0]);

    let current_entries = app.current_entries();
    let mut totals: BTreeMap<&str, i64> = BTreeMap::new();
    let mut breaks = 0;
    for entry in &current_entries {
        match entry.entry_type {
            EntryType::Work => {
                *totals
                    .entry(entry.project_code.as_deref().unwrap_or("Unknown"))
                    .or_default() += entry.duration_minutes;
            }
            EntryType::Break => breaks += entry.duration_minutes,
        }
    }
    let mut total_spans = Vec::new();
    for code in &app.config.project_codes {
        total_spans.push(Span::styled(
            format!(
                " {code}: {} ",
                format_duration(*totals.get(code.as_str()).unwrap_or(&0))
            ),
            if code == app.config.selected_code() {
                Style::default()
                    .fg(Color::Black)
                    .bg(project_color(&app.config, code))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(project_color(&app.config, code))
            },
        ));
    }
    total_spans.push(Span::styled(
        format!(" Breaks: {} ", format_duration(breaks)),
        Style::default().fg(Color::Yellow),
    ));
    frame.render_widget(
        Paragraph::new(Line::from(total_spans))
            .block(
                Block::default()
                    .title(format!(" {} ", app.selected_date))
                    .borders(Borders::ALL),
            )
            .wrap(Wrap { trim: true }),
        areas[1],
    );

    let visible_rows = usize::from(areas[2].height.saturating_sub(3));
    let first_visible = current_entries.len().saturating_sub(visible_rows);
    let rows = current_entries[first_visible..].iter().map(|entry| {
        let project = match entry.entry_type {
            EntryType::Work => entry.project_code.as_deref().unwrap_or("Unknown"),
            EntryType::Break => "BREAK",
        };
        let description = match entry.entry_type {
            EntryType::Work => entry.description.as_str(),
            EntryType::Break => "Break time",
        };
        Row::new(vec![
            Cell::from(format!(
                "{:02}:{:02}-{:02}:{:02}",
                entry.start_at.hour(),
                entry.start_at.minute(),
                entry.end_at.hour(),
                entry.end_at.minute()
            )),
            Cell::from(project).style(match entry.entry_type {
                EntryType::Work => Style::default().fg(project_color(&app.config, project)),
                EntryType::Break => Style::default().fg(Color::Yellow),
            }),
            Cell::from(format!("{}m", entry.duration_minutes)),
            Cell::from(description),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(12),
            Constraint::Length(7),
            Constraint::Min(15),
        ],
    )
    .header(
        Row::new(["Time", "Project", "Minutes", "Description"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(Block::default().title(" Work log ").borders(Borders::ALL));
    frame.render_widget(table, areas[2]);

    match app.config.mode {
        Mode::Auto => {
            let input = Paragraph::new(app.input.as_str()).block(
                Block::default()
                    .title(format!(
                        " [{}] Automatic description ",
                        app.config.selected_code()
                    ))
                    .borders(Borders::ALL)
                    .border_style(
                        Style::default().fg(project_color(&app.config, app.config.selected_code())),
                    ),
            );
            frame.render_widget(input, areas[3]);
            let cursor_x = areas[3].x
                + 1
                + u16::try_from(cursor_width(&app.input, app.active_cursor())).unwrap_or(u16::MAX);
            frame.set_cursor_position((
                cursor_x.min(areas[3].right().saturating_sub(2)),
                areas[3].y + 1,
            ));
        }
        Mode::Manual => draw_manual_input(frame, app, areas[3]),
    }

    let footer = Paragraph::new(vec![
        Line::from(Span::styled(
            &app.status,
            Style::default().fg(Color::Yellow),
        )),
        Line::from("Shift+Tab project  |  Ctrl+Shift+Tab reverse  |  Arrows move  |  /help"),
    ]);
    frame.render_widget(footer, areas[4]);
}

fn draw_manual_input(frame: &mut ratatui::Frame<'_>, app: &App, area: ratatui::layout::Rect) {
    let fields = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(20),
            Constraint::Length(16),
            Constraint::Length(16),
        ])
        .split(area);
    let values = [
        (
            format!("[{}] Manual description", app.config.selected_code()),
            app.input.as_str(),
        ),
        ("Start HH:MM".to_owned(), app.manual_start.as_str()),
        ("End HH:MM".to_owned(), app.manual_end.as_str()),
    ];
    for (index, (title, value)) in values.into_iter().enumerate() {
        let focused = matches!(
            (index, app.manual_field),
            (0, ManualField::Description) | (1, ManualField::Start) | (2, ManualField::End)
        );
        frame.render_widget(
            Paragraph::new(value).block(
                Block::default()
                    .title(format!(" {title} "))
                    .borders(Borders::ALL)
                    .border_style(if focused {
                        Style::default().fg(project_color(&app.config, app.config.selected_code()))
                    } else {
                        Style::default()
                    }),
            ),
            fields[index],
        );
    }
    let field_index = match app.manual_field {
        ManualField::Start => 1,
        ManualField::End => 2,
        ManualField::Description => 0,
    };
    let text = match app.manual_field {
        ManualField::Start => &app.manual_start,
        ManualField::End => &app.manual_end,
        ManualField::Description => &app.input,
    };
    let cursor_x = fields[field_index].x
        + 1
        + u16::try_from(cursor_width(text, app.active_cursor())).unwrap_or(u16::MAX);
    frame.set_cursor_position((
        cursor_x.min(fields[field_index].right().saturating_sub(2)),
        fields[field_index].y + 1,
    ));
}

fn cursor_width(text: &str, character_index: usize) -> usize {
    let byte_index = text
        .char_indices()
        .nth(character_index)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    UnicodeWidthStr::width(&text[..byte_index])
}

fn project_color(config: &crate::model::Config, code: &str) -> Color {
    if let Some(colour) = config.project_colours.get(code) {
        return match colour.as_str() {
            "bright-red" => Color::LightRed,
            "bright-yellow" => Color::LightYellow,
            "bright-green" => Color::LightGreen,
            "bright-cyan" => Color::LightCyan,
            "bright-blue" => Color::LightBlue,
            "bright-magenta" => Color::LightMagenta,
            "white" => Color::White,
            _ => Color::LightCyan,
        };
    }
    const COLORS: [Color; 7] = [
        Color::LightCyan,
        Color::LightGreen,
        Color::LightMagenta,
        Color::LightBlue,
        Color::LightYellow,
        Color::LightRed,
        Color::White,
    ];
    let hash = code.bytes().fold(0usize, |value, byte| {
        value.wrapping_mul(31).wrapping_add(byte as usize)
    });
    COLORS[hash % COLORS.len()]
}
