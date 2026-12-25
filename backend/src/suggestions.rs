//! Folders and files that are probably safe to clear.
//!
//! This runs on the finished scan in memory, which still has the small files that show what a folder
//! is for, such as `Cargo.toml`. A folder that is suggested is not looked into, so suggestions never
//! overlap and their total is real.
//!
//! Several rules are adapted from the reclaim rules of
//! [disktree](https://github.com/tobi/disktree), MIT License, Copyright (c) 2026 Tobi Lütke.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::Path;

use crate::scanner::tree::{NodeId, NodeKind, ScanTree};

/// Anything smaller is not worth the reader's time.
const SMALLEST: u64 = 1024 * 1024;

/// The most suggestions kept for a scan, largest first.
pub const MOST: usize = 200;

/// Why something is suggested, and how to clear it.
#[derive(Debug, Eq, PartialEq)]
pub struct Rule {
    /// Stored with each suggestion, so it must not change.
    pub id: &'static str,
    pub usually_safe: bool,
    pub reason: &'static str,
    /// The tool's own way to clear it, and what that removes.
    pub command: Option<(&'static str, &'static str)>,
}

macro_rules! rules {
    ($($name:ident: $id:literal, $safe:literal, $reason:literal, $command:expr;)*) => {
        $(const $name: Rule = Rule {
            id: $id,
            usually_safe: $safe,
            reason: $reason,
            command: $command,
        };)*
        const RULES: &[&Rule] = &[$(&$name),*];
    };
}

rules! {
    CARGO_TARGET: "cargo-target", true, "Build output: recreated by the next build",
        Some(("cargo clean", "Run it in the project folder. It removes the whole build folder."));
    NODE_MODULES: "node-modules", true,
        "Installed packages: reinstalled by the package manager", None;
    WEB_BUILD: "web-build", true, "Build cache: recreated by the next build", None;
    GRADLE: "gradle", true, "Build cache: recreated by the next build", None;
    TOOL_CACHE: "tool-cache", true, "Tool cache: rebuilt when needed", None;
    NPM_CACHE: "npm-cache", true, "Package cache: downloaded again when needed",
        Some(("npm cache clean --force", "Removes every package npm has cached."));
    CARGO_REGISTRY: "cargo-registry", true, "Downloaded crates: fetched again when needed", None;
    PIP_CACHE: "pip-cache", true, "Package cache: downloaded again when needed",
        Some(("pip cache purge", "Removes every package pip has cached."));
    APT_CACHE: "apt-cache", true, "Package cache: downloaded again when needed",
        Some(("apt-get clean", "Removes downloaded package files, not installed packages."));
    DNF_CACHE: "dnf-cache", true, "Package cache: downloaded again when needed",
        Some(("dnf clean all", "Removes downloaded packages and repository data."));
    PACMAN_CACHE: "pacman-cache", false, "Package cache: old versions may be wanted for a downgrade",
        Some(("paccache -r", "Removes all but the three newest versions of each package."));
    CACHE: "cache", false, "Cache folder: check what its program does without it", None;
    JOURNAL: "journal", false, "System journal",
        Some(("journalctl --vacuum-size=500M", "Removes the oldest journal files."));
    TRASH: "trash", false, "Recycle bin: deleted files that still take up space", None;
    DOCKER_BUILD: "docker-build", false, "Docker build cache",
        Some(("docker builder prune", "Removes build cache that no build is using."));
    CONTAINER_LOG: "container-log", false,
        "Container log: limit it with Docker's log rotation settings", None;
    OLD_LOG: "old-log", false, "Old rotated log", None;
    HOLDS_DATA: "holds-data", false,
        "Looks like it can be recreated, but holds databases, archives or media", None;
}

/// The rule with a stored id.
pub fn rule(id: &str) -> Option<&'static Rule> {
    RULES.iter().copied().find(|rule| rule.id == id)
}

/// Something suggested.
#[derive(Debug)]
pub struct Suggestion {
    pub path: String,
    pub rule: &'static Rule,
    pub size_bytes: u64,
}

