//! The optional `ROOTED_CONFIG` TOML file, with one `[[root]]` section per scanned folder.
//!
//! Mistakes are reported with the line they are on: syntax and type errors by the TOML parser, and
//! the rest from the position recorded for each value.

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Context, anyhow, bail};
use serde::Deserialize;
use toml::Spanned;

use super::Root;
use crate::scanner::ScanRules;
use crate::scanner::exclusions::{DEFAULT_EXCLUSIONS, Exclusions};
use crate::scanner::speed::Speed;
use crate::scheduler::Schedule;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    root: Vec<FileRoot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRoot {
    id: Spanned<String>,
    name: Option<String>,
    path: Spanned<PathBuf>,
    exclude: Option<Spanned<Vec<String>>>,
    #[serde(default)]
    cross_filesystems: bool,
    schedule: Option<Spanned<String>>,
    scheduled_speed: Option<Spanned<String>>,
    manual_speed: Option<Spanned<String>>,
}

/// A root as written in the file, with the line its path is on.
pub struct ParsedRoot {
    pub root: Root,
    pub line: usize,
}

/// Parse the contents of a config file. Paths are returned as written.
pub fn parse(contents: &str) -> anyhow::Result<Vec<ParsedRoot>> {
    let file: File = toml::from_str(contents).map_err(|error| anyhow!("{error}"))?;
    if file.root.is_empty() {
        bail!("the file needs at least one [[root]] section");
    }
    let line_at = |offset: usize| contents[..offset].matches('\n').count() + 1;

    let mut ids = HashSet::new();
    let mut roots = Vec::new();
    for entry in file.root {
        let id_line = line_at(entry.id.span().start);
        let id = entry.id.into_inner();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("line {id_line}: id {id:?} may only use letters, digits, `-` and `_`");
        }
        if !ids.insert(id.clone()) {
            bail!("line {id_line}: id {id:?} is used by more than one root");
        }

        let line = line_at(entry.path.span().start);
        let path = entry.path.into_inner();
        if !path.is_absolute() {
            bail!("line {line}: path {} must be absolute", path.display());
        }

        let exclusions = match entry.exclude {
            None => Exclusions::new(DEFAULT_EXCLUSIONS)?,
            Some(patterns) => {
                let line = line_at(patterns.span().start);
                Exclusions::new(patterns.into_inner())
                    .with_context(|| format!("line {line}: exclude"))?
            }
        };
        let schedule = match entry.schedule {
            None => Schedule::parse("daily")?,
            Some(schedule) => {
                let line = line_at(schedule.span().start);
                Schedule::parse(schedule.get_ref())
                    .with_context(|| format!("line {line}: schedule"))?
            }
        };
        let speed = |value: Option<Spanned<String>>, key, default| match value {
            None => Ok(default),
            Some(value) => {
                let line = line_at(value.span().start);
                Speed::parse(value.get_ref()).with_context(|| format!("line {line}: {key}"))
            }
        };
        let scheduled_speed = speed(entry.scheduled_speed, "scheduled_speed", Speed::Gentle)?;
        let manual_speed = speed(entry.manual_speed, "manual_speed", Speed::Normal)?;
        roots.push(ParsedRoot {
            line,
            root: Root {
                id,
                name: entry.name.unwrap_or_else(|| path.display().to_string()),
                path,
                rules: ScanRules {
                    exclusions,
                    cross_filesystems: entry.cross_filesystems,
                    speed: Speed::Normal,
                },
                schedule,
                scheduled_speed,
                manual_speed,
            },
        });
    }
    Ok(roots)
}
