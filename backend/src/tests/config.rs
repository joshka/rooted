use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use crate::config::{Config, parse_scan_rules};
use crate::db::StorageRules;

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

fn load(vars: &[(&str, &str)]) -> anyhow::Result<Config> {
    Config::from_vars(|name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    })
}

/// Load a config file, with `{dir}` standing for a folder holding `a/b` and `c`.
fn load_file(contents: &str) -> (PathBuf, anyhow::Result<Config>) {
    let temp = tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    fs::create_dir_all(dir.join("a/b")).unwrap();
    fs::create_dir_all(dir.join("c")).unwrap();
    let file = dir.join("rooted.toml");
    fs::write(&file, contents.replace("{dir}", dir.to_str().unwrap())).unwrap();
    let config = load(&[("ROOTED_CONFIG", file.to_str().unwrap())]);
    (dir, config)
}

fn file_error(contents: &str) -> String {
    format!("{:#}", load_file(contents).1.unwrap_err())
}

#[test]
fn a_config_file_sets_up_each_root() {
    let (dir, config) = load_file(
        r#"
[[root]]
id = "a"
name = "Media"
path = "{dir}/a"
exclude = ["*.iso"]

[[root]]
id = "gone"
path = "{dir}/gone"
"#,
    );
    let config = config.unwrap();
    assert_eq!(config.roots[0].name, "Media");
    assert_eq!(config.roots[0].path, dir.join("a"));
    assert_eq!(config.roots[1].name, config.roots[1].path.to_str().unwrap());
    // A missing root is kept and can still be asked for.
    let gone = dir.join("gone");
    assert_eq!(config.resolve_requested_root(gone.to_str()).unwrap(), gone);
    // With several roots, none of them is assumed.
    assert!(config.resolve_requested_root(None).is_err());
}

#[test]
fn config_file_mistakes_name_the_line() {
    let root = "[[root]]\nid = \"a\"\npath = \"{dir}/a\"\n";
    assert!(file_error(&format!("{root}speling = 1\n")).contains("line 4"));
    assert!(file_error(&format!("{root}exclude = [\"[\"]\n")).contains("line 4"));
    let twice = file_error(&format!(
        "{root}[[root]]\nid = \"a\"\npath = \"{{dir}}/c\"\n"
    ));
    assert!(twice.contains("line 5"), "{twice}");
    let inside = file_error(&format!(
        "{root}[[root]]\nid = \"b\"\npath = \"{{dir}}/a/b\"\n"
    ));
    assert!(
        inside.contains("line 6") && inside.contains("counted twice"),
        "{inside}"
    );
}

#[test]
fn a_root_inside_another_is_allowed_when_the_outer_scan_leaves_it_out() {
    let (_, config) = load_file(
        "[[root]]\nid = \"a\"\npath = \"{dir}/a\"\nexclude = [\"b\"]\n\
         [[root]]\nid = \"b\"\npath = \"{dir}/a/b\"\n",
    );
    assert_eq!(config.unwrap().roots.len(), 2);
}

#[test]
fn a_config_file_cannot_be_combined_with_the_variables_it_replaces() {
    let error = load(&[
        ("ROOTED_CONFIG", "/etc/rooted.toml"),
        ("ROOTED_SCAN_ROOTS", "/scan"),
    ])
    .unwrap_err();
    assert!(error.to_string().contains("ROOTED_SCAN_ROOTS"));
}

#[test]
fn storage_settings_are_read_and_checked() {
    let defaults = load(&[("ROOTED_KEEP_ALL_DAYS", "")]).unwrap().storage_rules;
    assert_eq!(defaults, StorageRules::default());
    let rules = load(&[
        ("ROOTED_SMALL_FILE_BYTES", "0"),
        ("ROOTED_KEEP_ALL_DAYS", "7"),
        ("ROOTED_KEEP_WEEKLY_DAYS", "90"),
    ])
    .unwrap()
    .storage_rules;
    assert_eq!(rules.small_file_bytes, 0);
    assert_eq!(rules.retention.keep_all_days, 7);
    assert_eq!(rules.retention.keep_weekly_days, 90);
    assert!(load(&[("ROOTED_KEEP_ALL_DAYS", "a month")]).is_err());
}
