use std::ffi::OsStr;
use std::path::Path;

use crate::config::parse_scan_rules;

fn excludes(setting: Option<&str>, name: &str) -> bool {
    let root = Path::new("/scan");
    parse_scan_rules(setting, None)
        .unwrap()
        .exclusions
        .matches(root, root, OsStr::new(name))
}

#[test]
fn setting_exclusions_replaces_the_defaults() {
    assert!(excludes(None, ".snapshot"));
    assert!(!excludes(Some(""), ".snapshot"));
    assert!(excludes(Some("node_modules, *.iso"), "disc.iso"));
    assert!(!excludes(Some("node_modules, *.iso"), ".snapshot"));
}

#[test]
fn crossing_filesystems_is_off_unless_asked_for() {
    let crosses = |setting| parse_scan_rules(None, setting).map(|rules| rules.cross_filesystems);
    assert!(!crosses(None).unwrap());
    assert!(!crosses(Some("false")).unwrap());
    assert!(crosses(Some("true")).unwrap());
    assert!(crosses(Some("maybe")).is_err());
}
