//! Walks of real folders. These run on both Linux and macOS.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::Path;

use tempfile::{TempDir, tempdir};

use crate::scanner::exclusions::{DEFAULT_EXCLUSIONS, Exclusions};
use crate::scanner::mounts::{Mount, SkippedMounts, read_mounts};
use crate::scanner::tree::{Node, NodeKind, ScanTree};
use crate::scanner::walk::{WalkEvent, WalkRules, walk};

const MB: usize = 1_000_000;

struct Scanned {
    nodes: BTreeMap<String, Node>,
    unreadable: Vec<String>,
    branches: Vec<String>,
}

impl Scanned {
    fn total(&self) -> u64 {
        self.nodes[""].counted.allocated_bytes
    }
}

fn scan(root: &Path) -> Scanned {
    scan_with(root, SkippedMounts::default())
}

fn scan_with(root: &Path, mounts: SkippedMounts) -> Scanned {
    let exclusions = Exclusions::new(DEFAULT_EXCLUSIONS).unwrap();
    let mut tree = ScanTree::default();
    let mut unreadable = Vec::new();
    let mut branches = Vec::new();
    for event in walk(
        root,
        WalkRules {
            mounts,
            exclusions,
            speed: Default::default(),
        },
    )
    .unwrap()
    {
        match event.unwrap() {
            WalkEvent::Found(entry) => {
                tree.add(entry).unwrap();
            }
            WalkEvent::Unreadable {
                path,
                directory,
                message,
                ..
            } => {
                assert!(!message.is_empty());
                tree.add_unreadable(directory).unwrap();
                let path = path.strip_prefix(root).unwrap();
                unreadable.push(path.to_string_lossy().into_owned());
            }
            WalkEvent::BranchFinished(directory) => {
                let id = tree.directory(directory).unwrap();
                branches.push(tree.names(id).join("/"));
            }
        }
    }
    branches.sort();
    let nodes = tree
        .nodes()
        .iter()
        .enumerate()
        .map(|(id, node)| (tree.names(id).join("/"), node.clone()))
        .collect();
    Scanned {
        nodes,
        unreadable,
        branches,
    }
}

/// Write incompressible data, so compressing filesystems allocate space for all of it.
fn write(path: impl AsRef<Path>, length: usize) {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let contents: Vec<u8> = std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    })
    .take(length)
    .collect();
    let file = fs::File::create(path).unwrap();
    std::io::Write::write_all(&mut &file, &contents).unwrap();
    // Some filesystems only allocate blocks when data reaches the disk.
    file.sync_all().unwrap();
}

/// A 10 MB file, a hard link to it, and a 1 GiB sparse file: the issue's accuracy case.
fn links_and_sparse() -> TempDir {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("a")).unwrap();
    fs::create_dir(root.join("b")).unwrap();
    write(root.join("a/data"), 10 * MB);
    fs::hard_link(root.join("a/data"), root.join("b/link")).unwrap();
    fs::File::create(root.join("b/sparse"))
        .unwrap()
        .set_len(1 << 30)
        .unwrap();
    temp
}

#[test]
fn hard_links_count_once_and_sparse_files_by_allocation() {
    let temp = links_and_sparse();
    let scanned = scan(temp.path());

    assert!(
        (10_000_000..10_500_000).contains(&scanned.total()),
        "{}",
        scanned.total()
    );
    let root = scanned.nodes[""].counted;
    assert_eq!(root.apparent_bytes, 10 * MB as u64 + (1 << 30));
    assert_eq!(root.files, 2);
    assert!(scanned.nodes["a/data"].modified_at.is_some());
    assert_eq!(scanned.nodes["b/link"].counted.allocated_bytes, 0);
}

#[test]
fn symlinks_and_sockets_are_listed_but_not_followed() {
    let temp = tempdir().unwrap();
    let outside = tempdir().unwrap();
    write(outside.path().join("big"), MB);
    fs::create_dir(temp.path().join("real")).unwrap();
    symlink(outside.path(), temp.path().join("folder-link")).unwrap();
    symlink("..", temp.path().join("real/loop")).unwrap();
    let _socket = UnixListener::bind(temp.path().join("socket")).unwrap();

    let scanned = scan(temp.path());

    assert_eq!(scanned.nodes.len(), 5);
    assert_eq!(scanned.nodes["folder-link"].kind, NodeKind::Symlink);
    assert_eq!(scanned.nodes["real/loop"].kind, NodeKind::Symlink);
    assert_eq!(scanned.nodes["socket"].kind, NodeKind::Other);
    assert!(scanned.total() < MB as u64);
    assert!(scanned.unreadable.is_empty());
}

#[test]
fn an_unreadable_folder_is_reported_and_the_rest_is_scanned() {
    let temp = tempdir().unwrap();
    let locked = temp.path().join("outer/locked");
    fs::create_dir_all(&locked).unwrap();
    write(locked.join("hidden"), MB);
    write(temp.path().join("outer/visible"), MB);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let running_as_root = fs::read_dir(&locked).is_ok();

    let scanned = scan(temp.path());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(scanned.nodes.contains_key("outer/locked"));
    assert!(scanned.nodes.contains_key("outer/visible"));
    // Permissions do not stop root, so there is nothing more to check then.
    if !running_as_root {
        assert_eq!(scanned.unreadable, ["outer/locked"]);
        assert_eq!(scanned.nodes["outer/locked"].counted.files, 0);
    }
}

