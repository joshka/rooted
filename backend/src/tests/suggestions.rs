use std::path::Path;

use tempfile::tempdir;

use super::disk::{Disk, LISTED, disk, scan, scan_tree};
use crate::db::Repository;
use crate::domain::SuggestionLevel;
use crate::suggestions::find;

const BIG: u64 = 5 * LISTED;

/// The suggestions for a disk, as path and rule.
fn found(disk: &Disk) -> Vec<(String, &'static str)> {
    let found = find(Path::new("/scan"), &scan_tree(disk));
    let mut found: Vec<_> = found
        .into_iter()
        .map(|suggestion| (suggestion.path, suggestion.rule.id))
        .collect();
    found.sort();
    found
}

#[test]
fn every_rule_matches_its_folder_and_not_a_lookalike() {
    // A file in the suggested place, one that shows what the folder is, and the rule.
    let folders = [
        ("p/target/a", "p/Cargo.toml", "cargo-target"),
        ("p/node_modules/a", "p/package.json", "node-modules"),
        ("p/.next/a", "p/package.json", "web-build"),
        ("p/.gradle/a", "p/build.gradle", "gradle"),
        ("p/__pycache__/a", "", "tool-cache"),
        ("h/.npm/_cacache/a", "", "npm-cache"),
        ("h/.cargo/registry/a", "", "cargo-registry"),
        ("h/.cache/pip/a", "", "pip-cache"),
        ("var/cache/apt/archives/a", "", "apt-cache"),
        ("var/cache/dnf/a", "", "dnf-cache"),
        ("var/cache/pacman/pkg/a", "", "pacman-cache"),
        ("h/.cache/thing/a", "", "cache"),
        ("var/log/journal/a", "", "journal"),
        ("h/.Trash/a", "", "trash"),
        ("h/.local/share/Trash/a", "", "trash"),
        ("x/docker/buildkit/a", "x/docker/overlay2/", "docker-build"),
    ];
    for (file, evidence, rule) in folders {
        let mut matching = disk(&[(file, BIG)]);
        if !evidence.is_empty() {
            matching.insert(evidence.into(), 1);
        }
        let folder = file.rsplit_once('/').unwrap().0;
        assert_eq!(
            found(&matching),
            [(format!("/scan/{folder}"), rule)],
            "{file}"
        );

        // Without the evidence, or with the folder somewhere else, it is not the same thing.
        let lookalike = match evidence {
            "" => disk(&[(&format!("p/{}x/a", folder.rsplit('/').next().unwrap()), BIG)]),
            _ => disk(&[(file, BIG)]),
        };
        assert_eq!(found(&lookalike), [], "{file}");
    }
}

#[test]
fn logs_match_only_where_logs_are() {
    let logs = disk(&[
        ("docker/containers/9f/9f-json.log", BIG),
        ("var/log/app.log.2.gz", BIG),
        ("var/log/live.log", BIG),
        ("backups/dump.log.2.gz", BIG),
        ("data/9f-json.log", BIG),
    ]);
    assert_eq!(
        found(&logs),
        [
            (
                "/scan/docker/containers/9f/9f-json.log".into(),
                "container-log"
            ),
            ("/scan/var/log/app.log.2.gz".into(), "old-log"),
        ]
    );
}

#[test]
fn suggestions_do_not_overlap_and_docker_layers_are_left_alone() {
    let nested = disk(&[
        ("p/package.json", 1),
        ("p/node_modules/dep/package.json", 1),
        ("p/node_modules/dep/node_modules/a", BIG),
        ("docker/overlay2/l/__pycache__/a", BIG),
    ]);
    assert_eq!(
        found(&nested),
        [("/scan/p/node_modules".into(), "node-modules")]
    );
}

#[test]
fn databases_archives_and_media_are_never_usually_safe() {
    for data in ["keep.sqlite", "backup.zip", "holiday.mkv"] {
        let holding = disk(&[("p/Cargo.toml", 1), (&format!("p/target/{data}"), BIG)]);
        assert_eq!(found(&holding), [("/scan/p/target".into(), "holds-data")]);
    }
}

#[test]
fn suggestions_are_saved_with_the_scan_although_small_files_are_not() {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    assert!(repository.suggestions("/scan").unwrap().scan.is_none());
    scan(
        &repository,
        &disk(&[
            ("p/Cargo.toml", 1),
            ("p/target/a", BIG),
            ("h/.Trash/a", 2 * BIG),
        ]),
    );

    let response = repository.suggestions("/scan").unwrap();
    assert_eq!(response.usually_safe_bytes, BIG);
    assert_eq!(response.check_first_bytes, 2 * BIG);
    let first = &response.suggestions[0];
    assert_eq!(first.level, SuggestionLevel::CheckFirst);
    assert_eq!(
        response.suggestions[1].command.as_deref(),
        Some("cargo clean")
    );
}
