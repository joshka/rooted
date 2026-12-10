use crate::scanner::tree::{Counted, NodeKind, ScanTree};
use crate::scanner::walk::{DirectoryId, FileId, FoundEntry, FoundKind, ROOT};

const SHARED: FileId = FileId {
    device: 1,
    inode: 42,
};

fn entry(name: &str, parent: Option<DirectoryId>, kind: FoundKind, bytes: u64) -> FoundEntry {
    FoundEntry {
        name: name.into(),
        parent,
        kind,
        allocated_bytes: bytes,
        apparent_bytes: bytes + 1,
        modified_at: None,
    }
}

fn folder(name: &str, parent: DirectoryId, id: DirectoryId) -> FoundEntry {
    entry(name, Some(parent), FoundKind::Directory(id), 0)
}

fn file(name: &str, parent: DirectoryId, bytes: u64) -> FoundEntry {
    let kind = FoundKind::File { hard_link: None };
    entry(name, Some(parent), kind, bytes)
}

fn link(name: &str, parent: DirectoryId) -> FoundEntry {
    let kind = FoundKind::File {
        hard_link: Some(SHARED),
    };
    entry(name, Some(parent), kind, 100)
}

/// Build a tree from entries below a root, without touching the disk.
fn tree(entries: impl IntoIterator<Item = FoundEntry>) -> ScanTree {
    let mut tree = ScanTree::default();
    let root = entry("scan", None, FoundKind::Directory(ROOT), 0);
    for entry in std::iter::once(root).chain(entries) {
        tree.add(entry).unwrap();
    }
    tree
}

fn counted(tree: &ScanTree, path: &str) -> Counted {
    (0..tree.nodes().len())
        .find(|&id| tree.names(id).join("/") == path)
        .map(|id| tree.nodes()[id].counted)
        .unwrap_or_else(|| panic!("no node at {path:?}"))
}

#[test]
fn folder_totals_include_everything_below() {
    let tree = tree([
        folder("a", ROOT, 1),
        folder("b", 1, 2),
        file("top", ROOT, 1),
        file("middle", 1, 10),
        file("bottom", 2, 100),
        entry("pointer", Some(2), FoundKind::Symlink, 0),
    ]);

    let root = &tree.nodes()[0];
    assert_eq!(root.kind, NodeKind::Directory);
    assert_eq!(root.child_count, 2);
    assert_eq!(root.counted.allocated_bytes, 111);
    assert_eq!(root.counted.apparent_bytes, 115);
    assert_eq!(root.counted.files, 3);
    assert_eq!(counted(&tree, "a").allocated_bytes, 110);
    assert_eq!(counted(&tree, "a/b").allocated_bytes, 100);
}

#[test]
fn hard_links_are_counted_under_the_first_name_whatever_the_order() {
    let folders = || [folder("a", ROOT, 1), folder("b", ROOT, 2)];
    let links = [("x", 2), ("z", 1), ("y", 1)];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let tree = tree(
            folders()
                .into_iter()
                .chain(order.map(|index| link(links[index].0, links[index].1))),
        );
        assert_eq!(counted(&tree, "").allocated_bytes, 100);
        assert_eq!(counted(&tree, "").files, 1);
        assert_eq!(counted(&tree, "a").allocated_bytes, 100);
        assert_eq!(counted(&tree, "a/y").allocated_bytes, 100);
        assert_eq!(counted(&tree, "a/z"), Counted::default());
        assert_eq!(counted(&tree, "b"), Counted::default());
    }
}

#[test]
fn an_entry_without_its_folder_is_an_error() {
    let mut tree = tree([]);
    let error = tree.add(file("orphan", 7, 1)).unwrap_err();
    assert!(error.to_string().contains("orphan"));
}
