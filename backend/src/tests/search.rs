use std::time::Instant;

use tempfile::tempdir;

use super::disk::{LISTED, disk, scan};
use crate::db::Repository;
use crate::db::search::Search;
use crate::domain::SearchResponse;

fn repository() -> (tempfile::TempDir, Repository) {
    let temp = tempdir().unwrap();
    let repository = Repository::open(&temp.path().join("rooted.db")).unwrap();
    (temp, repository)
}

fn search(repository: &Repository, path: &str, search: Search) -> SearchResponse {
    let response = repository.search("/scan", path, None, &search).unwrap();
    response.unwrap()
}

fn named(text: &str) -> Search {
    Search {
        text: text.into(),
        ..Search::default()
    }
}

fn paths(response: &SearchResponse) -> Vec<&str> {
    let results = response.results.iter();
    results.map(|hit| hit.path.as_str()).collect()
}

#[test]
fn matches_part_of_a_name_in_any_case_largest_first() {
    let (_temp, repository) = repository();
    scan(
        &repository,
        &disk(&[
            ("media/Holiday.ISO", 3 * LISTED),
            ("media/old/holiday.iso", 2 * LISTED),
            ("media/ÉTÉ.mov", LISTED),
            ("holidays/a.bin", 9 * LISTED),
            ("holiday-note", 1),
        ]),
    );

    let found = search(&repository, "/scan", named("HOLIDAY"));
    assert_eq!(found.total, 3);
    assert_eq!(
        paths(&found),
        [
            "/scan/holidays",
            "/scan/media/Holiday.ISO",
            "/scan/media/old/holiday.iso"
        ]
    );
    let below = search(&repository, "/scan/media/old", named("holiday"));
    assert_eq!(paths(&below), ["/scan/media/old/holiday.iso"]);
    let accented = search(&repository, "/scan", named("été"));
    assert_eq!(paths(&accented), ["/scan/media/ÉTÉ.mov"]);
}

#[test]
fn without_text_the_largest_files_are_listed_and_filtered() {
    let (_temp, repository) = repository();
    let mut files = disk(&[("a/x.log", 500 * LISTED), ("b/y.iso", 400 * LISTED)]);
    for file in 1..=150 {
        files.insert(format!("many/{file}.dat"), file * LISTED);
    }
    scan(&repository, &files);

    let largest = search(&repository, "/scan", Search::default());
    assert_eq!((largest.total, largest.results.len()), (152, 100));
    assert_eq!(
        paths(&largest)[..3],
        ["/scan/a/x.log", "/scan/b/y.iso", "/scan/many/150.dat"]
    );

    let filtered = Search {
        extension: ".ISO".into(),
        min_size_bytes: 300 * LISTED,
        ..Search::default()
    };
    assert_eq!(
        paths(&search(&repository, "/scan", filtered)),
        ["/scan/b/y.iso"]
    );
}

#[test]
fn removed_files_are_not_found_and_wildcards_are_plain_text() {
    let (_temp, repository) = repository();
    let odd = "100%_\"it's\"\u{fffd}";
    scan(
        &repository,
        &disk(&[(odd, LISTED), ("gone", LISTED), ("100ab", LISTED)]),
    );
    scan(&repository, &disk(&[(odd, LISTED), ("100ab", LISTED)]));

    assert_eq!(search(&repository, "/scan", named("gone")).total, 0);
    for text in ["%", "_", "\"it's\"", "\u{fffd}"] {
        assert_eq!(search(&repository, "/scan", named(text)).total, 1, "{text}");
    }
    let missing = repository.search("/scan", "/scan/nope", None, &Search::default());
    assert!(missing.unwrap().is_none());
}

/// Run with `cargo test --release -- --ignored --nocapture benchmark_search`.
#[test]
#[ignore = "a measurement, not a check"]
fn benchmark_search() {
    let (_temp, repository) = repository();
    let files = (0..1_000_000u64)
        .map(|file| {
            let path = format!("d{}/e{}/file-{file}.dat", file % 100, file % 10_000);
            (path, LISTED + file)
        })
        .collect();
    scan(&repository, &files);

    for (label, query) in [
        ("rare text", named("file-99999")),
        ("common text", named("file")),
        ("largest files", Search::default()),
    ] {
        let mut times = Vec::new();
        let mut total = 0;
        for _ in 0..15 {
            let started = Instant::now();
            total = repository
                .search("/scan", "/scan", None, &query)
                .unwrap()
                .unwrap()
                .total;
            times.push(started.elapsed());
        }
        times.sort();
        println!(
            "{label}: {total} matches, fastest {:?}, median {:?}",
            times[0], times[7]
        );
    }
}
