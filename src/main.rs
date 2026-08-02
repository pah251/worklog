mod app;
mod model;
mod report;
mod storage;
mod ui;

use std::collections::BTreeMap;
use std::io::{self, Write};

use anyhow::Result;

use crate::{
    app::App,
    model::{Config, Mode},
    storage::{Paths, save_config},
};

fn main() -> Result<()> {
    let paths = Paths::discover()?;
    paths.initialize()?;
    let mut config = match App::existing_config(&paths)? {
        Some(config) => config,
        None => first_run_setup(&paths)?,
    };
    loop {
        let mut app = App::load(paths.clone(), config)?;
        ui::run(&mut app)?;
        if !app.should_setup {
            return Ok(());
        }
        config = first_run_setup(&paths)?;
    }
}

fn first_run_setup(paths: &Paths) -> Result<Config> {
    println!("Welcome to worklog. Let's configure your workspace.");
    let company_name = prompt("Company name", "Company")?;
    let project_text = prompt("Project codes (comma-separated)", "LNDM")?;
    let mut config = Config {
        company_name,
        project_codes: project_text.split(',').map(str::to_owned).collect(),
        selected_project: 0,
        mode: Mode::Auto,
        project_colours: BTreeMap::new(),
        prompt_output_dir: None,
    };
    config.normalize();
    save_config(&paths.config, &config)?;
    println!("Configuration saved to {}", paths.config.display());
    Ok(config)
}

fn prompt(label: &str, default: &str) -> Result<String> {
    print!("{label} [{default}]: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let value = input.trim();
    Ok(if value.is_empty() {
        default.to_owned()
    } else {
        value.to_owned()
    })
}
