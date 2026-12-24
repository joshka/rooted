use tempfile::tempdir;

use super::disk::{LISTED, disk, scan};
use crate::db::Repository;

#[test]
fn diff_reports_size_and_file_count_changes() {
    let temp = tempdir().unwrap();
    let repo = Repository::open(&temp.path().join("rooted.db")).unwrap();
    let first = scan(&repo, &disk(&[("a", 3 * LISTED), ("gone", LISTED)]));
    let second = scan(
        &repo,
        &disk(&[("a", 2 * LISTED), ("b", 5 * LISTED), ("c", 1)]),
    );

    let diff = repo.diff_between(first, second, "/scan").unwrap();
    assert_eq!(diff.summary.size_delta_bytes, 3 * LISTED as i64 + 1);
    assert_eq!(diff.summary.file_count_delta, 1);
    let children = diff.children.into_iter();
    let children: Vec<_> = children
        .map(|child| (child.path, child.size_delta_bytes / LISTED as i64))
        .collect();
    assert_eq!(
        children,
        [
            ("/scan/a".into(), -1),
            ("/scan/b".into(), 5),
            ("/scan/gone".into(), -1)
        ]
    );

    let reverse = repo.diff_between(second, first, "/scan").unwrap();
    assert_eq!(
        reverse.summary.size_delta_bytes,
        -diff.summary.size_delta_bytes
    );
}
