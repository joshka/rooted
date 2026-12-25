use std::fs;
use std::path::Path;
use std::sync::Arc;

use jiff::Timestamp;
use tempfile::tempdir;

use crate::capacity::Capacity;
use crate::config::parse_scan_rules;
use crate::db::Repository;
use crate::scanner::run_scan;

fn scan(repository: &Arc<Repository>, root: &Path) {
    let scan = repository.start_scan(root.to_str().unwrap(), None).unwrap();
    let rules = parse_scan_rules(None, None).unwrap();
    run_scan(
        Arc::clone(repository),
        scan.id,
        root.into(),
        rules,
        Default::default(),
    )
    .unwrap();
}

#[test]
fn history_follows_a_root_to_its_new_path() {
    let temp = tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let (old, new) = (dir.join("old"), dir.join("new"));
    fs::create_dir_all(old.join("films")).unwrap();
    fs::write(old.join("films/a"), b"data").unwrap();
    let repository = Arc::new(Repository::open(&dir.join("rooted.db")).unwrap());
    let (old_name, new_name) = (old.to_str().unwrap(), new.to_str().unwrap());

    repository.follow_roots(&[("media", old_name)]).unwrap();
    scan(&repository, &old);
    let capacity = Capacity {
        total_bytes: 2,
        used_bytes: 1,
        available_bytes: 1,
    };
    repository
        .add_disk_sample(old_name, Timestamp::now(), capacity)
        .unwrap();
    repository
        .set_alert_state(&format!("scan:{old_name}"), Some(1))
        .unwrap();
    fs::rename(&old, &new).unwrap();
    repository.follow_roots(&[("media", new_name)]).unwrap();

    assert!(repository.list_scans(Some(old_name)).unwrap().is_empty());
    assert_eq!(repository.list_scans(Some(new_name)).unwrap().len(), 1);
    assert!(repository.latest_disk_sample(new_name).unwrap().is_some());
    let sent = repository.alert_state(&format!("scan:{new_name}"));
    assert_eq!(sent.unwrap(), Some(1));
    let films = new.join("films");
    let tree = repository
        .tree(new_name, films.to_str().unwrap(), None, None, 0)
        .unwrap()
        .unwrap();
    assert_eq!(tree.node.file_count, 1);

    // The next scan carries on from the same history.
    scan(&repository, &new);
    let scans = repository.list_scans(Some(new_name)).unwrap();
    assert_eq!(scans[0].previous_scan_id, Some(scans[1].id));
}

#[test]
fn two_roots_can_swap_paths_and_histories_are_never_merged() {
    let temp = tempdir().unwrap();
    let dir = temp.path().canonicalize().unwrap();
    let repository = Arc::new(Repository::open(&dir.join("rooted.db")).unwrap());
    let (a, b) = (dir.join("a"), dir.join("b"));
    for root in [&a, &b] {
        fs::create_dir_all(root).unwrap();
    }
    let (a_name, b_name) = (a.to_str().unwrap(), b.to_str().unwrap());
    repository
        .follow_roots(&[("one", a_name), ("two", b_name)])
        .unwrap();
    scan(&repository, &a);
    scan(&repository, &b);
    let first_of_a = repository.list_scans(Some(a_name)).unwrap()[0].id;

    repository
        .follow_roots(&[("one", b_name), ("two", a_name)])
        .unwrap();
    assert_eq!(
        repository.list_scans(Some(b_name)).unwrap()[0].id,
        first_of_a
    );

    // "one" now has its history at `b`. Pointing it at `a` must not mix it with that of "two".
    repository.follow_roots(&[("one", a_name)]).unwrap();
    assert_eq!(repository.list_scans(Some(a_name)).unwrap().len(), 1);
    assert_eq!(repository.list_scans(Some(b_name)).unwrap().len(), 1);
}