#[test]
fn nested_mounts_are_listed_without_their_contents() {
    let temp = tempdir().unwrap();
    for folder in ["proc", "etc", "var/disk"] {
        fs::create_dir_all(temp.path().join(folder)).unwrap();
    }
    write(temp.path().join("proc/kcore"), MB);
    write(temp.path().join("etc/hosts"), MB);
    write(temp.path().join("var/disk/file"), MB);
    // Mounting needs privileges, so describe the mounts instead of making them.
    let mount = |point: &str, kind: &str| Mount {
        point: temp.path().join(point),
        shows: "/".into(),
        kind: kind.into(),
        filesystem: point.into(),
    };
    let mounts = [
        mount("", "ext4"),
        mount("proc", "proc"),
        mount("etc/hosts", "ext4"),
        mount("var/disk", "ext4"),
    ];

    let scanned = scan_with(
        temp.path(),
        SkippedMounts::choose(&mounts, temp.path(), false),
    );

    assert_eq!(scanned.total(), 0);
    assert!(scanned.nodes.contains_key("proc"));
    assert!(!scanned.nodes.contains_key("proc/kcore"));
    assert!(scanned.nodes.contains_key("etc/hosts"));
    assert!(scanned.nodes.contains_key("var/disk"));
    assert!(!scanned.nodes.contains_key("var/disk/file"));
}

#[test]
fn excluded_entries_are_left_out_entirely() {
    let temp = tempdir().unwrap();
    for folder in [".snapshot", "data/.zfs", "data/kept"] {
        fs::create_dir_all(temp.path().join(folder)).unwrap();
        write(temp.path().join(folder).join("file"), 1000);
    }

    let scanned = scan(temp.path());

    let names: Vec<_> = scanned.nodes.keys().collect();
    assert_eq!(names, ["", "data", "data/kept", "data/kept/file"]);
    assert_eq!(scanned.nodes["data"].child_count, 1);
}

#[test]
fn each_top_level_folder_is_reported_finished() {
    let temp = tempdir().unwrap();
    for folder in ["a/deep/er", "b", "c"] {
        fs::create_dir_all(temp.path().join(folder)).unwrap();
    }
    write(temp.path().join("file"), 1);
    assert_eq!(scan(temp.path()).branches, ["a", "b", "c"]);
}

#[test]
fn a_root_that_cannot_be_read_is_an_error() {
    let temp = tempdir().unwrap();
    let rules = WalkRules {
        mounts: SkippedMounts::default(),
        exclusions: Exclusions::new(DEFAULT_EXCLUSIONS).unwrap(),
        speed: Default::default(),
    };
    assert!(walk(&temp.path().join("missing"), rules).is_err());
}

/// `du` also counts each folder's own blocks, so those are subtracted first.
#[cfg(target_os = "linux")]
#[test]
fn the_total_matches_du() {
    use std::os::unix::fs::MetadataExt;

    let temp = links_and_sparse();
    for index in 0..500 {
        let folder = temp.path().join(format!("many/{}", index % 20));
        fs::create_dir_all(&folder).unwrap();
        write(folder.join(index.to_string()), index * 37);
    }
    // Long enough that the target needs its own block on ext4.
    symlink("x".repeat(200), temp.path().join("many/long-link")).unwrap();

    let scanned = scan(temp.path());

    let output = std::process::Command::new("du")
        .args(["--summarize", "--block-size=1"])
        .arg(temp.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let du: u64 = output.split_whitespace().next().unwrap().parse().unwrap();
    let folders: u64 = scanned
        .nodes
        .iter()
        .filter(|(_, node)| node.kind == NodeKind::Directory)
        .map(|(path, _)| {
            let metadata = fs::metadata(temp.path().join(path)).unwrap();
            metadata.blocks() * 512
        })
        .sum();
    assert_eq!(scanned.total(), du - folders);
}

/// Scan a real folder and print figures to compare with `du`. See `docs/development.md`.
#[test]
#[ignore = "needs ROOTED_BENCH_ROOT"]
fn benchmark() {
    let root = std::env::var("ROOTED_BENCH_ROOT").expect("set ROOTED_BENCH_ROOT to a folder");
    let root = Path::new(&root).canonicalize().unwrap();
    let cross = std::env::var_os("ROOTED_BENCH_CROSS").is_some();
    let rules = WalkRules {
        mounts: SkippedMounts::choose(&read_mounts().unwrap(), &root, cross),
        exclusions: Exclusions::new(DEFAULT_EXCLUSIONS).unwrap(),
        speed: Default::default(),
    };

    let started = std::time::Instant::now();
    let mut tree = ScanTree::default();
    let mut unreadable = 0;
    for event in walk(&root, rules).unwrap() {
        match event.unwrap() {
            WalkEvent::Found(entry) => {
                tree.add(entry).unwrap();
            }
            WalkEvent::Unreadable { .. } => unreadable += 1,
            WalkEvent::BranchFinished(_) => {}
        }
    }
    let elapsed = started.elapsed();
    println!(
        "{} entries in {elapsed:.2?}, {unreadable} unreadable, {:?}",
        tree.nodes().len(),
        tree.nodes()[0].counted
    );
}
