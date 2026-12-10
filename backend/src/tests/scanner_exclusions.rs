use std::ffi::OsStr;
use std::path::Path;

use crate::scanner::exclusions::{DEFAULT_EXCLUSIONS, Exclusions};

fn excluded(patterns: &[&str], path: &str) -> bool {
    let path = Path::new(path);
    Exclusions::new(patterns).unwrap().matches(
        Path::new("/scan"),
        path.parent().unwrap(),
        path.file_name().unwrap_or(OsStr::new("")),
    )
}

#[test]
fn snapshot_folders_are_excluded_by_default() {
    for name in [".snapshot", ".snapshots", "#snapshot", ".zfs"] {
        assert!(excluded(DEFAULT_EXCLUSIONS, &format!("/scan/data/{name}")));
    }
    assert!(!excluded(DEFAULT_EXCLUSIONS, "/scan/data/snapshot"));
}

#[test]
fn a_pattern_without_a_slash_matches_names_at_any_depth() {
    assert!(excluded(&["*.tmp"], "/scan/a.tmp"));
    assert!(excluded(&["*.tmp"], "/scan/deep/down/a.tmp"));
    assert!(excluded(&["cache/"], "/scan/deep/cache"));
    assert!(!excluded(&["cache"], "/scan/deep/cached"));
}

#[test]
fn a_pattern_with_a_slash_matches_the_path_from_the_root() {
    assert!(excluded(&["/cache"], "/scan/cache"));
    assert!(!excluded(&["/cache"], "/scan/home/cache"));
    assert!(excluded(&["home/*/cache"], "/scan/home/ann/cache"));
    assert!(!excluded(&["home/*/cache"], "/scan/home/ann/app/cache"));
    assert!(excluded(&["home/**/cache"], "/scan/home/ann/app/cache"));
}

#[test]
fn an_invalid_pattern_is_named_in_the_error() {
    let error = Exclusions::new(["ok", "[oops"]).unwrap_err();
    assert!(format!("{error:#}").contains("[oops"));
}