/// Look through a scan of the folder at `base`, which is not itself suggested.
pub fn find(base: &Path, tree: &ScanTree) -> Vec<Suggestion> {
    let mut found = Vec::new();
    if tree.nodes().is_empty() {
        return found;
    }
    // The names leading to the folder being looked at.
    let above: Vec<String> = base
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let base = base.to_string_lossy();
    let mut folders: Vec<NodeId> = vec![0];
    while let Some(folder) = folders.pop() {
        let mut names = above.clone();
        names.extend(tree.names(folder).iter().map(|name| name.to_string()));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let siblings: HashSet<&str> = tree
            .children(folder)
            .map(|id| &*tree.nodes()[id].name)
            .collect();
        for id in tree.children(folder) {
            let node = &tree.nodes()[id];
            let size_bytes = node.counted.allocated_bytes;
            if size_bytes < SMALLEST {
                continue;
            }
            let rule = match node.kind {
                NodeKind::Directory => {
                    // Docker's layers. Removing anything by hand breaks containers.
                    if &*node.name == "overlay2" {
                        continue;
                    }
                    let rule = folder_rule(&node.name, &names, &siblings);
                    if rule.is_none() {
                        folders.push(id);
                    }
                    rule.map(|rule| match rule.usually_safe && holds_data(tree, id) {
                        true => &HOLDS_DATA,
                        false => rule,
                    })
                }
                NodeKind::File => file_rule(&node.name, &names),
                NodeKind::Symlink | NodeKind::Other => None,
            };
            if let Some(rule) = rule {
                let inside = tree.names(id).join("/");
                let path = format!("{}/{inside}", base.trim_end_matches('/'));
                found.push(Suggestion {
                    path,
                    rule,
                    size_bytes,
                });
            }
        }
    }
    found.sort_by_key(|suggestion| Reverse(suggestion.size_bytes));
    found.truncate(MOST);
    found
}

/// The rule for the folder `name`, inside the folders `above`, beside `siblings`.
fn folder_rule(name: &str, above: &[&str], siblings: &HashSet<&str>) -> Option<&'static Rule> {
    let beside = |names: &[&str]| names.iter().any(|name| siblings.contains(name));
    let under = |names: &[&str]| above.ends_with(names);
    let rule = match name {
        "target" if beside(&["Cargo.toml"]) => &CARGO_TARGET,
        "node_modules" if beside(&["package.json"]) => &NODE_MODULES,
        ".next" | ".turbo" | ".parcel-cache" if beside(&["package.json"]) => &WEB_BUILD,
        ".gradle"
            if beside(&[
                "build.gradle",
                "build.gradle.kts",
                "settings.gradle",
                "settings.gradle.kts",
            ]) =>
        {
            &GRADLE
        }
        "__pycache__" | ".pytest_cache" | ".mypy_cache" | ".ruff_cache" => &TOOL_CACHE,
        "_cacache" if under(&[".npm"]) => &NPM_CACHE,
        "registry" if under(&[".cargo"]) => &CARGO_REGISTRY,
        "pip" if under(&[".cache"]) => &PIP_CACHE,
        "archives" if under(&["var", "cache", "apt"]) => &APT_CACHE,
        "dnf" if under(&["var", "cache"]) => &DNF_CACHE,
        "pkg" if under(&["var", "cache", "pacman"]) => &PACMAN_CACHE,
        "journal" if under(&["var", "log"]) => &JOURNAL,
        ".Trash" | ".Trashes" | "$RECYCLE.BIN" | "#recycle" => &TRASH,
        "Trash" if under(&[".local", "share"]) => &TRASH,
        _ if name.starts_with(".Trash-") => &TRASH,
        "buildkit" if under(&["docker"]) && beside(&["overlay2"]) => &DOCKER_BUILD,
        // Each program's folder in a cache on its own, so that known ones are told apart.
        _ if under(&[".cache"]) => &CACHE,
        _ => return None,
    };
    Some(rule)
}

/// The rule for the file `name` inside the folders `above`.
fn file_rule(name: &str, above: &[&str]) -> Option<&'static Rule> {
    if name.ends_with("-json.log") && above.iter().rev().nth(1) == Some(&"containers") {
        return Some(&CONTAINER_LOG);
    }
    let in_logs = above.iter().any(|folder| matches!(*folder, "log" | "logs"));
    let (stem, last) = name.rsplit_once('.')?;
    let numbered = !last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit());
    let rotated = (stem.contains(".log") && (numbered || matches!(last, "gz" | "xz" | "zst")))
        || (stem.ends_with(".log") && last == "old");
    (in_logs && rotated).then_some(&OLD_LOG)
}

/// Whether anything inside could be the only copy of something.
fn holds_data(tree: &ScanTree, folder: NodeId) -> bool {
    let mut folders = vec![folder];
    while let Some(folder) = folders.pop() {
        for id in tree.children(folder) {
            let node = &tree.nodes()[id];
            if node.kind == NodeKind::Directory {
                folders.push(id);
                continue;
            }
            let Some((_, extension)) = node.name.rsplit_once('.') else {
                continue;
            };
            let is_large = node.counted.allocated_bytes >= SMALLEST;
            let data = match extension.to_ascii_lowercase().as_str() {
                "db" | "sqlite" | "sqlite3" | "mdb" | "ibd" => true,
                "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "iso"
                | "img" | "dmg" | "mp4" | "mkv" | "mov" | "avi" | "mp3" | "flac" | "wav"
                | "jpg" | "jpeg" | "png" | "heic" | "raw" => is_large,
                _ => false,
            };
            if data {
                return true;
            }
        }
    }
    false
}
