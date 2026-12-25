//! Deciding what a rescan of one folder may read.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail, ensure};

use super::walk::WalkRules;
use crate::db::Repository;

/// The folder a rescan reads.
#[derive(Debug)]
pub struct Target {
    pub path: PathBuf,
    /// False once the folder has been deleted, which the rescan records.
    pub exists: bool,
}

/// Refuse a path that is not plainly inside `root`: one with `..`, or one that goes through a
/// symlink, could reach anywhere.
pub fn check_path(root: &Path, path: &Path) -> anyhow::Result<()> {
    let below = path
        .strip_prefix(root)
        .ok()
        .filter(|below| {
            below
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        })
        .with_context(|| format!("{} is not inside {}", path.display(), root.display()))?;
    // Stored names that were not valid Unicode cannot be turned back into the name on disk.
    ensure!(
        !below
            .to_string_lossy()
            .contains(char::REPLACEMENT_CHARACTER),
        "{} has a name that cannot be rescanned by itself",
        path.display()
    );
    let mut current = root.to_path_buf();
    for part in below.components() {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(metadata) if metadata.is_symlink() => {
                bail!("{} is a symlink", current.display())
            }
            Ok(_) => bail!("{} is not a folder", current.display()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", current.display()));
            }
        }
    }
    Ok(())
}

/// Choose what to read for a rescan of `folder`.
///
/// That is the folder itself, unless the history does not have it yet or it has been deleted along
/// with folders above it. A root that cannot be read is an error, so that an unplugged disk is not
/// recorded as deleted.
pub fn locate(
    repository: &Repository,
    root: &Path,
    folder: &Path,
    rules: &WalkRules,
) -> anyhow::Result<Target> {
    check_path(root, folder)?;
    fs::read_dir(root).with_context(|| format!("read directory {}", root.display()))?;
    let mut path = repository
        .deepest_known_folder(&root.to_string_lossy(), folder)?
        .context("the whole root has to be scanned first")?;
    let gone = |path: &Path| {
        fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    while path != root
        && path
            .parent()
            .is_some_and(|parent| parent != root && gone(parent))
    {
        path.pop();
    }
    ensure!(path != root, "rescan the whole root instead");
    for inside in path.ancestors().take_while(|inside| *inside != root) {
        let (Some(parent), Some(name)) = (inside.parent(), inside.file_name()) else {
            break;
        };
        ensure!(
            !rules.mounts.contains(parent, name) && !rules.exclusions.matches(root, parent, name),
            "{} is left out of scans",
            inside.display()
        );
    }
    let exists = !gone(&path);
    Ok(Target { path, exists })
}
