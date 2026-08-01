use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use directories::ProjectDirs;

use crate::model::{Config, Entry, WorkState};

const EXAMPLE_TEMPLATE: &str = r#"# LNDM Japanese worklog examples

Add approved Japanese worklog templates and examples here. The `/translate`
command includes this file verbatim when it creates a prompt.

## Examples

- English: Investigated and corrected the reported issue.
- Japanese: （承認済みの表現に置き換えてください）
"#;

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub state: PathBuf,
    pub entries: PathBuf,
    pub digests: PathBuf,
    pub prompts: PathBuf,
    pub examples: PathBuf,
}

impl Paths {
    pub fn discover() -> Result<Self> {
        let dirs = ProjectDirs::from("com", "worklog", "worklog")
            .context("could not determine the application data directory")?;
        Ok(Self::at(dirs.data_local_dir().to_path_buf()))
    }

    pub fn at(root: PathBuf) -> Self {
        Self {
            config: root.join("config.toml"),
            state: root.join("state.toml"),
            entries: root.join("entries.csv"),
            digests: root.join("digests"),
            prompts: root.join("prompts"),
            examples: root.join("lndm-examples.md"),
            root,
        }
    }

    pub fn initialize(&self) -> Result<()> {
        fs::create_dir_all(&self.root)?;
        fs::create_dir_all(&self.digests)?;
        fs::create_dir_all(&self.prompts)?;
        if !self.examples.exists() {
            fs::write(&self.examples, EXAMPLE_TEMPLATE)?;
        }
        Ok(())
    }
}

pub fn load_config(path: &Path) -> Result<Option<Config>> {
    load_toml(path)
}

pub fn save_config(path: &Path, config: &Config) -> Result<()> {
    write_atomic(path, toml::to_string_pretty(config)?.as_bytes())
}

pub fn load_state(path: &Path) -> Result<WorkState> {
    Ok(load_toml(path)?.unwrap_or_default())
}

pub fn save_state(path: &Path, state: &WorkState) -> Result<()> {
    write_atomic(path, toml::to_string_pretty(state)?.as_bytes())
}

fn load_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !path.exists() {
        return Ok(None);
    }
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    Ok(Some(toml::from_str(&text).with_context(|| {
        format!("failed to parse {}", path.display())
    })?))
}

pub fn load_entries(path: &Path) -> Result<Vec<Entry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let mut reader = csv::Reader::from_path(path)?;
    reader
        .deserialize()
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("failed to parse entries.csv")
}

pub fn save_entries(path: &Path, entries: &[Entry]) -> Result<()> {
    let temp = path.with_extension("csv.tmp");
    {
        let mut writer = csv::Writer::from_path(&temp)?;
        for entry in entries {
            writer.serialize(entry)?;
        }
        writer.flush()?;
    }
    replace_file(&temp, path)
}

pub fn append_entry(path: &Path, entry: &Entry) -> Result<()> {
    let exists = path.exists() && fs::metadata(path)?.len() > 0;
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let mut writer = csv::WriterBuilder::new()
        .has_headers(!exists)
        .from_writer(file);
    writer.serialize(entry)?;
    writer.flush()?;
    Ok(())
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("data");
    let temp = path.with_extension(format!("{extension}.tmp"));
    fs::write(&temp, bytes)?;
    replace_file(&temp, path)
}

fn replace_file(temp: &Path, destination: &Path) -> Result<()> {
    let backup = destination.with_extension("bak");
    if backup.exists() {
        fs::remove_file(&backup)?;
    }
    if destination.exists() {
        fs::rename(destination, &backup)?;
    }
    if let Err(error) = fs::rename(temp, destination) {
        if backup.exists() {
            let _ = fs::rename(&backup, destination);
        }
        bail!("failed to replace {}: {error}", destination.display());
    }
    if backup.exists() {
        fs::remove_file(backup)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use tempfile::tempdir;

    use super::*;
    use crate::model::Entry;

    #[test]
    fn entries_round_trip_quoted_text() {
        let directory = tempdir().unwrap();
        let path = directory.path().join("entries.csv");
        let start = DateTime::parse_from_rfc3339("2026-08-01T09:00:00+09:00").unwrap();
        let end = DateTime::parse_from_rfc3339("2026-08-01T09:30:00+09:00").unwrap();
        let entry = Entry::new_work(
            "1".into(),
            start,
            end,
            "LNDM".into(),
            "reviewed, tested".into(),
        );
        append_entry(&path, &entry).unwrap();
        assert_eq!(load_entries(&path).unwrap(), vec![entry]);
    }
}
