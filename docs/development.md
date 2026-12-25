# Development

## Prerequisites

- Rust 1.92+
- Node 24+
- npm 11+
- just 1.47+

## Local Workflow

The repository uses a `justfile` for the common project commands. Run `just` at the repo root to
see the available recipes.

1. Install frontend dependencies:

```bash
cd frontend
npm install
```

1. Run backend tests:

```bash
just backend-test
```

1. Run frontend tests:

```bash
just frontend-test
```

1. Run browser smoke tests and capture screenshots into ignored local artifacts:

```bash
just frontend-e2e
```

1. Capture the current screenshot set for issue, PR, or release uploads:

```bash
cd frontend
npm run capture:screenshots
```

`npm run test:e2e` uses a deterministic fixture tree. `npm run capture:screenshots` builds a
curated fixture from the rooted repository itself so the published README images match the project
without depending on local build artifacts or tool caches.

Set `ROOTED_E2E_PORT` if port 3000 is in use.

The frontend build fails if the app's JavaScript grows past 100 kB compressed. Draw charts as small
SVGs instead of adding a chart library.

When you need a treemap of the rooted repository rather than the synthetic `alpha` and `beta`
fixture directories, use `cd frontend && npm run capture:screenshots` and inspect
`.artifacts/playwright/screenshots/treemap.png`.

1. Start the backend:

```bash
just dev-backend
```

1. Start the frontend dev server:

```bash
just dev-frontend
```

## Scanner Benchmark

Time a scan of a real folder. `benchmark` only walks it, and `benchmark_with_saving` scans it twice
into a temporary database and prints how large that is. The name is a filter, so this runs both:

```bash
ROOTED_BENCH_ROOT=/usr cargo test --release -- --ignored --nocapture benchmark
```

Set `ROOTED_BENCH_CROSS=1` as well to enter other filesystems in `benchmark`. To compare the total with
`du -xs --block-size=1` on Linux, subtract the blocks used by the folders themselves.

`benchmark_tree` needs no folder. It times `/api/tree` on a made-up scan of a million entries:

```bash
cargo test --release -- --ignored --nocapture benchmark_tree
```

`benchmark_search` times searches of a made-up scan of a million entries:

```bash
cargo test --release -- --ignored --nocapture benchmark_search
```

## Incremental Implementation Notes

The MVP was built in these phases:

1. repo and app scaffolding
1. SQLite schema and scanner
1. API and merge logic
1. Vue pages for overview, path detail, history, and treemap, since replaced by one treemap screen
1. live progress integration and freshness badges
1. release assets, Docker, and CI

## Tradeoffs and Decisions

- The repository layer is concrete Rust code instead of a generic DAO abstraction because the schema
  is small and tightly bound to the product behavior.
- The UI fetches pages directly from the API without a global store. That keeps data flow visible.
- Scheduled scans are optional and driven by one interval environment variable instead of a job
  subsystem.
- Playwright-generated screenshots are written under `.artifacts/playwright` and should be uploaded
  to GitHub issues, pull requests, or release assets rather than committed to the repository.

## Engineering Guidelines

The design guidance from the implementation brief is captured in
[`docs/engineering-guidelines.md`](engineering-guidelines.md) and
the ADR in [`docs/adrs/0001-concept-shaped-code.md`](adrs/0001-concept-shaped-code.md).
